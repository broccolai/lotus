use std::marker::PhantomData;
use std::rc::Rc;
use std::time::{Duration, Instant};

use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, WM_TIMER};

use crate::NativeError;

pub(crate) const INPUT_HEARTBEAT_MS: u32 = 75;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeartbeatCadence {
    Idle,
    Maintenance,
    Interactive,
    Transition,
}

/// Owns heartbeat timers on the UI thread that creates and dispatches them.
#[derive(Default)]
pub struct UiHeartbeatTimer {
    timer: Option<usize>,
    interval_ms: u32,
    next_deadline: Option<Instant>,
    _thread: PhantomData<Rc<()>>,
}

impl UiHeartbeatTimer {
    pub fn matches(&self, message: &crate::window::interaction::NativeMessage) -> bool {
        message.is_thread_message()
            && message.id() == WM_TIMER
            && self.timer == Some(message.parameter())
    }

    pub fn due(&self) -> bool {
        self.next_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    pub fn acknowledge(&mut self) {
        self.next_deadline = heartbeat_deadline(self.interval_ms);
    }

    pub fn set_cadence(&mut self, cadence: HeartbeatCadence) -> Result<(), NativeError> {
        let interval_ms = match cadence {
            HeartbeatCadence::Idle => 0,
            HeartbeatCadence::Maintenance => 1_000,
            HeartbeatCadence::Interactive => INPUT_HEARTBEAT_MS,
            HeartbeatCadence::Transition => 16,
        };
        if interval_ms == self.interval_ms {
            return Ok(());
        }

        // Create the replacement before retiring the working timer. A failed
        // allocation must not leave input supervision without its heartbeat.
        let replacement = start_heartbeat_timer(interval_ms)?;
        self.disarm();
        self.timer = replacement;
        self.interval_ms = interval_ms;
        self.next_deadline = heartbeat_deadline(interval_ms);
        Ok(())
    }
}

impl Drop for UiHeartbeatTimer {
    fn drop(&mut self) {
        self.disarm();
    }
}

impl UiHeartbeatTimer {
    fn disarm(&mut self) {
        if let Some(timer) = self.timer.take() {
            // SAFETY: only the creating thread owns this thread timer. Taking
            // the ID ensures it is retired exactly once, including on drop.
            let _ = unsafe { KillTimer(None, timer) };
        }
    }
}

fn start_heartbeat_timer(interval_ms: u32) -> Result<Option<usize>, NativeError> {
    if interval_ms == 0 {
        return Ok(None);
    }
    // SAFETY: a null window and no callback post WM_TIMER to this thread.
    let timer = unsafe { SetTimer(None, 0, interval_ms, None) };
    if timer == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    Ok(Some(timer))
}

fn heartbeat_deadline(interval_ms: u32) -> Option<Instant> {
    (interval_ms != 0)
        .then(|| Instant::now() + Duration::from_millis(u64::from(interval_ms)))
}
