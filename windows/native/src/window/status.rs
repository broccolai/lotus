use std::rc::Rc;

use lotus_core::settings::{DockSettings, DockZone};
use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize};
use windows::Win32::Foundation::{E_FAIL, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::Error;

use super::procedure::{DockEvent, StatusEvent, WindowClass, WindowState};
use super::{DockSurface, DockWindow};
use crate::NativeError;
use crate::window::display::{
    Display, ScreenArea, nearest_display_to_point, primary_display, secondary_displays,
};
use crate::window::native::{Activation, WindowCreation, WindowHandle, WindowPlacement};

type Result<T> = std::result::Result<T, NativeError>;

pub struct StatusWindow {
    surface: DockSurface,
    _class: Rc<WindowClass>,
    display: Option<Display>,
}

impl StatusWindow {
    pub(super) fn create(class: Rc<WindowClass>, owner: HWND) -> Result<Self> {
        let display = primary_display()?;
        Self::create_on_display(class, owner, display, None)
    }

    pub(super) fn create_secondary_displays(
        class: &Rc<WindowClass>,
        owner: HWND,
    ) -> Result<impl Iterator<Item = Result<DockReplicaWindow>> + '_> {
        Ok(secondary_displays()?.into_iter().map(move |display| {
            Self::create_on_display(Rc::clone(class), owner, display, Some(display))
                .map(DockReplicaWindow)
        }))
    }

    fn create_on_display(
        class: Rc<WindowClass>,
        owner: HWND,
        initial_display: Display,
        display: Option<Display>,
    ) -> Result<Self> {
        let extended_style =
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0);
        let window = class.create_window(
            WindowCreation {
                title: "Lotus system status",
                extended_style,
                style: WS_POPUP,
                x: initial_display.bounds.right - 1,
                y: initial_display.bounds.bottom - 1,
                width: 1,
                height: 1,
                owner: Some(owner),
            },
            Box::new(if display.is_some() {
                WindowState::dock_replica()
            } else {
                WindowState::status()
            }),
        )?;
        Ok(Self {
            surface: DockSurface::new(window),
            _class: class,
            display,
        })
    }

    pub fn handle(&self) -> WindowHandle {
        self.surface.window.handle()
    }

    pub fn dpi(&self) -> u32 {
        self.surface.window.dpi().dpi()
    }

    pub(super) fn place_aligned(
        &self,
        dock: &DockWindow,
        size: NonZeroPhysicalSize,
        zone: DockZone,
        settings: &DockSettings,
    ) -> Result<()> {
        let width = i32::try_from(size.width()).unwrap_or(i32::MAX);
        let height = i32::try_from(size.height()).unwrap_or(i32::MAX);
        let (display, area, edge_gap, dpi) = if let Some(original) = self.display {
            // A lease may have changed since HWND creation. Query the resting
            // monitor, even when auto-hide has moved the window off its edge.
            let display =
                nearest_display_to_point(original.bounds.left, original.bounds.top)?;
            if display.is_primary()
                || display.monitor() != original.monitor()
                || display.bounds != original.bounds
            {
                return Err(Error::new(E_FAIL, "secondary dock display changed").into());
            }
            let dpi = DpiScale::from_system(self.dpi());
            let (area, gap) = replica_placement(
                display.bounds,
                dock.work_area(display, dpi),
                dock.secondary_reservation(display.bounds),
                height,
                dpi.physical_i32(settings.bottom_offset),
            );
            (display, area, gap, dpi)
        } else {
            // A dormant status HWND can still be on the old primary.
            let (source_gap, source_dpi) = dock.resting_bottom_gap();
            let display = primary_display()?;
            (
                display,
                display.bounds,
                source_gap,
                DpiScale::from_system(source_dpi),
            )
        };
        let inset = dpi.physical_i32(settings.screen_edge_inset);
        let x = super::dock::zone_x(area, width, zone, inset);
        let y = area.bottom.saturating_sub(edge_gap).saturating_sub(height);

        self.surface.place(
            WindowPlacement {
                x,
                y,
                width,
                height,
                activation: Activation::KeepInactive,
                show: false,
            },
            display.bounds,
            settings.corner_radius,
        )?;
        Ok(())
    }

    pub fn surface(&self) -> &DockSurface {
        &self.surface
    }

    pub fn set_visible(&self, visible: bool) {
        self.surface.set_visible(visible);
    }

    pub fn set_fullscreen_occluded(&self, occluded: bool) -> Result<()> {
        self.surface.set_occluded(occluded).map(|_| ())
    }

    pub fn is_fullscreen_occluded(&self) -> bool {
        self.surface.occluded()
    }
    pub fn is_visible(&self) -> bool {
        self.surface.window.is_visible()
    }

    pub fn drain_events_up_to(
        &mut self,
        limit: usize,
    ) -> impl Iterator<Item = StatusEvent> + '_ {
        self.surface
            .window
            .state()
            .drain_events_up_to(limit)
            .into_iter()
    }

    pub fn has_pending_events(&self) -> bool {
        self.surface.window.state().has_pending_events()
    }
}

pub struct DockReplicaWindow(StatusWindow);

impl DockReplicaWindow {
    pub(crate) fn display_bounds(&self) -> Option<ScreenArea> {
        self.0.display.map(|display| display.bounds)
    }

    pub fn handle(&self) -> WindowHandle {
        self.0.handle()
    }
    pub fn dpi(&self) -> u32 {
        self.0.dpi()
    }
    pub fn discard_pending_input(&self) {
        self.0.surface.window.state().discard_dock_input();
    }

    pub(super) fn place_replica(
        &self,
        dock: &DockWindow,
        size: NonZeroPhysicalSize,
        settings: &DockSettings,
    ) -> Result<()> {
        self.0
            .place_aligned(dock, size, settings.dock_zone, settings)
    }
    pub fn set_visible(&self, visible: bool) {
        self.0.set_visible(visible);
    }
    pub fn is_visible(&self) -> bool {
        self.0.is_visible()
    }
    pub fn set_fullscreen_occluded(&self, occluded: bool) -> Result<bool> {
        self.0.surface.set_occluded(occluded)
    }
    pub fn surface(&self) -> &DockSurface {
        self.0.surface()
    }
    pub fn drain_events_up_to(
        &mut self,
        limit: usize,
    ) -> impl Iterator<Item = DockEvent> + '_ {
        self.0
            .surface
            .window
            .state()
            .drain_events_up_to(limit)
            .into_iter()
    }
    pub fn has_pending_events(&self) -> bool {
        self.0.has_pending_events()
    }
}

fn replica_placement(
    bounds: ScreenArea,
    work: ScreenArea,
    reserved: Option<ScreenArea>,
    height: i32,
    bottom_offset: i32,
) -> (ScreenArea, i32) {
    if let Some(area) =
        reserved.filter(|area| super::dock::current_reservation(*area, bounds, work))
    {
        (
            area,
            super::dock::centered_bottom_offset(area.height().saturating_sub(height)),
        )
    } else {
        (work, bottom_offset)
    }
}
