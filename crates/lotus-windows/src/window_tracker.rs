mod diagnostics;
mod enumeration;
mod events;
mod foreground;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use lotus_core::application::{WindowApplicationFacts, is_reliable_registered_id};
use lotus_core::window::{TrackedWindowKey, WindowId, WindowInfo};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, GetWindowThreadProcessId, IsWindow, KillTimer, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, TranslateMessage, WM_QUIT,
    WM_TIMER,
};
use windows::core::Error;

pub(crate) use self::enumeration::process_image_path;
use crate::application_identity::window_application_identity_in_apartment;
use crate::background_worker::BackgroundWorker;
use crate::launch::ComApartment;
use crate::responsiveness::METRICS;
use crate::{NativeError, WindowHandle};

const MAX_RECONCILE_INTERVAL_MS: u32 = 30_000;
const UI_WAKE_RETRY_INTERVAL: Duration = Duration::from_secs(1);
const STALE_TARGET_TOMBSTONE_LIFETIME: Duration = Duration::from_secs(2);
const APPLICATION_FACTS_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const IDENTITY_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(50),
    Duration::from_millis(250),
    Duration::from_secs(1),
];

static STALE_TARGETS: std::sync::LazyLock<Mutex<Vec<(TrackedWindowKey, Instant)>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));
static TRACKED_WINDOWS: std::sync::LazyLock<Mutex<TrackedWindowRegistry>> =
    std::sync::LazyLock::new(|| Mutex::new(TrackedWindowRegistry::default()));

#[derive(Default)]
struct TrackedWindowRegistry {
    next_incarnation: u64,
    windows: Vec<TrackedWindowLifetime>,
}

#[derive(Clone, Copy)]
struct TrackedWindowLifetime {
    key: TrackedWindowKey,
    process_creation_time: Option<u64>,
    observed_at: u32,
}

pub(crate) fn is_current_tracked_window(key: TrackedWindowKey) -> bool {
    let started = Instant::now();
    let Ok(registry) = TRACKED_WINDOWS.lock() else {
        METRICS.record_tracked_window_registry_lock(started.elapsed());
        return false;
    };
    METRICS.record_tracked_window_registry_lock(started.elapsed());
    registry.contains(key)
}

impl TrackedWindowRegistry {
    fn assign(
        &mut self,
        windows: &mut [WindowInfo],
        process_cache: &enumeration::ProcessMetadataCache,
    ) {
        self.windows
            .retain(|lifetime| windows.iter().any(|window| window.id == lifetime.key.id));
        for window in windows {
            let process_creation_time = process_cache.creation_time(window.process_id);
            let current_key = self
                .windows
                .iter()
                .find(|lifetime| {
                    lifetime.key.id == window.id
                        && lifetime.key.process_id == window.process_id
                        && lifetime.process_creation_time == process_creation_time
                })
                .map(|lifetime| lifetime.key);
            let key = if let Some(key) = current_key {
                key
            } else {
                self.next_incarnation = self.next_incarnation.wrapping_add(1).max(1);
                let key = TrackedWindowKey {
                    id: window.id,
                    process_id: window.process_id,
                    incarnation: self.next_incarnation,
                };
                self.windows.retain(|candidate| candidate.key.id != key.id);
                self.windows.push(TrackedWindowLifetime {
                    key,
                    process_creation_time,
                    observed_at: unsafe { GetTickCount() },
                });
                key
            };
            window.incarnation = key.incarnation;
        }
    }

    fn contains(&self, key: TrackedWindowKey) -> bool {
        self.windows.iter().any(|candidate| candidate.key == key)
    }

    fn retire(&mut self, key: TrackedWindowKey) {
        self.windows.retain(|candidate| candidate.key != key);
    }

    fn retirement_key(&self, id: WindowId, event_time: u32) -> Option<TrackedWindowKey> {
        self.windows
            .iter()
            .find(|lifetime| lifetime.key.id == id)
            .filter(|lifetime| !event_precedes(event_time, lifetime.observed_at))
            .map(|lifetime| lifetime.key)
    }

    fn invalidate_all(&mut self) {
        self.windows.clear();
    }
}

pub(crate) fn is_live_tracked_window(key: TrackedWindowKey) -> bool {
    with_live_tracked_window(key, |_| ()).is_some()
}

