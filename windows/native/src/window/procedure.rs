mod event_queue;
mod ime;
mod keyboard_text;
mod lifecycle;
mod pointer_capture;
mod timer_paint;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use event_queue::{EventQueue, QueuedEvent};
pub(crate) use ime::update_search_ime;
pub use lifecycle::{apply_auto_hide_region, apply_rounded_region};
use lotus_core::input::Utf16TextInput;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, DefWindowProcW, GWLP_USERDATA, IDC_ARROW,
    LoadCursorW, RegisterClassExW, SetWindowLongPtrW, UnregisterClassW, WNDCLASSEXW,
};
use windows::core::w;

pub(crate) use super::events::{
    ContextMenuEvent, CursorMove, DismissReason, DismissRequest, DockContextRequest,
    DockEvent, PointerEvent, SearchEdit, SearchEvent, SelectionDirection, SignedPoint,
    StatusEvent, SwitcherEvent,
};
use crate::NativeError;
use crate::window::interaction::{PointerCursor, WindowTimer, request_exit};
use crate::window::native::{NativeWindow, WindowCreation};

thread_local! {
    static WINDOW_STATES: RefCell<HashMap<usize, Rc<WindowState>>> = RefCell::default();
}

type Result<T> = std::result::Result<T, NativeError>;

pub(super) use crate::window::messages::OUTSIDE_CLICK as OUTSIDE_CLICK_MESSAGE;
pub(super) const ANIMATION_TIMER: WindowTimer = WindowTimer::new(0x4C4F_5455, 16);
pub(super) const MASCOT_ANIMATION_TIMER: WindowTimer = WindowTimer::new(0x4C4F_544D, 1);
pub(super) const DOCK_STATUS_TIMER: WindowTimer = WindowTimer::new(0x4C4F_5453, 30_000);
pub(super) const SEARCH_CLOCK_TIMER: WindowTimer = WindowTimer::new(0x4C4F_5443, 30_000);
pub(super) const SEARCH_FOCUS_TIMER: WindowTimer = WindowTimer::new(0x4C4F_5446, 50);

const WNDPROC_PANIC_EXIT_CODE: i32 = 1;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum WindowKind {
    #[default]
    Dock,
    DockReplica,
    Status,
    Search,
    ContextMenu,
    Switcher,
}

pub struct WindowState {
    pending: EventQueue,
    interaction_generation: Rc<Cell<usize>>,
    corner_radius: Cell<u32>,
    pub(super) sliding_dock_top: Cell<Option<i32>>,
    display_refresh_pending: Cell<bool>,
    pub(super) tracking_mouse_leave: Cell<bool>,
    pub(super) left_press_shift: Cell<Option<bool>>,
    pub(super) animation_active: Cell<bool>,
    pub(super) mascot_animation_deadline: Cell<Option<std::time::Instant>>,
    pub(super) text_input: RefCell<Utf16TextInput>,
    ime: ime::SearchIme,
    pub(super) pointer_cursor: Cell<PointerCursor>,
}

/// A detached drain releases the queue borrow before any handler calls Windows.
/// Opening a new interaction can invalidate the rest of an already drained batch.
pub struct InteractionEvents<E> {
    events: std::collections::VecDeque<E>,
    drained: usize,
    generation: usize,
    current: std::rc::Weak<Cell<usize>>,
}

impl<E> InteractionEvents<E> {
    /// Charge the drain budget for every removed event, even if later invalidated.
    pub fn drained_count(&self) -> usize {
        self.drained
    }
}

impl<E> Iterator for InteractionEvents<E> {
    type Item = E;

    fn next(&mut self) -> Option<E> {
        if self.current.upgrade()?.get() != self.generation {
            return None;
        }
        self.events.pop_front()
    }
}

