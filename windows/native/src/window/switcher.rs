use std::ptr;
use std::rc::Rc;

use lotus_core::window::WindowId;
use lotus_ui::geometry::NonZeroPhysicalSize;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, IsWindow, WINDOW_EX_STYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
};

use super::procedure::{SignedPoint, SwitcherEvent, WindowClass};
use crate::NativeError;
use crate::window::display::{Display, ScreenArea, nearest_display, primary_display};
use crate::window::interaction::PointerCursor;
use crate::window::native::{WindowCreation, WindowHandle};
use crate::window::procedure::WindowState;
use crate::window::transient::TransientWindow;

type Result<T> = std::result::Result<T, NativeError>;

pub struct SwitcherWindow {
    window: TransientWindow,
    _class: Rc<WindowClass>,
}

/// A single monitor observation used for both scene sizing and native placement.
pub struct SwitcherPlacement {
    display: Display,
    dpi: u32,
    maximum_size: NonZeroPhysicalSize,
}

impl SwitcherPlacement {
    pub fn for_window(anchor: Option<WindowId>) -> Result<Self> {
        let anchor = anchor
            .and_then(|id| usize::try_from(id.get()).ok())
            .filter(|address| *address != 0)
            .map(|address| HWND(ptr::with_exposed_provenance_mut(address)))
            .filter(|hwnd| unsafe { IsWindow(Some(*hwnd)) }.as_bool());
        let display = if let Some(anchor) = anchor {
            nearest_display(anchor)?
        } else {
            primary_display()?
        };
        let maximum_size = NonZeroPhysicalSize::new(
            u32::try_from(display.work_area.width().max(1)).unwrap_or(1),
            u32::try_from(display.work_area.height().max(1)).unwrap_or(1),
        )
        .expect("monitor dimensions are nonzero");
        Ok(Self {
            dpi: display.dpi()?.dpi(),
            display,
            maximum_size,
        })
    }

    fn bounds_for(&self, size: NonZeroPhysicalSize) -> ScreenArea {
        let width = i32::try_from(size.width()).unwrap_or(i32::MAX);
        let height = i32::try_from(size.height()).unwrap_or(i32::MAX);
        let (x, y) = self.display.work_area.centered_origin(width, height);
        ScreenArea {
            left: x,
            top: y,
            right: x.saturating_add(width),
            bottom: y.saturating_add(height),
        }
    }

    pub const fn dpi(&self) -> u32 {
        self.dpi
    }

    pub const fn maximum_size(&self) -> NonZeroPhysicalSize {
        self.maximum_size
    }
}

impl SwitcherWindow {
    pub(super) fn create(class: Rc<WindowClass>) -> Result<Self> {
        let window = class.create_window(
            WindowCreation {
                title: "Lotus Application Switcher",
                extended_style: WINDOW_EX_STYLE(
                    WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0 | WS_EX_NOACTIVATE.0,
                ),
                style: WS_POPUP,
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                owner: None,
            },
            Box::new(WindowState::switcher()),
        )?;
        Ok(Self {
            window: TransientWindow::new(window),
            _class: class,
        })
    }

    pub fn handle(&self) -> WindowHandle {
        self.window.handle()
    }

    pub fn begin_task_switch(&self) {
        if self.window.is_visible()
            && !super::interaction::claim_keyboard_focus(self.window.hwnd()).is_owned()
        {
            crate::diagnostics::record_diagnostic(
                "activation.switcher_focus_declined",
                "Switcher did not acquire keyboard focus on entry",
            );
        }
    }

    pub fn dpi(&self) -> u32 {
        self.window.dpi()
    }

    pub fn show_centered(
        &mut self,
        placement: &SwitcherPlacement,
        size: NonZeroPhysicalSize,
    ) -> Result<()> {
        let bounds = placement.bounds_for(size);
        self.window.prepare_and_show_topmost_inactive(
            bounds.left,
            bounds.top,
            bounds.width(),
            bounds.height(),
        )?;
        super::procedure::apply_rounded_region(self.window.hwnd(), 0);
        Ok(())
    }

    /// Retain queued input for an unchanged scene only while native geometry and
    /// DPI also match. Changed placement uses the complete preparation fence.
    pub fn refresh_centered(
        &mut self,
        placement: &SwitcherPlacement,
        size: NonZeroPhysicalSize,
    ) -> Result<()> {
        let bounds = placement.bounds_for(size);
        if self.window.is_visible()
            && self.window.dpi() == placement.dpi()
            && self.window.matches_placement(
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
            )
        {
            return Ok(());
        }
        self.show_centered(placement, size)
    }

    pub fn invalidate_input(&self) {
        self.window.state().advance_interaction();
    }

    pub fn invalidate_viewport_input(&self) {
        self.window.state().advance_switcher_input();
    }

    pub fn hide(&mut self) {
        self.window.hide();
    }

    pub fn pointer_position(&self) -> Option<SignedPoint> {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&raw mut point) }.ok()?;
        if unsafe { WindowFromPoint(point) } != self.window.hwnd()
            || !unsafe { ScreenToClient(self.window.hwnd(), &raw mut point) }.as_bool()
        {
            return None;
        }
        Some(SignedPoint {
            x: point.x,
            y: point.y,
        })
    }

    pub fn set_pointer_cursor(&self, cursor: PointerCursor) {
        self.window.state().pointer_cursor.set(cursor);
        if self.pointer_position().is_some() {
            let _ = cursor.apply();
        }
    }

    pub fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> super::InteractionEvents<SwitcherEvent> {
        self.window.state().drain_interaction(limit)
    }

    pub fn has_pending_events(&self) -> bool {
        self.window.state().has_pending_events()
    }
}
