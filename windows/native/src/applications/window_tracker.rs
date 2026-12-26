mod diagnostics;
mod enumeration;
mod events;
pub(crate) use events::request_refresh;
mod foreground;
mod lifecycle;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use lotus_core::application::{WindowApplicationFacts, is_reliable_registered_id};
use lotus_core::window::{TrackedWindowKey, WindowId, WindowInfo};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, GetWindowThreadProcessId, KillTimer, MSG, PM_NOREMOVE,
    PeekMessageW, PostThreadMessageW, SetTimer, TranslateMessage, WM_QUIT, WM_TIMER,
};
use windows::core::Error;

pub(crate) use self::enumeration::{process_image_path, taskbar_suppressed};
pub(super) use self::foreground::content_bounds;
pub use self::foreground::{FullscreenDisplay, MaximizedDisplays};
use crate::NativeError;
use crate::applications::identity::window_application_identity_in_apartment;
use crate::com::ComApartment;
use crate::diagnostics::responsiveness::METRICS;
use crate::system::background_worker::BackgroundWorker;

const MAX_RECONCILE_INTERVAL_MS: u32 = 30_000;
const UI_WAKE_RETRY_INTERVAL: Duration = Duration::from_secs(1);
const STALE_TARGET_TOMBSTONE_LIFETIME: Duration = Duration::from_secs(2);
const APPLICATION_FACTS_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const IDENTITY_RETRY_DELAYS: [Duration; 3] = [
    Duration::from_millis(50),
    Duration::from_millis(250),
    Duration::from_secs(1),
];

static STALE_TARGETS: std::sync::LazyLock<Mutex<HashMap<TrackedWindowKey, Instant>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static TRACKED_WINDOWS: std::sync::LazyLock<Mutex<TrackedWindowRegistry>> =
    std::sync::LazyLock::new(|| Mutex::new(TrackedWindowRegistry::default()));

#[derive(Default)]
struct TrackedWindowRegistry {
    next_incarnation: u64,
    windows: HashMap<WindowId, TrackedWindowLifetime>,
}

#[derive(Clone, Copy)]
struct TrackedWindowLifetime {
    key: TrackedWindowKey,
    origin: enumeration::WindowOrigin,
    observed_at: u64,
    moved: bool,
    seen: bool,
}

impl TrackedWindowLifetime {
    fn matches(&self, window: &enumeration::ObservedWindow) -> bool {
        self.key.id == window.info.id
            && self.key.process_id == window.info.process_id
            && self.origin.process_creation_time == window.origin.process_creation_time
            && self.origin.thread_id == window.origin.thread_id
            // A missing child alone is not evidence of a replacement. Retain
            // the last known host binding through minimize and reparenting.
            && (window.origin.hosted_content.is_none()
                || self.origin.hosted_content == window.origin.hosted_content)
    }
}

pub(crate) fn is_current_tracked_window(key: TrackedWindowKey) -> bool {
    tracked_window_thread(key).is_some()
}

pub(crate) fn tracked_window_thread(key: TrackedWindowKey) -> Option<u32> {
    let started = Instant::now();
    let Ok(registry) = TRACKED_WINDOWS.lock() else {
        METRICS.record_tracked_window_registry_lock(started.elapsed());
        return None;
    };
    METRICS.record_tracked_window_registry_lock(started.elapsed());
    registry.lookup(key).map(|entry| entry.origin.thread_id)
}

impl TrackedWindowRegistry {
    fn assign(&mut self, windows: &mut [enumeration::ObservedWindow]) {
        for window in windows {
            let id = window.info.id;
            if let Some(lifetime) = self
                .windows
                .get_mut(&id)
                .filter(|lifetime| lifetime.matches(window))
            {
                lifetime.seen = true;
                window.info.incarnation = lifetime.key.incarnation;
                continue;
            }

            self.next_incarnation = self.next_incarnation.wrapping_add(1).max(1);
            window.info.incarnation = self.next_incarnation;
            self.windows.insert(
                id,
                TrackedWindowLifetime {
                    key: window.info.key(),
                    origin: window.origin,
                    observed_at: window.observed_at,
                    moved: false,
                    seen: true,
                },
            );
        }
        // Only a complete enumeration can sweep missing lifetimes. Keep the
        // original observation tick for delayed destroy events.
        self.windows
            .retain(|_, lifetime| std::mem::take(&mut lifetime.seen));
    }