pub(crate) fn with_live_tracked_window<T>(
    key: TrackedWindowKey,
    operation: impl FnOnce(HWND) -> T,
) -> Option<T> {
    let Ok(address) = usize::try_from(key.id.get()) else {
        return None;
    };
    if address == 0 {
        return None;
    }
    if !is_current_tracked_window(key) {
        return None;
    }
    let hwnd = HWND(std::ptr::with_exposed_provenance_mut::<c_void>(address));
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }
    let mut process_id = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
    if process_id != key.process_id {
        return None;
    }

    let result = operation(hwnd);
    let still_current = is_current_tracked_window(key);
    let still_matches = unsafe { IsWindow(Some(hwnd)) }.as_bool() && {
        let mut process_id = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
        process_id == key.process_id
    };
    (still_current && still_matches).then_some(result)
}

const fn event_precedes(event_time: u32, observed_at: u32) -> bool {
    event_time != observed_at && observed_at.wrapping_sub(event_time) < (u32::MAX / 2)
}

pub(crate) fn report_stale_target(key: TrackedWindowKey) {
    if let Ok(mut registry) = TRACKED_WINDOWS.lock() {
        registry.retire(key);
    }
    if let Ok(mut stale) = STALE_TARGETS.lock() {
        tombstone_target(&mut stale, key, Instant::now());
    }

    events::request_immediate_reconcile();
}

fn tombstone_target(
    stale: &mut Vec<(TrackedWindowKey, Instant)>,
    key: TrackedWindowKey,
    now: Instant,
) {
    stale.retain(|(_, expires)| *expires > now);
    if !stale.iter().any(|(candidate, _)| *candidate == key) {
        stale.push((key, now + STALE_TARGET_TOMBSTONE_LIFETIME));
    }
}

pub struct WindowTracker {
    shared: Arc<SharedState>,
    worker: BackgroundWorker,
    windows: Arc<[WindowInfo]>,
    own_process_id: u32,
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    fullscreen_revision: u64,
    presentation_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowTrackerEvent {
    SnapshotRefreshed,
    FullscreenRefreshed,
}

struct SharedState {
    latest: Mutex<PublishedSnapshot>,
    ui_thread: u32,
    worker_thread: std::sync::atomic::AtomicU32,
    snapshot_pending: AtomicBool,
    running: AtomicBool,
}

#[derive(Clone)]
struct PublishedSnapshot {
    windows: Arc<[WindowInfo]>,
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    fullscreen_revision: u64,
}

impl Default for PublishedSnapshot {
    fn default() -> Self {
        Self {
            windows: Arc::from([]),
            fullscreen_window: None,
            window_revision: 0,
            fullscreen_revision: 0,
        }
    }
}

struct WorkerState {
    own_process_id: u32,
    shared: Arc<SharedState>,
    windows: Arc<[WindowInfo]>,
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    fullscreen_revision: u64,
    failures: u32,
    debounce_timer: Option<usize>,
    identity_timer: Option<usize>,
    reconcile_timer: usize,
    last_ui_wake_attempt: Option<Instant>,
    process_cache: enumeration::ProcessMetadataCache,
    application_facts: HashMap<TrackedWindowKey, CachedApplicationFacts>,
    identity_stabilization: HashMap<TrackedWindowKey, IdentityStabilization>,
}

struct CachedApplicationFacts {
    facts: WindowApplicationFacts,
    refresh_at: Instant,
}

#[derive(Clone, Copy)]
struct IdentityStabilization {
    retry_index: usize,
    retry_at: Instant,
}

impl IdentityStabilization {
    fn first(now: Instant) -> Self {
        Self::at_retry(0, now)
    }

    fn next(self, now: Instant) -> Option<Self> {
        let retry_index = self.retry_index + 1;
        (retry_index < IDENTITY_RETRY_DELAYS.len())
            .then(|| Self::at_retry(retry_index, now))
    }