impl WindowState {
    fn with_pending(pending: EventQueue) -> Self {
        Self {
            pending,
            interaction_generation: Rc::new(Cell::new(0)),
            corner_radius: Cell::new(0),
            sliding_dock_top: Cell::new(None),
            display_refresh_pending: Cell::new(false),
            tracking_mouse_leave: Cell::new(false),
            left_press_shift: Cell::new(None),
            animation_active: Cell::new(false),
            mascot_animation_deadline: Cell::new(None),
            text_input: RefCell::default(),
            ime: ime::SearchIme::default(),
            pointer_cursor: Cell::new(PointerCursor::Arrow),
        }
    }
    pub fn search() -> Self {
        Self::with_pending(EventQueue::search())
    }
    pub fn status() -> Self {
        Self::with_pending(EventQueue::status())
    }
    pub fn dock_replica() -> Self {
        Self::with_pending(EventQueue::dock_replica())
    }
    pub fn context_menu() -> Self {
        Self::with_pending(EventQueue::context_menu())
    }
    pub fn switcher() -> Self {
        Self::with_pending(EventQueue::switcher())
    }

    pub(super) fn push_event<E: QueuedEvent>(&self, event: E) {
        self.pending.push(event);
    }

    pub(super) fn push_search_context_request(&self, request: DockContextRequest) {
        self.pending.push_search_context_request(request);
    }

    pub(super) fn drain_events_up_to<E: QueuedEvent>(
        &self,
        limit: usize,
    ) -> std::collections::VecDeque<E> {
        self.pending.drain_up_to(limit)
    }
    pub(super) fn push_pointer(&self, hwnd: HWND, event: PointerEvent) {
        match self.kind() {
            WindowKind::Dock | WindowKind::DockReplica => {
                self.push_event(DockEvent::Pointer(event));
            }
            WindowKind::Status => self.push_event(StatusEvent::Pointer(event)),
            WindowKind::Search => self.push_event(SearchEvent::Pointer(event)),
            WindowKind::ContextMenu => match event {
                PointerEvent::Moved { x, y } => {
                    self.push_event(ContextMenuEvent::PointerMoved { x, y });
                }
                PointerEvent::Left => self.push_event(ContextMenuEvent::PointerLeft),
                PointerEvent::LeftButtonReleased { x, y, .. } => {
                    use windows::Win32::Foundation::POINT;
                    use windows::Win32::Graphics::Gdi::ClientToScreen;
                    let mut point = POINT { x, y };
                    let screen = unsafe { ClientToScreen(hwnd, &raw mut point) }
                        .as_bool()
                        .then_some(SignedPoint {
                            x: point.x,
                            y: point.y,
                        });
                    self.push_event(ContextMenuEvent::PointerReleased { x, y, screen });
                }
                PointerEvent::Cancelled => {
                    self.dismiss(DismissReason::Cancelled);
                }
                PointerEvent::LeftButtonPressed { x, y } => {
                    self.push_event(ContextMenuEvent::PointerPressed {
                        x,
                        y,
                        secondary: false,
                    });
                }
            },
            WindowKind::Switcher => match event {
                PointerEvent::Moved { x, y } => {
                    self.push_event(SwitcherEvent::PointerMoved { x, y });
                }
                PointerEvent::Left => self.push_event(SwitcherEvent::PointerLeft),
                PointerEvent::LeftButtonReleased { x, y, .. } => {
                    self.push_event(SwitcherEvent::PointerReleased { x, y });
                }
                PointerEvent::LeftButtonPressed { x, y } => {
                    self.push_event(SwitcherEvent::PointerPressed { x, y });
                }
                PointerEvent::Cancelled => {
                    self.push_event(SwitcherEvent::PointerCancelled);
                }
            },
        }
    }