    fn lookup(&self, key: TrackedWindowKey) -> Option<&TrackedWindowLifetime> {
        self.windows.get(&key.id).filter(|entry| entry.key == key)
    }

    fn retire(&mut self, key: TrackedWindowKey) {
        if self.lookup(key).is_some() {
            self.windows.remove(&key.id);
        }
    }

    fn retire_destroyed(&mut self, id: WindowId, event_time: u64) {
        if self
            .windows
            .get(&id)
            .is_some_and(|entry| event_time >= entry.observed_at)
        {
            self.windows.remove(&id);
        }
    }

    fn invalidate_all(&mut self) {
        self.windows.clear();
    }
}

// A delete/add pair can leave the next snapshot unchanged. Request a presentation
// pass after reconciliation without inventing a window or foreground event.
static BUTTON_SYNC_PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn request_button_sync() {
    BUTTON_SYNC_PENDING.store(true, AtomicOrdering::Release);
    request_refresh();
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
    let thread = tracked_window_thread(key)?;
    let hwnd = HWND(std::ptr::with_exposed_provenance_mut::<c_void>(address));
    let matches_owner = || {
        let mut process_id = 0;
        let owner = unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut process_id)) };
        owner != 0 && owner == thread && process_id == key.process_id
    };
    if !matches_owner() {
        return None;
    }

    let result = operation(hwnd);
    (matches_owner() && is_current_tracked_window(key)).then_some(result)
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
    stale: &mut HashMap<TrackedWindowKey, Instant>,
    key: TrackedWindowKey,
    now: Instant,
) {
    stale.retain(|_, expires| *expires > now);
    stale
        .entry(key)
        .or_insert(now + STALE_TARGET_TOMBSTONE_LIFETIME);
}

pub struct WindowTracker {
    shared: Arc<SharedState>,
    worker: BackgroundWorker,
    startup: Option<lifecycle::WorkerStartup>,
    next_worker_start: Instant,
    mode: crate::system::startup::StartupMode,
    windows: Arc<[WindowInfo]>,
    own_process_id: u32,
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    foreground_revision: u64,
    presentation_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowTrackerEvent {
    SnapshotRefreshed,
    /// Foreground or fullscreen state changed without a window list change.
    ForegroundRefreshed,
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
    foreground_revision: u64,
}

impl Default for PublishedSnapshot {
    fn default() -> Self {
        Self {
            windows: Arc::from([]),
            fullscreen_window: None,
            window_revision: 0,
            foreground_revision: 0,
        }
    }
}

struct WorkerState {
    own_process_id: u32,
    shared: Arc<SharedState>,
    windows: Arc<[WindowInfo]>,
    foreground_window: Option<WindowId>,
    fullscreen_window: Option<WindowId>,
    fullscreen_display: Option<FullscreenDisplay>,
    window_revision: u64,
    foreground_revision: u64,
    failures: u32,
    debounce_timer: Option<usize>,
    identity_timer: Option<usize>,
    reconcile_timer: usize,
    last_ui_wake_attempt: Option<Instant>,
    process_cache: enumeration::ProcessMetadataCache,
    application_facts: HashMap<TrackedWindowKey, CachedApplicationFacts>,
}

struct CachedApplicationFacts {
    facts: WindowApplicationFacts,
    refresh_at: Instant,
    retry: Option<IdentityStabilization>,
    seen: bool,
}

impl CachedApplicationFacts {
    fn deadline(&self) -> Instant {
        self.retry
            .map_or(self.refresh_at, |retry| self.refresh_at.min(retry.retry_at))
    }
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

pub(crate) fn task_window_id(id: WindowId) -> WindowId {
    enumeration::ghost_event_target(id).map_or(id, |(_, original)| original)
}

impl WindowTracker {
    pub fn is_running(&self) -> bool {
        self.startup.is_none()
            && self.shared.running.load(AtomicOrdering::Acquire)
            && self.worker_is_running()
    }

    pub fn windows_snapshot(&self) -> Arc<[WindowInfo]> {
        Arc::clone(&self.windows)
    }

