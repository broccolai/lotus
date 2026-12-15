use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_SHOW, GetMessageW, MSG,
    OBJID_WINDOW, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_QUIT,
};
use windows::core::Error;

use super::taskbar_windows::{
    TaskbarWindowIdentity, is_taskbar_window, restore_verified_taskbars, taskbar_windows,
};
use super::visibility_transaction::TaskbarVisibilityTransaction;
use crate::exclusive_taskbar::ExclusiveTaskbarError;
use crate::messages::TASKBAR_EVENT as TASKBAR_EVENT_MESSAGE;
const START_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct ObserverState {
    stop: AtomicBool,
    thread_id: AtomicU32,
}

struct EventThreadRegistration<'a>(&'a ObserverState);

impl Drop for EventThreadRegistration<'_> {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        self.0.thread_id.store(0, Ordering::Release);
    }
}

pub(super) struct TaskbarEventObserver {
    thread: Option<thread::JoinHandle<()>>,
    state: Arc<ObserverState>,
}

impl TaskbarEventObserver {
    pub(super) fn start() -> Result<Self, ExclusiveTaskbarError> {
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let state = Arc::new(ObserverState::default());
        let thread_state = Arc::clone(&state);
        let thread = thread::Builder::new()
            .name("lotus-taskbar-events".into())
            .spawn(move || taskbar_event_loop(&ready_tx, &thread_state))?;

        match ready_rx.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                thread: Some(thread),
                state,
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(ExclusiveTaskbarError::EventObserver(error.into()))
            }
            Err(_) => {
                state.stop.store(true, Ordering::Release);
                post_quit(state.thread_id.load(Ordering::Acquire));
                let _ = join_if_finished(thread);
                restore_verified_taskbars();
                Err(ExclusiveTaskbarError::EventObserverStopped)
            }
        }
    }

    pub(super) fn is_finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(thread::JoinHandle::is_finished)
    }

    pub(super) fn reassert_hidden(&self) {
        let thread_id = self.state.thread_id.load(Ordering::Acquire);
        if thread_id != 0 && !self.state.stop.load(Ordering::Acquire) {
            let _ = unsafe {
                PostThreadMessageW(thread_id, TASKBAR_EVENT_MESSAGE, WPARAM(0), LPARAM(0))
            };
        }
    }

    pub(super) fn shutdown(&mut self) -> bool {
        self.state.stop.store(true, Ordering::Release);
        post_quit(self.state.thread_id.load(Ordering::Acquire));
        let Some(thread) = self.thread.take() else {
            return true;
        };
        join_if_finished(thread)
    }
}

fn join_if_finished(thread: thread::JoinHandle<()>) -> bool {
    let started = Instant::now();
    while !thread.is_finished() && started.elapsed() < SHUTDOWN_TIMEOUT {
        thread::sleep(Duration::from_millis(25));
    }
    if thread.is_finished() {
        let _ = thread.join();
        true
    } else {
        false
    }
}

impl Drop for TaskbarEventObserver {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn taskbar_event_loop(ready: &mpsc::SyncSender<Result<(), Error>>, state: &ObserverState) {
    let _registration = EventThreadRegistration(state);
    let mut message = MSG::default();
    // SAFETY: A no-remove peek is the documented way to establish this thread's message queue.
    let _ = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: This call only identifies the current event-loop thread.
    let thread_id = unsafe { GetCurrentThreadId() };
    state.thread_id.store(thread_id, Ordering::Release);

    let mut hooks = ExplorerHooks::default();
    match hooks.rebind() {
        Ok(()) => (),
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    }

    let mut windows = TaskbarVisibilityTransaction::start();
    if state.stop.load(Ordering::Acquire) {
        return;
    }
    windows.hide_existing();
    if ready.send(Ok(())).is_err() {
        return;
    }

    loop {
        // SAFETY: `message` remains writable and this thread owns its message queue.
        let result = unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0;
        if result < 0 {
            crate::diagnostics::record_error(
                "exclusive_taskbar.message_pump",
                &Error::from_thread(),
            );
            break;
        }
        if result == 0 || state.stop.load(Ordering::Acquire) {
            break;
        }
        if message.message == TASKBAR_EVENT_MESSAGE {
            if message.wParam.0 == 0 {
                if let Err(error) = hooks.rebind() {
                    crate::diagnostics::record_error(
                        "exclusive_taskbar.observer_rebind",
                        &error,
                    );
                    break;
                }
                windows.hide_existing();
            } else {
                let hwnd = HWND(std::ptr::with_exposed_provenance_mut(message.wParam.0));
                windows.hide(hwnd);
            }
        }
    }

    drop(hooks);
}

#[derive(Default)]
struct ExplorerHooks {
    processes: Vec<u32>,
    registrations: Vec<OwnedWinEventHook>,
}

impl ExplorerHooks {
    fn rebind(&mut self) -> Result<(), Error> {
        let mut processes: Vec<_> = taskbar_windows()
            .into_iter()
            .filter_map(TaskbarWindowIdentity::capture)
            .map(TaskbarWindowIdentity::process_id)
            .collect();
        processes.sort_unstable();
        processes.dedup();
        // TaskbarCreated and lease refreshes retry discovery. PID zero would
        // subscribe to every process on the desktop during an Explorer restart.
        if processes == self.processes {
            return Ok(());
        }
        let mut registrations = Vec::new();
        for &pid in &processes {
            for event in [
                EVENT_OBJECT_CREATE,
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_LOCATIONCHANGE,
            ] {
                registrations.push(OwnedWinEventHook::install(event, pid)?);
            }
        }
        self.registrations = registrations;
        self.processes = processes;
        Ok(())
    }
}

fn post_quit(thread_id: u32) {
    if thread_id != 0 {
        // SAFETY: A nonzero published ID belongs to the event thread's live queue.
        let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

struct OwnedWinEventHook(HWINEVENTHOOK);

impl OwnedWinEventHook {
    fn install(event: u32, process_id: u32) -> Result<Self, Error> {
        // SAFETY: The static callback contains no borrowed state. Out-of-context delivery keeps
        // Lotus code outside Explorer, and this process owns a pumping message queue.
        let hook = unsafe {
            SetWinEventHook(
                event,
                event,
                None,
                Some(taskbar_event_callback),
                process_id,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            Err(Error::from_thread())
        } else {
            Ok(Self(hook))
        }
    }
}

impl Drop for OwnedWinEventHook {
    fn drop(&mut self) {
        // SAFETY: This guard owns the successful event-hook registration exactly once.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

unsafe extern "system" fn taskbar_event_callback(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object_id: i32,
    _child_id: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if hwnd.0.is_null() || object_id != OBJID_WINDOW.0 || !is_taskbar_window(hwnd) {
        return;
    }

    // WINEVENT_OUTOFCONTEXT delivers on the thread that registered the hook.
    // Route to that thread's queue so a retiring observer cannot affect a replacement.
    let thread_id = unsafe { GetCurrentThreadId() };
    let _ = unsafe {
        PostThreadMessageW(
            thread_id,
            TASKBAR_EVENT_MESSAGE,
            WPARAM(hwnd.0.addr()),
            LPARAM(0),
        )
    };
}