    pub fn has_pending_events(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn set_corner_radius(&self, corner_radius: u32) {
        self.corner_radius.set(corner_radius);
    }
    pub fn clear_events(&self) {
        self.pending.clear();
        self.text_input.borrow_mut().reset();
        self.left_press_shift.set(None);
    }

    pub(super) fn advance_interaction(&self) {
        self.interaction_generation
            .set(self.interaction_generation.get().wrapping_add(1));
        self.clear_events();
    }

    pub(super) fn discard_dock_input(&self) -> bool {
        if !self.pending.discard_dock_input() {
            return false;
        }
        self.left_press_shift.set(None);
        true
    }

    pub(super) fn discard_search_pointer(&self) {
        self.pending.clear_search_pointer();
        self.left_press_shift.set(None);
    }

    pub(super) fn advance_switcher_input(&self) {
        self.interaction_generation
            .set(self.interaction_generation.get().wrapping_add(1));
        self.pending.clear_switcher_input();
        self.left_press_shift.set(None);
    }

    pub(super) fn accepts_dismiss(&self, request: DismissRequest) -> bool {
        request.generation == self.interaction_generation.get()
    }

    pub(super) fn drain_interaction<E: QueuedEvent>(
        &self,
        limit: usize,
    ) -> InteractionEvents<E> {
        let events = self.pending.drain_up_to(limit);
        InteractionEvents {
            drained: events.len(),
            events,
            generation: self.interaction_generation.get(),
            current: Rc::downgrade(&self.interaction_generation),
        }
    }

    fn dismiss(&self, reason: DismissReason) {
        let request = DismissRequest {
            reason,
            generation: self.interaction_generation.get(),
        };
        match self.kind() {
            WindowKind::Search => self.push_event(SearchEvent::DismissRequested(request)),
            WindowKind::ContextMenu => {
                self.push_event(ContextMenuEvent::DismissRequested(request));
            }
            _ => {}
        }
    }

    fn kind(&self) -> WindowKind {
        self.pending.kind()
    }
    pub fn set_animation_active(&self, hwnd: HWND, active: bool) -> Result<()> {
        if self.animation_active.get() == active {
            return Ok(());
        }

        if active {
            ANIMATION_TIMER.start(hwnd)?;
            self.animation_active.set(true);
        } else {
            self.animation_active.set(false);
            ANIMATION_TIMER.stop(hwnd);
        }
        Ok(())
    }

    pub fn set_mascot_animation_deadline(
        &self,
        hwnd: HWND,
        deadline: Option<std::time::Instant>,
    ) -> Result<()> {
        if self.mascot_animation_deadline.get() == deadline {
            return Ok(());
        }
        if let Some(deadline) = deadline {
            let delay = deadline.saturating_duration_since(std::time::Instant::now());
            let millis = delay.as_millis()
                + u128::from(!delay.subsec_nanos().is_multiple_of(1_000_000));
            let interval = u32::try_from(millis).unwrap_or(u32::MAX).max(1);
            MASCOT_ANIMATION_TIMER.start_with_interval(hwnd, interval)?;
        } else {
            MASCOT_ANIMATION_TIMER.stop(hwnd);
        }
        self.mascot_animation_deadline.set(deadline);
        Ok(())
    }
}
impl Default for WindowState {
    fn default() -> Self {
        Self::with_pending(EventQueue::dock())
    }
}

fn request_dismiss(hwnd: HWND, reason: DismissReason) {
    with_window_state(hwnd, |state| state.dismiss(reason));
}

pub struct WindowClass {
    instance: HINSTANCE,
}

impl WindowClass {
    pub const NAME: windows::core::PCWSTR = w!("Lotus.NativeWindow");

    pub fn register(instance: HINSTANCE) -> Result<Self> {
        let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
        let class = WNDCLASSEXW {
            cbSize: window_class_size(),
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(window_procedure),
            hInstance: instance,
            hCursor: cursor,
            lpszClassName: Self::NAME,
            ..WNDCLASSEXW::default()
        };
        if unsafe { RegisterClassExW(&raw const class) } == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        Ok(Self { instance })
    }

