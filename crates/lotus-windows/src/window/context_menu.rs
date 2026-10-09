use std::rc::Rc;

use lotus_ui::geometry::NonZeroPhysicalSize;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, WINDOW_EX_STYLE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::NativeError;

type Result<T> = std::result::Result<T, NativeError>;

use crate::platform::windows::backdrop;
use crate::platform::windows::display::nearest_display_to_point;
use crate::platform::windows::native_window::{WindowCreation, WindowHandle};
use crate::window::procedure::{
    ContextMenuEvent, DismissRequest, SignedPoint, WindowClass, WindowState,
};
use crate::window::transient::TransientWindow;

pub struct ContextMenuWindow {
    window: TransientWindow,
    _class: Rc<WindowClass>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PopupAlignment {
    Start,
    #[default]
    Center,
    End,
}

impl ContextMenuWindow {
    pub(super) fn create(class: Rc<WindowClass>, owner: HWND) -> Result<Self> {
        let extended_style = WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0);
        let window = class.create_window(
            WindowCreation {
                title: "Lotus actions",
                extended_style,
                style: WS_POPUP,
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                owner: Some(owner),
            },
            Box::new(WindowState::context_menu()),
        )?;
        backdrop::apply_context_menu(window.hwnd());
        Ok(Self {
            window: TransientWindow::new(window),
            _class: class,
        })
    }

    pub fn handle(&self) -> WindowHandle {
        self.window.handle()
    }

    pub fn dpi(&self) -> u32 {
        self.window.dpi()
    }

    pub fn prepare_at(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        size: NonZeroPhysicalSize,
    ) -> Result<u32> {
        self.place_at(anchor, alignment, size, false)
    }

    /// Refresh a scene with unchanged input targets. Queued events survive only
    /// when the resolved native position, size and DPI also remain unchanged.
    pub fn refresh_at(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        size: NonZeroPhysicalSize,
    ) -> Result<u32> {
        self.place_at(anchor, alignment, size, true)
    }

    fn place_at(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        size: NonZeroPhysicalSize,
        preserve_input: bool,
    ) -> Result<u32> {
        if !preserve_input {
            self.window.state().advance_interaction();
        }
        let placement = match PopupPlacement::resolve(anchor, alignment, size) {
            Ok(placement) => placement,
            Err(error) => {
                if preserve_input {
                    self.window.state().advance_interaction();
                }
                return Err(error);
            }
        };
        if preserve_input
            && self.window.dpi() == placement.dpi
            && self.matches_placement(&placement)
        {
            return Ok(placement.dpi);
        }
        if preserve_input {
            self.window.state().advance_interaction();
        }
        self.window.update_topmost(
            placement.x,
            placement.y,
            placement.width,
            placement.height,
        )?;
        Ok(placement.dpi)
    }

    fn matches_placement(&self, placement: &PopupPlacement) -> bool {
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(self.window.hwnd(), &raw mut bounds) }.is_ok()
            && bounds.left == placement.x
            && bounds.top == placement.y
            && bounds.right.saturating_sub(bounds.left) == placement.width
            && bounds.bottom.saturating_sub(bounds.top) == placement.height
    }

    pub fn show(&mut self) {
        self.window.show_and_focus();
    }

    pub fn hide(&mut self) {
        self.window.hide();
    }

    pub fn drain_events_up_to(
        &mut self,
        limit: usize,
    ) -> impl Iterator<Item = ContextMenuEvent> + '_ {
        self.window.state().drain_events_up_to(limit).into_iter()
    }

    pub fn has_pending_events(&self) -> bool {
        self.window.state().has_pending_events()
    }

    pub fn accepts_dismiss(&self, request: DismissRequest) -> bool {
        self.window.state().accepts_dismiss(request)
    }

    pub fn interaction_generation(&self) -> usize {
        self.window.state().interaction_generation()
    }
}

struct PopupPlacement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dpi: u32,
}

impl PopupPlacement {
    fn resolve(
        anchor: SignedPoint,
        alignment: PopupAlignment,
        size: NonZeroPhysicalSize,
    ) -> Result<Self> {
        let display = nearest_display_to_point(anchor.x, anchor.y)?;
        let width = i32::try_from(size.width()).unwrap_or(i32::MAX);
        let height = i32::try_from(size.height()).unwrap_or(i32::MAX);
        let preferred_x = match alignment {
            PopupAlignment::Start => anchor.x,
            PopupAlignment::Center => anchor.x.saturating_sub(width / 2),
            PopupAlignment::End => anchor.x.saturating_sub(width),
        };
        let preferred_y = anchor.y.saturating_sub(height);
        let (x, y) = display.work_area.clamp_origin_for_size(
            preferred_x,
            preferred_y,
            width,
            height,
        );
        Ok(Self {
            x,
            y,
            width,
            height,
            dpi: display.dpi()?.dpi(),
        })
    }
}
