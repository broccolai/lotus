use std::rc::Rc;

use lotus_core::settings::{DockSettings, DockZone};
use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::DockSurface;
use super::procedure::{DockEvent, StatusEvent, WindowClass, WindowState};
use crate::NativeError;
use crate::platform::windows::display::{
    Display, ScreenArea, primary_display, secondary_displays,
};
use crate::platform::windows::native_window::{
    Activation, WindowCreation, WindowHandle, WindowPlacement,
};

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
    ) -> Result<Vec<DockReplicaWindow>> {
        secondary_displays()?
            .into_iter()
            .map(|display| {
                Self::create_on_display(Rc::clone(class), owner, display, Some(display))
                    .map(DockReplicaWindow)
            })
            .collect()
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

    pub fn client_to_screen(
        &self,
        point: super::SignedPoint,
    ) -> Result<super::SignedPoint> {
        let mut native = POINT {
            x: point.x,
            y: point.y,
        };
        unsafe { ClientToScreen(self.surface.window.hwnd(), &raw mut native) }.ok()?;
        Ok(super::SignedPoint {
            x: native.x,
            y: native.y,
        })
    }

    pub(super) fn place_aligned(
        &self,
        (source_gap, source_dpi): (i32, u32),
        size: NonZeroPhysicalSize,
        zone: DockZone,
        settings: &DockSettings,
        reserved: Option<ScreenArea>,
    ) -> Result<()> {
        // A dormant status HWND can still be on the old primary. Use the
        // destination dock's DPI before moving it to its new monitor.
        let (display, dpi) = if let Some(display) = self.display {
            (display, self.dpi())
        } else {
            (primary_display()?, source_dpi)
        };
        let target_dpi = DpiScale::from_system(dpi);
        let width = i32::try_from(size.width()).unwrap_or(i32::MAX);
        let height = i32::try_from(size.height()).unwrap_or(i32::MAX);
        let inset = target_dpi.physical_i32(settings.screen_edge_inset);
        let area = reserved.unwrap_or(display.bounds);
        let edge_gap = if reserved.is_some() {
            super::dock::centered_bottom_offset(area.height().saturating_sub(height))
        } else {
            scale_physical_gap(source_gap, source_dpi, target_dpi.dpi())
        };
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
    pub fn client_to_screen(
        &self,
        point: super::SignedPoint,
    ) -> Result<super::SignedPoint> {
        self.0.client_to_screen(point)
    }
    pub(super) fn place_replica(
        &self,
        source: (i32, u32),
        size: NonZeroPhysicalSize,
        settings: &DockSettings,
        reserved: Option<ScreenArea>,
    ) -> Result<()> {
        self.0
            .place_aligned(source, size, settings.dock_zone, settings, reserved)
    }
    pub fn set_visible(&self, visible: bool) {
        self.0.set_visible(visible);
    }
    pub fn set_fullscreen_occluded(&self, occluded: bool) -> Result<()> {
        self.0.set_fullscreen_occluded(occluded)
    }
    pub fn is_fullscreen_occluded(&self) -> bool {
        self.0.is_fullscreen_occluded()
    }
    pub fn is_visible(&self) -> bool {
        self.0.is_visible()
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

fn scale_physical_gap(gap: i32, source_dpi: u32, target_dpi: u32) -> i32 {
    let scaled = i64::from(gap)
        .saturating_mul(i64::from(target_dpi))
        .checked_div(i64::from(source_dpi.max(1)))
        .unwrap_or_default();
    i32::try_from(scaled).unwrap_or_else(|_| {
        if scaled.is_negative() {
            i32::MIN
        } else {
            i32::MAX
        }
    })
}