    pub(super) fn create_window(
        &self,
        specification: WindowCreation,
        state: Box<WindowState>,
    ) -> Result<NativeWindow<WindowState>> {
        // SAFETY: this class is registered with window_procedure, whose creation and
        // destruction callbacks borrow WindowState and maintain its userdata lifetime.
        unsafe { NativeWindow::create(self.instance, Self::NAME, specification, state) }
    }
}

impl Drop for WindowClass {
    fn drop(&mut self) {
        let _ = unsafe { UnregisterClassW(Self::NAME, Some(self.instance)) };
    }
}

unsafe extern "system" fn window_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    catch_unwind(AssertUnwindSafe(|| dispatch(hwnd, message, wparam, lparam)))
        .unwrap_or_else(|_| {
            request_exit(WNDPROC_PANIC_EXIT_CODE);
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        })
}

fn dispatch(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    pointer_capture::dispatch(hwnd, message, wparam, lparam)
        .or_else(|| timer_paint::dispatch_timer(hwnd, message, wparam))
        .or_else(|| keyboard_text::dispatch(hwnd, message, wparam, lparam))
        .or_else(|| lifecycle::dispatch(hwnd, message, wparam, lparam))
        .or_else(|| timer_paint::dispatch_paint(hwnd, message))
        .unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, wparam, lparam) })
}

pub(super) fn with_window_state(hwnd: HWND, action: impl FnOnce(&WindowState)) {
    // Activation messages also name foreign windows. Their userdata is untyped and
    // must never be interpreted as our state. Release the registry borrow before
    // invoking an action, which may reenter the procedure through a native call.
    let state = WINDOW_STATES.with(|states| states.borrow().get(&hwnd.0.addr()).cloned());
    if let Some(state) = state {
        action(&state);
    }
}
pub(super) fn push_pointer_event(hwnd: HWND, event: PointerEvent) {
    with_window_state(hwnd, |state| state.push_pointer(hwnd, event));
}
pub(super) fn push_resize_event(hwnd: HWND, width: u32, height: u32) {
    with_window_state(hwnd, |state| match state.kind() {
        WindowKind::Dock | WindowKind::DockReplica => {
            state.push_event(DockEvent::Resized { width, height });
        }
        WindowKind::Status => state.push_event(StatusEvent::Resized { width, height }),
        WindowKind::Search => state.push_event(SearchEvent::Resized { width, height }),
        WindowKind::ContextMenu => {
            state.push_event(ContextMenuEvent::Resized { width, height });
        }
        WindowKind::Switcher => {
            state.push_event(SwitcherEvent::Resized { width, height });
        }
    });
}
pub(super) fn push_dpi_event(hwnd: HWND, dpi: u32) {
    with_window_state(hwnd, |state| match state.kind() {
        WindowKind::Dock | WindowKind::DockReplica => {
            state.push_event(DockEvent::DpiChanged { dpi });
        }
        WindowKind::Status => state.push_event(StatusEvent::DpiChanged { dpi }),
        WindowKind::Search => state.push_event(SearchEvent::DpiChanged { dpi }),
        WindowKind::ContextMenu => {
            state.push_event(ContextMenuEvent::DpiChanged { dpi });
        }
        WindowKind::Switcher => state.push_event(SwitcherEvent::DpiChanged { dpi }),
    });
}
pub(super) fn push_render_event(hwnd: HWND) {
    with_window_state(hwnd, |state| match state.kind() {
        WindowKind::Dock | WindowKind::DockReplica => {
            state.push_event(DockEvent::RenderRequested);
        }
        WindowKind::Status => state.push_event(StatusEvent::RenderRequested),
        WindowKind::Search => state.push_event(SearchEvent::RenderRequested),
        WindowKind::ContextMenu => {
            state.push_event(ContextMenuEvent::RenderRequested);
        }
        WindowKind::Switcher => state.push_event(SwitcherEvent::RenderRequested),
    });
}
pub(super) fn push_context_request(hwnd: HWND, request: DockContextRequest) {
    with_window_state(hwnd, |state| match state.kind() {
        WindowKind::Dock | WindowKind::DockReplica => {
            state.push_event(DockEvent::ContextMenuRequested(request));
        }
        WindowKind::Search => state.push_search_context_request(request),
        WindowKind::ContextMenu => {
            state.push_event(ContextMenuEvent::ContextRequested(request));
        }
        WindowKind::Status | WindowKind::Switcher => {}
    });
}
pub(super) fn push_event<E: QueuedEvent>(hwnd: HWND, event: E) {
    with_window_state(hwnd, |state| state.push_event(event));
}
pub(super) fn window_kind(hwnd: HWND) -> Option<WindowKind> {
    let mut kind = None;
    with_window_state(hwnd, |state| kind = Some(state.kind()));
    kind
}
pub(super) fn is_search_window(hwnd: HWND) -> bool {
    window_kind(hwnd) == Some(WindowKind::Search)
}
pub(super) fn is_context_menu_window(hwnd: HWND) -> bool {
    window_kind(hwnd) == Some(WindowKind::ContextMenu)
}
pub(super) fn is_dock_window(hwnd: HWND) -> bool {
    window_kind(hwnd) == Some(WindowKind::Dock)
}
pub(super) fn is_dock_context_window(hwnd: HWND) -> bool {
    matches!(
        window_kind(hwnd),
        Some(WindowKind::Dock | WindowKind::DockReplica)
    )
}
pub(super) fn initialize_window_state(hwnd: HWND, lparam: LPARAM) {
    let events = unsafe { (*(lparam.0 as *const CREATESTRUCTW)).lpCreateParams };
    if !events.is_null() {
        let pointer = events.cast::<WindowState>();
        // SAFETY: WindowClass::create_window passes an Rc-owned WindowState through
        // NativeWindow::create. Acquire a distinct owner until WM_NCDESTROY, so a
        // failed DestroyWindow cannot leave a callback pointing at released state.
        let state = unsafe {
            Rc::increment_strong_count(pointer);
            Rc::from_raw(pointer)
        };
        WINDOW_STATES.with(|states| states.borrow_mut().insert(hwnd.0.addr(), state));
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, events.addr().cast_signed()) };
    }
}
pub(super) fn clear_window_state(hwnd: HWND) {
    WINDOW_STATES.with(|states| states.borrow_mut().remove(&hwnd.0.addr()));
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
}
pub(super) fn low_word(value: usize) -> u32 {
    u32::try_from(value & 0xFFFF).unwrap_or_default()
}