    pub const fn foreground_revision(&self) -> u64 {
        self.foreground_revision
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

    pub fn fullscreen_display(&self) -> Option<FullscreenDisplay> {
        foreground::observe_foreground_window(self.own_process_id)
            .and_then(foreground::fullscreen_display)
    }

    /// Drain completed interactive placements without forcing a dock rebuild.
    pub fn take_completed_moves(&self) -> Vec<TrackedWindowKey> {
        let Ok(mut registry) = TRACKED_WINDOWS.lock() else {
            return Vec::new();
        };
        registry
            .windows
            .values_mut()
            .filter_map(|entry| std::mem::take(&mut entry.moved).then_some(entry.key))
            .collect()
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
        let running =
            self.shared.running.load(AtomicOrdering::Acquire) && self.worker_is_running();
        let snapshot = if running {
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
                self.foreground_revision,
            )
        };
        let event = observe_published_snapshot(
            &mut self.windows,
            &mut self.fullscreen_window,
            &mut self.window_revision,
            &mut self.foreground_revision,
            snapshot,
        );
        // A pending live publication may request only taskbar synchronization.
        if running || event.is_some() {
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
    initial: PublishedSnapshot,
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
        windows: initial.windows,
        foreground_window: None,
        fullscreen_window: initial.fullscreen_window,
        fullscreen_display: None,
        window_revision: initial.window_revision,
        foreground_revision: initial.foreground_revision,
        failures: 0,
        debounce_timer: None,
        identity_timer: None,
        reconcile_timer,
        last_ui_wake_attempt: None,
        process_cache: enumeration::ProcessMetadataCache::default(),
        application_facts: HashMap::new(),
    };
    events::activate_callbacks();
    state.refresh();
    if !state.shared.running.load(AtomicOrdering::Acquire) {
        let _ = startup.send(Err(
            "Lotus window tracker was stopped during startup".to_owned()
        ));
        return;
    }
    let _ = startup.send(Ok(state.snapshot()));
    drop(startup);
    // Empty discovery must also wake the UI to acknowledge replacement readiness.
    state.publish();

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
                state.refresh_pending();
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
    fn refresh_pending(&mut self) {
        if let Some(id) = events::take_refresh_target()
            && self.failures == 0
            && self.shared.running.load(AtomicOrdering::Acquire)
            && self.refresh_single_window(id)
        {
            return;
        }
        self.refresh();
    }

    // A partial observation must never sweep the registry or postpone the
    // periodic full pass. Keep snapshot order for the shell's title projection.
    fn refresh_single_window(&mut self, id: WindowId) -> bool {
        let position = |id| self.windows.iter().position(|window| window.id == id);
        let (index, proxy) = if let Some(index) = position(id) {
            (index, None)
        } else {
            // Name and location events can refer to the visible ghost. The
            // original key still guards both sides of the observation.
            let Some((proxy, original)) = enumeration::ghost_event_target(id) else {
                return false;
            };
            let Some(index) = position(original) else {
                return false;
            };
            (index, Some(proxy))
        };
        let old = &self.windows[index];
        let key = old.key();
        let before = events::destroy_sequence();
        let Some(Some(observed)) = with_live_tracked_window(key, |hwnd| {
            enumeration::window_info(
                proxy.unwrap_or(hwnd),
                self.own_process_id,
                &mut self.process_cache,
                &mut std::collections::HashSet::new(),
            )
        }) else {
            return false;
        };
        if events::destroy_sequence() != before
            || !TRACKED_WINDOWS.lock().is_ok_and(|registry| {
                registry
                    .lookup(key)
                    .is_some_and(|entry| entry.matches(&observed))
            })
            || old.taskbar_suppressed != observed.info.taskbar_suppressed
            || old.executable_path != observed.info.executable_path
            || old.application_facts.process_app_user_model_id
                != observed.info.application_facts.process_app_user_model_id
        {
            return false;
        }

        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return false;
        }
        METRICS.record_tracker_worker_refresh_execution();
        let changed = old.title != observed.info.title
            || old.display_origin != observed.info.display_origin;
        if changed {
            let entry = &mut Arc::make_mut(&mut self.windows)[index];
            entry.title = observed.info.title;
            entry.display_origin = observed.info.display_origin;
        }
        self.finish_snapshot(changed, false);
        true
    }