    fn at_retry(retry_index: usize, now: Instant) -> Self {
        Self {
            retry_index,
            retry_at: now + IDENTITY_RETRY_DELAYS[retry_index],
        }
    }
}

impl WindowTracker {
    pub fn start(mode: crate::startup::StartupMode) -> Result<Self, NativeError> {
        let (own_process_id, ui_thread) =
            unsafe { (GetCurrentProcessId(), GetCurrentThreadId()) };
        let shared = Arc::new(SharedState {
            latest: Mutex::new(PublishedSnapshot::default()),
            ui_thread,
            worker_thread: std::sync::atomic::AtomicU32::new(0),
            snapshot_pending: AtomicBool::new(false),
            running: AtomicBool::new(true),
        });
        let (startup_sender, startup_receiver) = mpsc::sync_channel(1);
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("lotus-window-tracker".to_owned())
            .spawn(move || {
                run_worker(
                    own_process_id,
                    worker_shared,
                    startup_sender,
                    mode.allows_shell_integration(),
                );
            })
            .map_err(|error| Error::new(E_FAIL, error.to_string()))?;

        let stop_shared = Arc::clone(&shared);
        let worker = BackgroundWorker::new(worker, move || {
            stop_shared.running.store(false, AtomicOrdering::Release);
            request_worker_stop(&stop_shared);
        });

        match startup_receiver.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(_)) => {}
            Ok(Err(message)) => {
                return Err(Error::new(E_FAIL, message).into());
            }
            Err(_) => {
                return Err(Error::new(E_FAIL, "Lotus window tracker did not start").into());
            }
        }
        let snapshot = {
            let latest = shared.latest.lock().map_err(|_| {
                Error::new(E_FAIL, "Lotus window tracker state is unavailable")
            })?;
            shared
                .snapshot_pending
                .store(false, AtomicOrdering::Release);
            latest.clone()
        };

        Ok(Self {
            shared,
            worker,
            windows: snapshot.windows,
            own_process_id,
            fullscreen_window: snapshot.fullscreen_window,
            window_revision: snapshot.window_revision,
            fullscreen_revision: snapshot.fullscreen_revision,
            presentation_revision: 0,
        })
    }

    pub fn is_running(&self) -> bool {
        self.shared.running.load(AtomicOrdering::Acquire) && self.worker.is_running()
    }

    pub fn current_windows(&self) -> &[WindowInfo] {
        self.windows.as_ref()
    }

    pub const fn window_revision(&self) -> u64 {
        self.window_revision
    }

    pub const fn fullscreen_window(&self) -> Option<WindowId> {
        self.fullscreen_window
    }

    pub fn fullscreen_on_same_monitor(&self, window: WindowHandle) -> bool {
        foreground::observe_fullscreen_window(self.own_process_id)
            .into_iter()
            .filter_map(foreground::hwnd_from_window_id)
            .any(|fullscreen| foreground::same_monitor(window.raw(), fullscreen))
    }

    pub fn set_shell_fullscreen(&mut self, fullscreen: bool) {
        let observed = foreground::observe_fullscreen_window(self.own_process_id);
        if self.fullscreen_window != observed {
            self.fullscreen_window = observed;
            self.presentation_revision = self.presentation_revision.wrapping_add(1);
        }
        crate::diagnostics::record_diagnostic(
            "window_tracker.shell_fullscreen_notification",
            if fullscreen {
                "hint=entered foreground=refreshed"
            } else {
                "hint=exited foreground=refreshed"
            },
        );
    }

    pub const fn presentation_revision(&self) -> u64 {
        self.presentation_revision
    }

    pub(crate) fn append_diagnostics(
        &self,
        output: &mut String,
        pseudonymizer: &crate::diagnostics::Pseudonymizer,
    ) {
        diagnostics::append_tracker_report(output, pseudonymizer, self);
    }

    pub fn drain_published_snapshot(
        &mut self,
    ) -> Result<Option<WindowTrackerEvent>, NativeError> {
        let snapshot = if self.is_running() {
            if !self
                .shared
                .snapshot_pending
                .swap(false, AtomicOrdering::AcqRel)
            {
                return Ok(None);
            }
            self.shared
                .latest
                .lock()
                .map_err(|_| {
                    Error::new(E_FAIL, "Lotus window tracker state is unavailable")
                })?
                .clone()
        } else {
            self.shared
                .snapshot_pending
                .store(false, AtomicOrdering::Release);
            retired_snapshot(
                &self.windows,
                self.fullscreen_window,
                self.window_revision,
                self.fullscreen_revision,
            )
        };
        let event = observe_published_snapshot(
            &mut self.windows,
            &mut self.fullscreen_window,
            &mut self.window_revision,
            &mut self.fullscreen_revision,
            snapshot,
        );
        if event.is_some() {
            self.presentation_revision = self.presentation_revision.wrapping_add(1);
        }

        Ok(event)
    }

    pub fn refresh_fullscreen(&mut self) {
        let observed = foreground::observe_fullscreen_window(self.own_process_id);
        if self.fullscreen_window != observed {
            self.fullscreen_window = observed;
            self.presentation_revision = self.presentation_revision.wrapping_add(1);
        }
    }
}