pub fn start_search_clock_timer(hwnd: HWND) -> Result<()> {
    SEARCH_CLOCK_TIMER.start(hwnd)
}
pub fn set_dock_status_timer(hwnd: HWND, active: bool) -> Result<()> {
    if active {
        DOCK_STATUS_TIMER.start(hwnd)
    } else {
        DOCK_STATUS_TIMER.stop(hwnd);
        Ok(())
    }
}
pub fn set_dock_mascot_animation_deadline(
    hwnd: HWND,
    deadline: Option<std::time::Instant>,
) -> Result<()> {
    let mut result = Ok(());
    with_window_state(hwnd, |state| {
        result = state.set_mascot_animation_deadline(hwnd, deadline);
    });
    result
}
pub fn stop_search_clock_timer(hwnd: HWND) {
    SEARCH_CLOCK_TIMER.stop(hwnd);
}
pub fn start_search_focus_timer(hwnd: HWND) -> Result<()> {
    SEARCH_FOCUS_TIMER.start(hwnd)
}
pub fn stop_search_focus_timer(hwnd: HWND) {
    SEARCH_FOCUS_TIMER.stop(hwnd);
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "WNDCLASSEXW is a fixed Win32 ABI structure far smaller than u32::MAX"
)]
const fn window_class_size() -> u32 {
    size_of::<WNDCLASSEXW>() as u32
}
