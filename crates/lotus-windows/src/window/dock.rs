use std::cell::{Cell, RefCell};
use std::rc::Rc;

use lotus_core::fullscreen::ScreenRect;
use lotus_core::settings::{DockSettings, DockZone};
use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize};
use windows::Win32::Foundation::{E_INVALIDARG, HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::Error;

use super::auto_hide::RestingPlacement;
use crate::NativeError;

type Result<T> = std::result::Result<T, NativeError>;

use lotus_dock::appbar::AppBarLayout;

use super::context_menu::ContextMenuWindow;
use crate::platform::windows::backdrop;
use crate::platform::windows::display::{ScreenArea, primary_display};
use crate::platform::windows::interaction::drag_threshold;
use crate::platform::windows::native_window::{
    Activation, NativeWindow, WindowCreation, WindowHandle, WindowLayer, WindowPlacement,
    current_instance,
};
use crate::window::events::SignedPoint;
use crate::window::procedure::{DockEvent, WindowClass, WindowState};
use crate::window::search::SearchWindow;
use crate::window::status::{DockReplicaWindow, StatusWindow};

const PREVIEW_WIDTH: u32 = 118;

pub struct DockWindow {
    hover: Option<crate::desktop::DragHover>,
    window: NativeWindow<WindowState>,
    class: Rc<WindowClass>,
    reservation: Cell<Option<ScreenArea>>,
    secondary: RefCell<Vec<(ScreenArea, ScreenRect)>>,
    reservation_revision: Cell<u64>,
    fullscreen_occluded: Cell<bool>,
    auto_hidden: Cell<bool>,
    auto_hide_progress: Cell<f32>,
    resting_placement: Cell<Option<RestingPlacement>>,
    corner_radius: Cell<u32>,
}

impl DockWindow {
    pub fn create() -> Result<Self> {
        let instance = current_instance()?;
        let class = Rc::new(WindowClass::register(instance)?);
        let work_area = primary_work_area()?;

        let extended_style =
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0);
        let state = Box::<WindowState>::default();

        let window = class.create_window(
            WindowCreation {
                title: "Lotus",
                extended_style,
                style: WS_POPUP,
                x: work_area.right - 1,
                y: work_area.top,
                width: 1,
                height: 1,
                owner: None,
            },
            state,
        )?;

        backdrop::apply(window.hwnd());
        Ok(Self {
            hover: crate::desktop::DragHover::register(window.handle()),
            window,
            class,
            reservation: Cell::new(None),
            secondary: RefCell::default(),
            reservation_revision: Cell::new(0),
            fullscreen_occluded: Cell::new(false),
            auto_hidden: Cell::new(false),
            auto_hide_progress: Cell::new(1.0),
            resting_placement: Cell::new(None),
            corner_radius: Cell::new(0),
        })
    }

    pub fn prepare(&self, settings: &DockSettings) -> Result<()> {
        let dpi = DpiScale::from_system(self.dpi());
        let width = dpi.physical(PREVIEW_WIDTH);
        let height = dpi.physical(settings.dock_height());
        self.resize_content(width, height, settings)
    }

    pub fn refresh_placement(&self, settings: &DockSettings) -> Result<()> {
        let (width, height) = self.client_size()?;
        self.resize_content(width, height, settings)
    }

    pub fn drag_hover(&self) -> Option<&crate::desktop::DragHover> {
        self.hover.as_ref()
    }

    pub fn clear_appbar_ownership(&self) {
        self.reservation.set(None);
        self.set_secondary_reservations(Vec::new());
    }

    pub(crate) fn set_secondary_reservations(&self, areas: Vec<(ScreenArea, ScreenRect)>) {
        if *self.secondary.borrow() != areas {
            self.secondary.replace(areas);
            self.reservation_revision
                .set(self.reservation_revision.get().wrapping_add(1));
        }
    }

    pub fn reservation_revision(&self) -> u64 {
        self.reservation_revision.get()
    }

    pub fn set_visible(&self, visible: bool) -> bool {
        self.apply_visibility(visible && !self.auto_hidden.get())
    }

    pub fn set_fullscreen_occluded(&self, occluded: bool) -> Result<bool> {
        let changed = self.fullscreen_occluded.replace(occluded) != occluded;
        if self.auto_hidden.get() && changed {
            self.window.set_layer(self.presentation_layer())?;
        } else if !self.auto_hidden.get() && (changed || !self.window.is_visible()) {
            self.window.present_at_layer(self.presentation_layer())?;
        }
        Ok(changed)
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn is_fullscreen_occluded(&self) -> bool {
        self.fullscreen_occluded.get()
    }

    pub fn set_auto_hidden(&self, hidden: bool) -> bool {
        let changed = self.auto_hidden.replace(hidden) != hidden;
        if hidden {
            self.window.hide();
        }
        changed
    }

    pub fn set_auto_hide_progress(&self, progress: f32) -> Result<()> {
        let progress = progress.clamp(0.0, 1.0);
        if (self.auto_hide_progress.get() - progress).abs() < f32::EPSILON {
            return Ok(());
        }
        let previous = self.auto_hide_progress.replace(progress);
        if let Err(error) = self.apply_auto_hide_position() {
            self.auto_hide_progress.set(previous);
            return Err(error);
        }
        Ok(())
    }

    pub fn resting_bottom_gap(&self) -> Result<(i32, u32)> {
        let display = primary_display()?;
        let gap = self.resting_placement.get().map_or(0, |placement| {
            display.bounds.bottom.saturating_sub(
                placement
                    .placement
                    .y
                    .saturating_add(placement.placement.height),
            )
        });
        Ok((gap.max(0), self.dpi()))
    }

    pub fn pointer_in_reveal_corridor(&self) -> Result<bool> {
        let Some(resting) = self.resting_placement.get() else {
            return Ok(false);
        };
        let bounds = resting.placement;
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&raw mut point) }.is_err() {
            return Ok(false);
        }
        let display =
            crate::platform::windows::display::nearest_display_to_point(point.x, point.y)?;
        let dock_display = crate::platform::windows::display::nearest_display_to_point(
            bounds.x, bounds.y,
        )?;

        Ok(display.bounds == dock_display.bounds
            && point.y >= bounds.y
            && point.y < display.bounds.bottom
            && point.x >= bounds.x
            && point.x < bounds.x.saturating_add(bounds.width))
    }

    pub fn pointer_at_monitor_bottom_edge(&self) -> Result<bool> {
        let Some(resting) = self.resting_placement.get() else {
            return Ok(false);
        };
        let bounds = resting.placement;
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&raw mut point) }.is_err() {
            return Ok(false);
        }
        let pointer_display =
            crate::platform::windows::display::nearest_display_to_point(point.x, point.y)?;
        let dock_display = crate::platform::windows::display::nearest_display_to_point(
            bounds.x, bounds.y,
        )?;
        Ok(pointer_display.bounds == dock_display.bounds
            && point.y >= dock_display.bounds.bottom.saturating_sub(1))
    }

    pub fn apply_appbar_layout(
        &self,
        layout: AppBarLayout,
        settings: &DockSettings,
    ) -> Result<()> {
        let rect = layout.content_rect();
        let reserved = layout.reserved_rect();
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let inset =
            DpiScale::from_system(self.dpi()).physical_i32(settings.screen_edge_inset);
        let area = ScreenArea::from(reserved);
        let x = zone_x(area, width, settings.dock_zone, inset);
        if self.reservation.get() == Some(area)
            && self.corner_radius.get() == settings.corner_radius
            && self.resting_placement.get().is_some_and(|resting| {
                let pos = resting.placement;
                (pos.x, pos.y, pos.width, pos.height) == (x, rect.top, width, height)
            })
        {
            return Ok(());
        }
        self.window
            .state()
            .set_corner_radius(settings.corner_radius);
        self.corner_radius.set(settings.corner_radius);
        self.place_resting(
            WindowPlacement {
                x,
                y: rect.top,
                width,
                height,
                activation: Activation::KeepInactive,
                show: false,
            },
            primary_display()?.bounds.bottom,
        )?;
        self.reservation.set(Some(area));
        Ok(())
    }

    fn apply_visibility(&self, visible: bool) -> bool {
        let current = self.window.is_visible();
        let Some(action) = visibility_action(current, visible) else {
            return false;
        };
        match action {
            VisibilityAction::ShowNoActivate => {
                self.window.reveal(Activation::KeepInactive);
            }
            VisibilityAction::Hide => self.window.hide(),
        }
        true
    }

    pub fn resize_content(
        &self,
        width: u32,
        height: u32,
        settings: &DockSettings,
    ) -> Result<()> {
        let size = ContentSize::new(width, height)?;
        self.window
            .state()
            .set_corner_radius(settings.corner_radius);
        self.corner_radius.set(settings.corner_radius);
        let dpi = DpiScale::from_system(self.dpi());
        let display = primary_display()?;
        // A display broadcast can arrive before the work-area lease is
        // renewed. Do not position against a strip left by the old display.
        let reservation = self
            .reservation
            .get()
            .filter(|area| current_reservation(*area, display.bounds, display.work_area));
        self.reservation.set(reservation);
        let reserved_gutter = dpi.physical_i32(settings.bottom_offset);
        let bottom_offset = if reservation.is_some() {
            centered_bottom_offset(reserved_gutter)
        } else {
            reserved_gutter
        };
        let (x, y) = normal_position(
            reservation.unwrap_or(display.work_area),
            size,
            bottom_offset,
            settings.dock_zone,
            dpi.physical_i32(settings.screen_edge_inset),
        );

        self.place_resting(
            WindowPlacement {
                x,
                y,
                width: size.width,
                height: size.height,
                activation: Activation::KeepInactive,
                show: false,
            },
            display.bounds.bottom,
        )?;

        Ok(())
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    pub fn handle(&self) -> WindowHandle {
        self.window.handle()
    }

    pub fn dpi(&self) -> u32 {
        self.window.dpi().dpi()
    }

    pub fn client_size(&self) -> Result<(u32, u32)> {
        self.window.client_size()
    }

    pub fn client_to_screen(&self, point: SignedPoint) -> Result<SignedPoint> {
        let mut native = POINT {
            x: point.x,
            y: point.y,
        };

        unsafe { ClientToScreen(self.hwnd(), &raw mut native) }.ok()?;
        Ok(SignedPoint {
            x: native.x,
            y: native.y,
        })
    }

    pub fn drag_threshold(&self) -> (u32, u32) {
        drag_threshold(self.hwnd())
    }

    pub fn drain_events_up_to(
        &mut self,
        limit: usize,
    ) -> impl Iterator<Item = DockEvent> + '_ {
        self.window.state().drain_events_up_to(limit).into_iter()
    }

    pub fn has_pending_events(&self) -> bool {
        self.window.state().has_pending_events()
    }

    pub fn set_animation_active(&self, active: bool) -> Result<()> {
        self.window
            .state()
            .set_animation_active(self.hwnd(), active)
    }

    pub fn set_mascot_animation_deadline(
        &self,
        deadline: Option<std::time::Instant>,
    ) -> Result<()> {
        super::procedure::set_dock_mascot_animation_deadline(self.hwnd(), deadline)
    }

    pub fn set_status_refresh_active(&self, active: bool) -> Result<()> {
        super::procedure::set_dock_status_timer(self.hwnd(), active)
    }

    pub fn create_search_window(&self) -> Result<SearchWindow> {
        SearchWindow::create(Rc::clone(&self.class))
    }

    pub fn create_context_menu_window(&self) -> Result<ContextMenuWindow> {
        ContextMenuWindow::create(Rc::clone(&self.class), self.hwnd())
    }

    pub fn create_switcher_window(&self) -> Result<super::SwitcherWindow> {
        super::SwitcherWindow::create(Rc::clone(&self.class))
    }

    pub fn create_status_window(&self) -> Result<StatusWindow> {
        StatusWindow::create(Rc::clone(&self.class), self.hwnd())
    }

    pub fn create_secondary_dock_windows(&self) -> Result<Vec<DockReplicaWindow>> {
        StatusWindow::create_secondary_displays(&self.class, self.hwnd())
    }

    fn presentation_layer(&self) -> WindowLayer {
        if self.fullscreen_occluded.get() {
            WindowLayer::Bottom
        } else {
            WindowLayer::Topmost
        }
    }

    fn place_resting(&self, placement: WindowPlacement, display_bottom: i32) -> Result<()> {
        self.resting_placement.set(Some(RestingPlacement {
            placement,
            display_bottom,
        }));
        self.apply_auto_hide_position()
    }

    fn apply_auto_hide_position(&self) -> Result<()> {
        let Some(resting) = self.resting_placement.get() else {
            return Ok(());
        };
        resting.apply(
            &self.window,
            self.presentation_layer(),
            self.corner_radius.get(),
            self.auto_hide_progress.get(),
        )
    }

    pub fn place_secondary_dock_window(
        &self,
        window: &DockReplicaWindow,
        size: NonZeroPhysicalSize,
        settings: &DockSettings,
    ) -> Result<()> {
        let (gap, dpi) = self.resting_bottom_gap()?;
        let reserved = self
            .secondary
            .borrow()
            .iter()
            .find(|(bounds, _)| Some(*bounds) == window.display_bounds())
            .map(|(_, area)| ScreenArea::from(*area));
        window.place_replica(gap, dpi, size, settings, reserved)
    }

    pub fn place_status_window(
        &self,
        status: &StatusWindow,
        size: NonZeroPhysicalSize,
        zone: DockZone,
        settings: &DockSettings,
    ) -> Result<()> {
        let (gap, _) = self.resting_bottom_gap()?;
        status.place_aligned(gap, size, zone, settings)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VisibilityAction {
    ShowNoActivate,
    Hide,
}

const fn visibility_action(current: bool, requested: bool) -> Option<VisibilityAction> {
    match (current, requested) {
        (false, true) => Some(VisibilityAction::ShowNoActivate),
        (true, false) => Some(VisibilityAction::Hide),
        (false, false) | (true, true) => None,
    }
}

fn primary_work_area() -> Result<ScreenArea> {
    Ok(primary_display()?.work_area)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ContentSize {
    width: i32,
    height: i32,
}

impl ContentSize {
    fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::new(
                E_INVALIDARG,
                "dock content dimensions must be nonzero",
            )
            .into());
        }
        let width = i32::try_from(width).map_err(|_| {
            Error::new(E_INVALIDARG, "dock content width exceeds Win32 limits")
        })?;
        let height = i32::try_from(height).map_err(|_| {
            Error::new(E_INVALIDARG, "dock content height exceeds Win32 limits")
        })?;
        Ok(Self { width, height })
    }
}

fn current_reservation(area: ScreenArea, bounds: ScreenArea, work: ScreenArea) -> bool {
    area.left == bounds.left
        && area.right == bounds.right
        && area.bottom == bounds.bottom
        && area.top == work.bottom
}

fn normal_position(
    work_area: ScreenArea,
    size: ContentSize,
    bottom_offset: i32,
    zone: DockZone,
    edge_inset: i32,
) -> (i32, i32) {
    (
        zone_x(work_area, size.width, zone, edge_inset),
        work_area
            .bottom
            .saturating_sub(size.height)
            .saturating_sub(bottom_offset),
    )
}

pub(super) fn zone_x(area: ScreenArea, width: i32, zone: DockZone, edge_inset: i32) -> i32 {
    match zone {
        DockZone::Left => area.left.saturating_add(edge_inset),
        DockZone::Center => area
            .left
            .saturating_add(area.right.saturating_sub(area.left).saturating_sub(width) / 2),
        DockZone::Right => area.right.saturating_sub(edge_inset).saturating_sub(width),
    }
}

pub(super) const fn centered_bottom_offset(reserved_gutter: i32) -> i32 {
    reserved_gutter.saturating_add(1) / 2
}