// Declared before COM, hooks and timers so their owning-thread cleanup finishes
// before another tracker can claim the global callback and incarnation registry.
struct TrackerWorkerCompletion {
    shared: Arc<SharedState>,
    callback_thread: Option<u32>,
}

impl Drop for TrackerWorkerCompletion {
    fn drop(&mut self) {
        mark_worker_stopped(&self.shared);
        if let Some(thread_id) = self.callback_thread {
            if let Ok(mut registry) = TRACKED_WINDOWS.lock() {
                registry.invalidate_all();
            }
            events::release_callback_thread(thread_id);
        }
        self.shared.worker_thread.store(0, AtomicOrdering::Release);
    }
}

fn mark_worker_stopped(shared: &SharedState) {
    if !shared.running.swap(false, AtomicOrdering::AcqRel) {
        return;
    }
    shared.snapshot_pending.store(true, AtomicOrdering::Release);
    crate::diagnostics::record_diagnostic(
        "window_tracker.worker_exit",
        "The window tracker stopped; its published windows have retired",
    );
    let _ = unsafe {
        PostThreadMessageW(
            shared.ui_thread,
            events::REFRESH_MESSAGE,
            WPARAM(0),
            LPARAM(0),
        )
    };
}

fn run_worker(
    own_process_id: u32,
    shared: Arc<SharedState>,
    startup: mpsc::SyncSender<Result<PublishedSnapshot, String>>,
    hooks_allowed: bool,
) {
    let mut completion = TrackerWorkerCompletion {
        shared: Arc::clone(&shared),
        callback_thread: None,
    };
    if !shared.running.load(AtomicOrdering::Acquire) {
        return;
    }
    let Some(_apartment) = ComApartment::enter() else {
        let _ = startup.send(Err(
            "Lotus window tracker could not initialize COM".to_owned()
        ));
        return;
    };
    let mut message = MSG::default();
    let _ = unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE) };
    let thread_id = unsafe { GetCurrentThreadId() };
    if !events::claim_callback_thread(thread_id) {
        let _ = startup.send(Err("a Lotus window tracker is already active".to_owned()));
        return;
    }
    completion.callback_thread = Some(thread_id);
    shared
        .worker_thread
        .store(thread_id, AtomicOrdering::Release);
    if !shared.running.load(AtomicOrdering::Acquire) {
        return;
    }
    let _hooks = match if hooks_allowed {
        events::install_hooks()
    } else {
        Ok(Vec::new())
    } {
        Ok(hooks) => hooks,
        Err(error) => {
            let _ = startup.send(Err(error.to_string()));
            return;
        }
    };
    let reconcile_timer = create_thread_timer(events::RECONCILE_INTERVAL_MS);
    if reconcile_timer == 0 {
        let error = Error::from_thread();
        let _ = startup.send(Err(error.to_string()));
        return;
    }

    let mut state = WorkerState {
        own_process_id,
        shared,
        windows: Arc::from([]),
        fullscreen_window: None,
        window_revision: 0,
        fullscreen_revision: 0,
        failures: 0,
        debounce_timer: None,
        identity_timer: None,
        reconcile_timer,
        last_ui_wake_attempt: None,
        process_cache: enumeration::ProcessMetadataCache::default(),
        application_facts: HashMap::new(),
        identity_stabilization: HashMap::new(),
    };
    state.refresh();
    if !state.shared.running.load(AtomicOrdering::Acquire) {
        let _ = startup.send(Err(
            "Lotus window tracker was stopped during startup".to_owned()
        ));
        return;
    }
    let _ = startup.send(Ok(state.snapshot()));
    drop(startup);
    events::activate_callbacks();

    worker_message_loop(&mut state);
}