    fn refresh(&mut self) {
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        METRICS.record_tracker_worker_refresh_execution();
        let before = events::destroy_sequence();
        let enumeration_started = Instant::now();
        let Ok(mut observed) =
            enumeration::enumerate_windows(self.own_process_id, &mut self.process_cache)
        else {
            METRICS.record_window_enumeration(enumeration_started.elapsed());
            self.prune_retired_windows();
            self.failures = self.failures.saturating_add(1);
            self.reschedule_reconcile();
            return;
        };
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        // Don't resurrect a destroyed HWND from a partial pass. The callback
        // already requested a fresh observation, so no failure backoff is due.
        if events::destroy_sequence() != before {
            METRICS.record_window_enumeration(enumeration_started.elapsed());
            self.prune_retired_windows();
            return;
        }
        let Ok(mut registry) = TRACKED_WINDOWS.lock() else {
            return;
        };
        registry.assign(&mut observed);
        drop(registry);
        let mut windows = observed.into_iter().map(|window| window.info).collect();
        suppress_stale_targets(&mut windows, Instant::now());
        self.hydrate_application_facts(&mut windows);
        // Property providers can pump WinEvents. Drop only the keys retired
        // during hydration, even when the HWND has already been recycled.
        if events::destroy_sequence() != before {
            let Ok(registry) = TRACKED_WINDOWS.lock() else {
                return;
            };
            windows.retain(|window| registry.lookup(window.key()).is_some());
        }
        if !self.shared.running.load(AtomicOrdering::Acquire) {
            return;
        }
        METRICS.record_window_enumeration(enumeration_started.elapsed());

        self.failures = 0;
        self.reschedule_reconcile();
        self.update_snapshot(
            windows,
            BUTTON_SYNC_PENDING.swap(false, AtomicOrdering::AcqRel),
        );
    }

    fn update_snapshot(&mut self, windows: Vec<WindowInfo>, sync_buttons: bool) {
        let windows_changed = !same_window_snapshot(&self.windows, &windows);
        if windows_changed {
            self.windows = Arc::from(windows);
        }
        self.finish_snapshot(windows_changed, sync_buttons);
    }

    fn finish_snapshot(&mut self, windows_changed: bool, sync_buttons: bool) {
        let foreground_window = foreground::observe_foreground_window(self.own_process_id);
        let fullscreen_display = foreground_window.and_then(foreground::fullscreen_display);
        let fullscreen_window = foreground_window.filter(|_| fullscreen_display.is_some());
        let foreground_changed = self.foreground_window != foreground_window
            || self.fullscreen_window != fullscreen_window
            || self.fullscreen_display != fullscreen_display;
        if !windows_changed && !foreground_changed && !sync_buttons {
            METRICS.record_window_unchanged();
            return;
        }

        if windows_changed {
            self.window_revision = self.window_revision.wrapping_add(1);
        }
        if foreground_changed {
            self.foreground_window = foreground_window;
            self.fullscreen_window = fullscreen_window;
            self.fullscreen_display = fullscreen_display;
            self.foreground_revision = self.foreground_revision.wrapping_add(1);
        }
        self.publish();
    }

    // Enumeration failure is not evidence that live windows closed, but it
    // must not keep already retired keys on screen throughout retry backoff.
    fn prune_retired_windows(&mut self) {
        let Ok(registry) = TRACKED_WINDOWS.lock() else {
            return;
        };
        let Some(first_retired) = self
            .windows
            .iter()
            .position(|window| registry.lookup(window.key()).is_none())
        else {
            return;
        };
        let survivors = self.windows[first_retired + 1..]
            .iter()
            .filter(|window| registry.lookup(window.key()).is_some())
            .collect::<Vec<_>>();
        drop(registry);
        let windows = self.windows[..first_retired]
            .iter()
            .chain(survivors)
            .cloned()
            .collect();
        self.update_snapshot(windows, false);
    }

    fn snapshot(&self) -> PublishedSnapshot {
        PublishedSnapshot {
            windows: Arc::clone(&self.windows),
            fullscreen_window: self.fullscreen_window,
            window_revision: self.window_revision,
            foreground_revision: self.foreground_revision,
        }
    }

    fn hydrate_application_facts(&mut self, windows: &mut [WindowInfo]) {
        for window in windows {
            if !self.shared.running.load(AtomicOrdering::Acquire) {
                break;
            }
            let key = window.key();
            let now = Instant::now();
            let mut cached = self.application_facts.get_mut(&key);
            if let Some(entry) = cached.as_deref_mut()
                && entry.deadline() > now
            {
                entry.seen = true;
                METRICS.record_window_identity_fact(true, Duration::ZERO);
                let process_app_user_model_id =
                    window.application_facts.process_app_user_model_id.take();
                window.application_facts.clone_from(&entry.facts);
                window.application_facts.process_app_user_model_id =
                    process_app_user_model_id;
                continue;
            }

            let refreshed = Self::refresh_application_facts(window, cached.as_deref(), now);
            self.application_facts.insert(key, refreshed);
        }

        self.application_facts
            .retain(|_, entry| std::mem::take(&mut entry.seen));
        self.reschedule_identity_timer();
    }

