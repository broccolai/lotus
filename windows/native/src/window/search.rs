use std::rc::Rc;
use std::time::{Duration, Instant};

use lotus_ui::geometry::{DpiScale, NonZeroPhysicalSize};
use windows::Win32::Foundation::{E_INVALIDARG, HWND};
use windows::Win32::UI::WindowsAndMessaging::{
    WINDOW_EX_STYLE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::Error;

use crate::NativeError;

type Result<T> = std::result::Result<T, NativeError>;

use crate::window::display::{ScreenArea, nearest_display, primary_display};
use crate::window::interaction::{OutsideClickObserver, claim_keyboard_focus};
use crate::window::native::{WindowCreation, WindowHandle};
use crate::window::procedure::{
    DismissRequest, OUTSIDE_CLICK_MESSAGE, SearchEvent, WindowClass, WindowState,
};
use crate::window::transient::TransientWindow;

const NORMAL_TOP_MINIMUM_DIPS: u32 = 52;

/// Uses one monitor observation for both Search layout and native placement.
pub struct SearchPlacement {
    work_area: ScreenArea,
    dpi: DpiScale,
    maximum_size: NonZeroPhysicalSize,
}

impl SearchPlacement {
    pub fn for_window(anchor: WindowHandle) -> Result<Self> {
        let display = if anchor.raw().is_invalid() {
            primary_display()?
        } else {
            nearest_display(anchor.raw())?
        };
        Ok(Self {
            work_area: display.work_area,
            dpi: display.dpi()?,
            maximum_size: NonZeroPhysicalSize::new(
                u32::try_from(display.work_area.width().max(1)).unwrap_or(1),
                u32::try_from(display.work_area.height().max(1)).unwrap_or(1),
            )
            .expect("monitor dimensions are nonzero"),
        })
    }

    pub const fn dpi(&self) -> u32 {
        self.dpi.dpi()
    }

    pub const fn maximum_size(&self) -> NonZeroPhysicalSize {
        self.maximum_size
    }

    fn position(&self, size: PopupSize) -> (i32, i32) {
        normal_position(self.work_area, size, self.dpi)
    }
}

pub struct SearchWindow {
    window: TransientWindow,
    outside_click: Option<OutsideClickObserver>,
    outside_click_allowed: bool,
    focus_until: Option<Instant>,
    _class: Rc<WindowClass>,
}

impl SearchWindow {
    pub(super) fn create(class: Rc<WindowClass>) -> Result<Self> {
        let state = Box::new(WindowState::search());
        let extended_style = WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_TOPMOST.0);

        let window = class.create_window(
            WindowCreation {
                title: "Lotus Search",
                extended_style,
                style: WS_POPUP,
                x: 0,
                y: 0,
                width: 1,
                height: 1,
                owner: None,
            },
            state,
        )?;
        Ok(Self {
            window: TransientWindow::new(window),
            outside_click: None,
            outside_click_allowed: true,
            focus_until: None,
            _class: class,
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    pub fn handle(&self) -> WindowHandle {
        self.window.handle()
    }

    pub fn dpi(&self) -> u32 {
        self.window.dpi()
    }

    pub fn set_outside_click_allowed(&mut self, allowed: bool) {
        self.outside_click_allowed = allowed;
        if !allowed {
            self.outside_click = None;
        }
    }

    pub fn open(
        &mut self,
        placement: &SearchPlacement,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let size = PopupSize::new(width, height)?;
        let (x, y) = placement.position(size);
        self.window.prepare_topmost(x, y, size.width, size.height)?;
        super::procedure::apply_rounded_region(self.hwnd(), 0);
        super::procedure::start_search_clock_timer(self.hwnd())?;
        self.start_focus_retry()?;
        if self.outside_click_allowed && self.outside_click.is_none() {
            self.outside_click =
                OutsideClickObserver::start(self.hwnd(), OUTSIDE_CLICK_MESSAGE).ok();
        }

        self.window.show_and_focus();
        Ok(())
    }

    pub fn apply_geometry(
        &self,
        placement: &SearchPlacement,
        width: u32,
        height: u32,
    ) -> Result<()> {
        let size = PopupSize::new(width, height)?;
        let (x, y) = placement.position(size);
        self.window.update_topmost(x, y, size.width, size.height)?;
        super::procedure::apply_rounded_region(self.hwnd(), 0);
        Ok(())
    }

    fn start_focus_retry(&mut self) -> Result<()> {
        super::procedure::start_search_focus_timer(self.hwnd())?;
        self.focus_until = Some(Instant::now() + Duration::from_millis(250));
        Ok(())
    }

    fn stop_focus_retry(&mut self) {
        self.focus_until = None;
        super::procedure::stop_search_focus_timer(self.hwnd());
    }

    pub fn retry_focus(&mut self) {
        if let Some(deadline) = self.focus_until
            && (Instant::now() >= deadline || claim_keyboard_focus(self.hwnd()).is_owned())
        {
            self.stop_focus_retry();
        }
    }

    pub fn suspend_for_child_popup(&mut self) {
        self.stop_focus_retry();
        self.outside_click = None;
        self.window.state().advance_interaction();
    }

    pub fn resume_after_child_popup(&mut self, restore_focus: bool) {
        self.window.state().advance_interaction();
        if restore_focus {
            let _ = self.start_focus_retry();
        }
        if self.outside_click_allowed && self.outside_click.is_none() {
            self.outside_click =
                OutsideClickObserver::start(self.hwnd(), OUTSIDE_CLICK_MESSAGE).ok();
        }
    }

    pub fn hide(&mut self) {
        super::procedure::stop_search_clock_timer(self.hwnd());
        self.stop_focus_retry();
        self.outside_click = None;
        self.window.hide();
    }

    pub fn discard_result_pointer(&self) {
        self.window.state().discard_search_pointer();
    }

    pub fn drain_events_up_to(
        &self,
        limit: usize,
    ) -> super::InteractionEvents<SearchEvent> {
        self.window.state().drain_interaction(limit)
    }

    pub fn has_pending_events(&self) -> bool {
        self.window.state().has_pending_events()
    }

    pub fn accepts_dismiss(&self, request: DismissRequest) -> bool {
        self.window.state().accepts_dismiss(request)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PopupSize {
    width: i32,
    height: i32,
}

impl PopupSize {
    fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::new(
                E_INVALIDARG,
                "search popup dimensions must be nonzero",
            )
            .into());
        }
        let width = i32::try_from(width).map_err(|_| {
            Error::new(E_INVALIDARG, "search popup width exceeds Win32 limits")
        })?;
        let height = i32::try_from(height).map_err(|_| {
            Error::new(E_INVALIDARG, "search popup height exceeds Win32 limits")
        })?;
        Ok(Self { width, height })
    }
}

fn normal_position(work_area: ScreenArea, size: PopupSize, dpi: DpiScale) -> (i32, i32) {
    let work_height = work_area.height().max(0);
    let proportional_top = work_height.saturating_mul(12).saturating_add(50) / 100;
    let minimum_top = dpi.physical_i32(NORMAL_TOP_MINIMUM_DIPS);
    work_area.clamp_origin_for_size(
        work_area.centered_origin(size.width, size.height).0,
        work_area
            .top
            .saturating_add(proportional_top.max(minimum_top)),
        size.width,
        size.height,
    )
}