fn worker_message_loop(state: &mut WorkerState) {
    let mut message = MSG::default();
    while state.shared.running.load(AtomicOrdering::Acquire) {
        let received = unsafe { GetMessageW(&raw mut message, None, 0, 0) }.0;
        if received <= 0 {
            if received < 0 {
                crate::diagnostics::record_error(
                    "window_tracker.message_pump",
                    &Error::from_thread(),
                );
            }
            break;
        }
        if !state.shared.running.load(AtomicOrdering::Acquire) {
            break;
        }
        match message.message {
            events::REFRESH_MESSAGE => state.restart_debounce_timer(),
            WM_TIMER if state.debounce_timer == Some(message.wParam.0) => {
                state.cancel_debounce_timer();
                events::clear_refresh_notification();
                state.refresh();
            }
            WM_TIMER if state.identity_timer == Some(message.wParam.0) => {
                state.cancel_identity_timer();
                state.refresh();
            }
            WM_TIMER if message.wParam.0 == state.reconcile_timer => state.refresh(),
            events::IMMEDIATE_RECONCILE_MESSAGE => state.refresh(),
            events::SHUTDOWN_MESSAGE | WM_QUIT => break,
            _ => unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            },
        }
        state.retry_pending_ui_wake();
    }
}

impl WorkerState {
    fn refresh(&mut self) {
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        METRICS.record_tracker_worker_refresh_execution();
        self.apply_retirement_evidence();
        let enumeration_started = Instant::now();
        let Ok(mut windows) =
            enumeration::enumerate_windows(self.own_process_id, &mut self.process_cache)
        else {
            METRICS.record_window_enumeration(enumeration_started.elapsed());
            self.failures = self.failures.saturating_add(1);
            self.reschedule_reconcile();
            return;
        };
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        assign_window_incarnations(&mut windows, &self.process_cache);
        suppress_stale_targets(&mut windows, Instant::now());
        self.hydrate_application_facts(&mut windows);
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        METRICS.record_window_enumeration(enumeration_started.elapsed());

        self.failures = 0;
        self.reschedule_reconcile();
        let fullscreen_window = foreground::observe_fullscreen_window(self.own_process_id);
        let windows_changed = !same_window_snapshot(&self.windows, &windows);
        let fullscreen_changed = self.fullscreen_window != fullscreen_window;
        if !windows_changed && !fullscreen_changed {
            METRICS.record_window_unchanged();
            return;
        }

        if windows_changed {
            self.windows = Arc::from(windows);
            self.window_revision = self.window_revision.wrapping_add(1);
        }
        self.fullscreen_window = fullscreen_window;
        if fullscreen_changed {
            self.fullscreen_revision = self.fullscreen_revision.wrapping_add(1);
        }
        self.publish();
    }

    fn apply_retirement_evidence(&mut self) {
        let evidence = events::take_retirement_evidence();
        if evidence.overflowed {
            if let Ok(mut registry) = TRACKED_WINDOWS.lock() {
                registry.invalidate_all();
            }
            self.application_facts.clear();
            self.identity_stabilization.clear();
            return;
        }

        if evidence.destroyed.is_empty() {
            return;
        }
        if let Ok(mut registry) = TRACKED_WINDOWS.lock() {
            for destroyed in evidence.destroyed {
                if let Some(key) =
                    registry.retirement_key(destroyed.id, destroyed.event_time)
                {
                    registry.retire(key);
                }
            }
        }
    }

    fn snapshot(&self) -> PublishedSnapshot {
        PublishedSnapshot {
            windows: Arc::clone(&self.windows),
            fullscreen_window: self.fullscreen_window,
            window_revision: self.window_revision,
            fullscreen_revision: self.fullscreen_revision,
        }
    }

    fn hydrate_application_facts(&mut self, windows: &mut [WindowInfo]) {
        self.application_facts
            .retain(|key, _| windows.iter().any(|window| window.key() == *key));
        self.identity_stabilization
            .retain(|key, _| windows.iter().any(|window| window.key() == *key));

        for window in windows {
            if !self.shared.running.load(AtomicOrdering::Acquire) {
                break;
            }
            let key = window.key();
            let now = Instant::now();
            let retry = self.identity_stabilization.get(&key).copied();
            if self
                .application_facts
                .get(&key)
                .is_some_and(|cached| cached.refresh_at > now)
                && retry.is_none_or(|stabilization| stabilization.retry_at > now)
            {
                METRICS.record_window_identity_fact(true, Duration::ZERO);
                self.apply_cached_application_facts(window);
                continue;
            }

            self.refresh_application_facts(window, retry, now);
        }

        self.reschedule_identity_timer();
    }

    fn apply_cached_application_facts(&self, window: &mut WindowInfo) {
        let process_app_user_model_id =
            window.application_facts.process_app_user_model_id.clone();
        let Some(facts) = self.application_facts.get(&window.key()) else {
            return;
        };
        window.application_facts.clone_from(&facts.facts);
        window.application_facts.process_app_user_model_id = process_app_user_model_id;
    }