    fn refresh_application_facts(
        window: &mut WindowInfo,
        cached: Option<&CachedApplicationFacts>,
        now: Instant,
    ) -> CachedApplicationFacts {
        let process_app_user_model_id =
            window.application_facts.process_app_user_model_id.take();
        let started = Instant::now();
        let mut facts = cached
            .map(|cached| cached.facts.clone())
            .unwrap_or_default();
        if let Some(observation) = window_application_identity_in_apartment(window.id) {
            observation.apply_to(&mut facts);
        }
        facts.process_app_user_model_id = process_app_user_model_id;
        METRICS.record_window_identity_fact(false, started.elapsed());

        let retry = if has_strong_window_identity(&facts) {
            None
        } else if let Some(entry) = cached {
            entry.retry.and_then(|retry| retry.next(now))
        } else {
            Some(IdentityStabilization::first(now))
        };
        window.application_facts = facts;
        CachedApplicationFacts {
            facts: window.application_facts.clone(),
            // Schedule from completion: a slow provider must not create a retry spin.
            refresh_at: Instant::now() + APPLICATION_FACTS_REFRESH_INTERVAL,
            retry,
            seen: true,
        }
    }

    fn publish(&mut self) {
        METRICS.record_window_publish();
        let Ok(mut stale) = STALE_TARGETS.lock() else {
            return;
        };
        stale.retain(|_, expires| *expires > Instant::now());
        // Focus-only publications share the current window list. A target
        // may have retired while the worker was reading application facts.
        if !stale.is_empty() {
            let mut filtered = self.windows.to_vec();
            filter_stale_windows(&mut filtered, &stale);
            if filtered.len() != self.windows.len() {
                self.windows = Arc::from(filtered);
                self.window_revision = self.window_revision.wrapping_add(1);
            }
        }
        let Ok(mut latest) = self.shared.latest.lock() else {
            return;
        };
        *latest = self.snapshot();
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
                self.refresh_pending();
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
            .application_facts
            .values()
            .map(CachedApplicationFacts::deadline)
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

fn suppress_stale_targets(windows: &mut Vec<WindowInfo>, now: Instant) {
    let Ok(mut stale) = STALE_TARGETS.lock() else {
        return;
    };
    stale.retain(|_, expires| *expires > now);
    filter_stale_windows(windows, &stale);
}

fn filter_stale_windows(
    windows: &mut Vec<WindowInfo>,
    stale: &HashMap<TrackedWindowKey, Instant>,
) {
    if !stale.is_empty() {
        windows.retain(|window| !stale.contains_key(&window.key()));
    }
}

fn retired_snapshot(
    windows: &[WindowInfo],
    fullscreen_window: Option<WindowId>,
    window_revision: u64,
    foreground_revision: u64,
) -> PublishedSnapshot {
    PublishedSnapshot {
        windows: Arc::from([]),
        fullscreen_window: None,
        window_revision: window_revision.wrapping_add(u64::from(!windows.is_empty())),
        foreground_revision: foreground_revision
            .wrapping_add(u64::from(fullscreen_window.is_some())),
    }
}

fn observe_published_snapshot(
    windows: &mut Arc<[WindowInfo]>,
    fullscreen_window: &mut Option<WindowId>,
    window_revision: &mut u64,
    foreground_revision: &mut u64,
    snapshot: PublishedSnapshot,
) -> Option<WindowTrackerEvent> {
    let windows_changed = *window_revision != snapshot.window_revision;
    let foreground_changed = *foreground_revision != snapshot.foreground_revision;
    *windows = snapshot.windows;
    *fullscreen_window = snapshot.fullscreen_window;
    *window_revision = snapshot.window_revision;
    *foreground_revision = snapshot.foreground_revision;

    windows_changed
        .then_some(WindowTrackerEvent::SnapshotRefreshed)
        .or_else(|| foreground_changed.then_some(WindowTrackerEvent::ForegroundRefreshed))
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
    if previous == current {
        return true;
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
        .then_with(|| left.display_origin.cmp(&right.display_origin))
        .then_with(|| left.taskbar_suppressed.cmp(&right.taskbar_suppressed))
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
