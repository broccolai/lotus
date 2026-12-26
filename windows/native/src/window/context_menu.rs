mod tray_tips;

use std::rc::Rc;

use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize, PhysicalRect};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    WINDOW_EX_STYLE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::NativeError;

type Result<T> = std::result::Result<T, NativeError>;

use crate::window::display::nearest_display_to_point;
use crate::window::interaction::OutsideClickObserver;
use crate::window::native::{WindowCreation, WindowHandle};
use crate::window::procedure::{
    ContextMenuEvent, DismissRequest, SignedPoint, WindowClass, WindowState,
};
use crate::window::transient::TransientWindow;

pub struct ContextMenuWindow {
    tray_tips: Option<tray_tips::TrayTips>,
    outside_click: Option<OutsideClickObserver>,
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
        Ok(Self {
            tray_tips: None,
            outside_click: None,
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

    /// Measure and place against one monitor snapshot, including on a DPI transition.
    pub fn prepare_at(
        &mut self,
        anchor: SignedPoint,
        alignment: PopupAlignment,
        preserve_input: bool,
        layout: impl FnOnce(DpiScale, NonZeroPhysicalSize) -> NonZeroPhysicalSize,
    ) -> Result<NonZeroPhysicalSize> {
        if !preserve_input {
            self.tray_tips = None;
            self.window.state().advance_interaction();
        }
        let placement = match PopupPlacement::resolve(anchor, alignment, layout) {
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
            && self.window.matches_placement(
                placement.x,
                placement.y,
                placement.width,
                placement.height,
            )
        {
            return Ok(placement.size);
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
        Ok(placement.size)
    }

    pub fn update_tray_tips<I: Iterator<Item = (PhysicalRect, String)>>(
        &mut self,
        dpi: u32,
        view: Option<(usize, Option<usize>)>,
        entries: impl FnOnce() -> I,
    ) {
        let Some(view) = view else {
            self.tray_tips = None;
            return;
        };
        if self
            .tray_tips
            .as_ref()
            .is_none_or(|tips| tips.view != view || tips.dpi != dpi)
        {
            self.tray_tips = None;
            self.tray_tips =
                tray_tips::TrayTips::new(self.window.hwnd(), dpi, view, entries());
        }
    }

    pub fn show(&mut self) {
        self.window.show_and_focus();
        // A click on the non-activating desktop does not send WA_INACTIVE.
        self.outside_click = OutsideClickObserver::start(
            self.window.hwnd(),
            crate::window::messages::OUTSIDE_CLICK,
        )
        .ok();
    }

    pub fn hide(&mut self) {
        self.tray_tips = None;
        self.outside_click = None;
        self.window.hide();
    }

    pub fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> super::InteractionEvents<ContextMenuEvent> {
        self.window.state().drain_interaction(limit)
    }

    /// A resize advances the input generation. Keep a held click on the
    /// geometry where it began.
    pub fn pointer_pressed(&self) -> bool {
        self.window.state().left_press_shift.get().is_some()
    }

    pub fn has_pending_events(&self) -> bool {
        self.window.state().has_pending_events()
    }

    pub fn accepts_dismiss(&self, request: DismissRequest) -> bool {
        self.window.state().accepts_dismiss(request)
    }
}

struct PopupPlacement {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    dpi: u32,
    size: NonZeroPhysicalSize,
}

impl PopupPlacement {
    fn resolve(
        anchor: SignedPoint,
        alignment: PopupAlignment,
        layout: impl FnOnce(DpiScale, NonZeroPhysicalSize) -> NonZeroPhysicalSize,
    ) -> Result<Self> {
        // A right-aligned anchor is the exclusive end of the source rectangle.
        let monitor_x = if matches!(alignment, PopupAlignment::End) {
            anchor.x.saturating_sub(1)
        } else {
            anchor.x
        };
        let display = nearest_display_to_point(monitor_x, anchor.y)?;
        let dpi = display.dpi()?;
        let area = NonZeroPhysicalSize::new(
            u32::try_from(display.work_area.width()).unwrap_or_default(),
            u32::try_from(display.work_area.height()).unwrap_or_default(),
        )
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
        let size = layout(dpi, area);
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
            dpi: dpi.dpi(),
            size,
        })
    }
}