    fn refresh_application_facts(
        &mut self,
        window: &mut WindowInfo,
        retry: Option<IdentityStabilization>,
        now: Instant,
    ) {
        let process_app_user_model_id =
            window.application_facts.process_app_user_model_id.clone();
        let started = Instant::now();
        let key = window.key();
        let cached = self.application_facts.get(&key);
        let is_initial = cached.is_none();
        let mut facts = cached
            .map(|cached| cached.facts.clone())
            .unwrap_or_default();
        if let Some(observation) = window_application_identity_in_apartment(window.id) {
            observation.apply_to(&mut facts);
        }
        facts.process_app_user_model_id = process_app_user_model_id;
        METRICS.record_window_identity_fact(false, started.elapsed());

        let stabilized = has_strong_window_identity(&facts);
        self.application_facts.insert(
            key,
            CachedApplicationFacts {
                facts: facts.clone(),
                // Schedule from completion: a slow provider must not create a retry spin.
                refresh_at: Instant::now() + APPLICATION_FACTS_REFRESH_INTERVAL,
            },
        );
        window.application_facts = facts;

        match (stabilized, retry) {
            (true, _) => {
                self.identity_stabilization.remove(&key);
            }
            (false, Some(stabilization)) => match stabilization.next(now) {
                Some(next) => {
                    self.identity_stabilization.insert(key, next);
                }
                None => {
                    self.identity_stabilization.remove(&key);
                }
            },
            (false, None) if is_initial => {
                self.identity_stabilization
                    .insert(key, IdentityStabilization::first(now));
            }
            (false, None) => {}
        }
    }

    fn publish(&mut self) {
        METRICS.record_window_publish();
        let Ok(mut stale) = STALE_TARGETS.lock() else {
            return;
        };
        stale.retain(|(_, expires)| *expires > Instant::now());
        let snapshot = publish_pending_snapshot(
            &mut self.windows,
            self.fullscreen_window,
            &mut self.window_revision,
            self.fullscreen_revision,
            &stale,
        );
        let Ok(mut latest) = self.shared.latest.lock() else {
            return;
        };
        *latest = snapshot;
        drop(latest);
        drop(stale);
        if self
            .shared
            .snapshot_pending
            .swap(true, AtomicOrdering::AcqRel)
        {
            METRICS.record_tracker_ui_wake_coalesced();
        } else {
            self.post_ui_wake();
        }
    }

    fn post_ui_wake(&mut self) {
        self.last_ui_wake_attempt = Some(Instant::now());
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        if unsafe {
            PostThreadMessageW(
                self.shared.ui_thread,
                events::REFRESH_MESSAGE,
                WPARAM(0),
                LPARAM(0),
            )
        }
        .is_err()
        {
            METRICS.record_tracker_ui_wake_post_failure();
        } else {
            METRICS.record_tracker_ui_wake_posted();
        }
    }

    fn retry_pending_ui_wake(&mut self) {
        if !self.shared.snapshot_pending.load(AtomicOrdering::Acquire)
            || !self.shared.running.load(AtomicOrdering::Acquire)
        {
            return;
        }
        if self
            .last_ui_wake_attempt
            .is_some_and(|last| last.elapsed() < UI_WAKE_RETRY_INTERVAL)
        {
            return;
        }
        self.post_ui_wake();
    }

    fn restart_debounce_timer(&mut self) {
        let timer = create_thread_timer(events::REFRESH_DELAY_MS);
        if timer == 0 {
            if self.debounce_timer.is_none() {
                events::clear_refresh_notification();
                self.refresh();
            }
            return;
        }
        self.cancel_debounce_timer();
        self.debounce_timer = Some(timer);
    }

    fn cancel_debounce_timer(&mut self) {
        if let Some(timer) = self.debounce_timer.take() {
            cancel_timer(timer);
        }
    }

    fn reschedule_identity_timer(&mut self) {
        self.cancel_identity_timer();
        let Some(retry_at) = self
            .identity_stabilization
            .values()
            .map(|stabilization| stabilization.retry_at)
            .chain(
                self.application_facts
                    .values()
                    .map(|cached| cached.refresh_at),
            )
            .min()
        else {
            return;
        };
        let interval = retry_at
            .saturating_duration_since(Instant::now())
            .as_millis()
            .max(1)
            .try_into()
            .unwrap_or(u32::MAX);
        let timer = create_thread_timer(interval);
        if timer != 0 {
            self.identity_timer = Some(timer);
        }
    }

    fn cancel_identity_timer(&mut self) {
        if let Some(timer) = self.identity_timer.take() {
            cancel_timer(timer);
        }
    }

    fn reschedule_reconcile(&mut self) {
        let multiplier = 1_u32.checked_shl(self.failures.min(4)).unwrap_or(u32::MAX);
        let interval = events::RECONCILE_INTERVAL_MS
            .saturating_mul(multiplier)
            .min(MAX_RECONCILE_INTERVAL_MS);
        let timer = create_thread_timer(interval);
        if timer == 0 {
            return;
        }
        cancel_timer(self.reconcile_timer);
        self.reconcile_timer = timer;
    }

    fn cancel_timers(&mut self) {
        self.cancel_debounce_timer();
        self.cancel_identity_timer();
        cancel_timer(self.reconcile_timer);
    }
}

fn has_strong_window_identity(facts: &WindowApplicationFacts) -> bool {
    facts
        .window_app_user_model_id
        .as_deref()
        .is_some_and(is_reliable_registered_id)
        || facts
            .relaunch
            .as_ref()
            .is_some_and(|relaunch| relaunch.arguments.is_some())
}

fn assign_window_incarnations(
    windows: &mut [WindowInfo],
    process_cache: &enumeration::ProcessMetadataCache,
) {
    if let Ok(mut registry) = TRACKED_WINDOWS.lock() {
        registry.assign(windows, process_cache);
    }
}

fn suppress_stale_targets(windows: &mut Vec<WindowInfo>, now: Instant) {
    let Ok(mut stale) = STALE_TARGETS.lock() else {
        return;
    };
    stale.retain(|(_, expires)| *expires > now);
    filter_stale_windows(windows, &stale);
}

fn filter_stale_windows(
    windows: &mut Vec<WindowInfo>,
    stale: &[(TrackedWindowKey, Instant)],
) {
    windows.retain(|window| !stale.iter().any(|(key, _)| *key == window.key()));
}

fn snapshot_for_publication(
    windows: &Arc<[WindowInfo]>,
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    fullscreen_revision: u64,
    stale: &[(TrackedWindowKey, Instant)],
) -> PublishedSnapshot {
    let mut published_windows = windows.as_ref().to_vec();
    filter_stale_windows(&mut published_windows, stale);
    let filtered = published_windows.as_slice() != windows.as_ref();
    PublishedSnapshot {
        windows: Arc::from(published_windows),
        fullscreen_window,
        window_revision: window_revision.wrapping_add(u64::from(filtered)),
        fullscreen_revision,
    }
}

fn publish_pending_snapshot(
    windows: &mut Arc<[WindowInfo]>,
    fullscreen_window: Option<WindowId>,
    window_revision: &mut u64,
    fullscreen_revision: u64,
    stale: &[(TrackedWindowKey, Instant)],
) -> PublishedSnapshot {
    let snapshot = snapshot_for_publication(
        windows,
        fullscreen_window,
        *window_revision,
        fullscreen_revision,
        stale,
    );
    if snapshot.windows != *windows {
        *windows = Arc::clone(&snapshot.windows);
        *window_revision = snapshot.window_revision;
    }
    snapshot
}

fn retired_snapshot(
    windows: &[WindowInfo],
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    fullscreen_revision: u64,
) -> PublishedSnapshot {
    PublishedSnapshot {
        windows: Arc::from([]),
        fullscreen_window: None,
        window_revision: window_revision.wrapping_add(u64::from(!windows.is_empty())),
        fullscreen_revision: fullscreen_revision
            .wrapping_add(u64::from(fullscreen_window.is_some())),
    }
}

fn observe_published_snapshot(
    windows: &mut Arc<[WindowInfo]>,
    fullscreen_window: &mut Option<WindowId>,
    window_revision: &mut u64,
    fullscreen_revision: &mut u64,
    snapshot: PublishedSnapshot,
) -> Option<WindowTrackerEvent> {
    let windows_changed = *window_revision != snapshot.window_revision;
    let fullscreen_changed = *fullscreen_revision != snapshot.fullscreen_revision;
    *windows = snapshot.windows;
    *fullscreen_window = snapshot.fullscreen_window;
    *window_revision = snapshot.window_revision;
    *fullscreen_revision = snapshot.fullscreen_revision;

    windows_changed
        .then_some(WindowTrackerEvent::SnapshotRefreshed)
        .or_else(|| fullscreen_changed.then_some(WindowTrackerEvent::FullscreenRefreshed))
}

fn create_thread_timer(interval: u32) -> usize {
    unsafe { SetTimer(None, 0, interval, None) }
}

fn cancel_timer(timer_id: usize) {
    let _ = unsafe { KillTimer(None, timer_id) };
}

fn request_worker_stop(shared: &SharedState) {
    let thread_id = shared.worker_thread.load(AtomicOrdering::Acquire);
    if thread_id != 0 {
        let _ = unsafe {
            PostThreadMessageW(thread_id, events::SHUTDOWN_MESSAGE, WPARAM(0), LPARAM(0))
        };
    }
}

fn same_window_snapshot(previous: &[WindowInfo], current: &[WindowInfo]) -> bool {
    if previous.len() != current.len() {
        return false;
    }

    let mut sorted_current = current.iter().collect::<Vec<_>>();
    sorted_current.sort_unstable_by(|left, right| compare_window_info(left, right));

    previous.iter().all(|window| {
        sorted_current
            .binary_search_by(|candidate| compare_window_info(candidate, window))
            .is_ok()
    })
}

fn compare_window_info(left: &WindowInfo, right: &WindowInfo) -> Ordering {
    left.id
        .cmp(&right.id)
        .then_with(|| left.process_id.cmp(&right.process_id))
        .then_with(|| left.incarnation.cmp(&right.incarnation))
        .then_with(|| left.title.cmp(&right.title))
        .then_with(|| left.executable_path.cmp(&right.executable_path))
        .then_with(|| left.application_facts.cmp(&right.application_facts))
}

impl Drop for WorkerState {
    fn drop(&mut self) {
        // Publish terminal health before any hook or COM cleanup can block.
        if let Ok(mut registry) = TRACKED_WINDOWS.lock() {
            registry.invalidate_all();
        }
        mark_worker_stopped(&self.shared);
        self.cancel_timers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_retirement_removes_running_windows_and_advances_both_revisions() {
        let mut windows: Arc<[WindowInfo]> = Arc::from([WindowInfo {
            id: WindowId::new(42),
            process_id: 7,
            incarnation: 9,
            title: "Retired".into(),
            executable_path: "retired.exe".into(),
            application_facts: WindowApplicationFacts::default(),
        }]);
        let mut fullscreen = Some(WindowId::new(42));
        let mut window_revision = u64::MAX;
        let mut fullscreen_revision = 9;
        let snapshot =
            retired_snapshot(&windows, fullscreen, window_revision, fullscreen_revision);
        assert_eq!(
            observe_published_snapshot(
                &mut windows,
                &mut fullscreen,
                &mut window_revision,
                &mut fullscreen_revision,
                snapshot,
            ),
            Some(WindowTrackerEvent::SnapshotRefreshed),
        );
        assert!(windows.is_empty());
        assert_eq!(fullscreen, None);
        assert_eq!(window_revision, 0);
        assert_eq!(fullscreen_revision, 10);
    }

    #[test]
    fn worker_retirement_clears_fullscreen_once_and_keeps_revisions_stable() {
        let mut windows = Arc::from([]);
        let mut fullscreen = Some(WindowId::new(42));
        let mut window_revision = 7;
        let mut fullscreen_revision = 9;
        let snapshot =
            retired_snapshot(&windows, fullscreen, window_revision, fullscreen_revision);
        assert_eq!(
            observe_published_snapshot(
                &mut windows,
                &mut fullscreen,
                &mut window_revision,
                &mut fullscreen_revision,
                snapshot,
            ),
            Some(WindowTrackerEvent::FullscreenRefreshed),
        );
        assert_eq!(fullscreen, None);
        assert_eq!(window_revision, 7);
        assert_eq!(fullscreen_revision, 10);
        let snapshot =
            retired_snapshot(&windows, fullscreen, window_revision, fullscreen_revision);
        assert_eq!(
            observe_published_snapshot(
                &mut windows,
                &mut fullscreen,
                &mut window_revision,
                &mut fullscreen_revision,
                snapshot,
            ),
            None,
        );
    }
}
