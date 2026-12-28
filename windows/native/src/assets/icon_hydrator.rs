mod file_cache;

use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, mpsc};
use std::thread;
use std::time::Duration;

use lotus_core::application::{
    ApplicationKey, ApplicationPresentationIcon, is_shared_host_executable,
};
use lotus_core::window::TrackedWindowKey;
use lotus_ui::icon::RasterIcon;
use thiserror::Error;

use self::file_cache::FileCache;
use crate::assets::custom_image::CustomImageCache;
use crate::assets::native_icon::NativeIconCache;
use crate::assets::thumbnail;
use crate::com::ComApartment;
use crate::diagnostics::responsiveness::METRICS;
use crate::system::background_worker::BackgroundWorker;
use crate::window::interaction::{WorkerSignal, WorkerWake};

const START_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PENDING_RESULTS: usize = 128;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LauncherIconRequest {
    pub generation: u64,
    pub identity: String,
    pub icon_source: PathBuf,
    pub custom_image_path: Option<PathBuf>,
    pub pixel_size: u32,
    pub settings_revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SwitcherIconRequest {
    pub generation: u64,
    pub window: TrackedWindowKey,
    pub executable_path: PathBuf,
    pub presentation_icon: Option<ApplicationPresentationIcon>,
    pub custom_image_path: Option<PathBuf>,
    pub pixel_size: u32,
    pub settings_revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DockIconRequest {
    pub application_key: ApplicationKey,
    pub identity: String,
    pub window: Option<TrackedWindowKey>,
    pub executable_path: PathBuf,
    pub presentation_icon: ApplicationPresentationIcon,
    pub custom_image_path: Option<PathBuf>,
    pub pixel_size: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsIconRequest {
    pub target: SettingsIconTarget,
    pub identity: String,
    pub icon_source: PathBuf,
    pub custom_image_path: Option<PathBuf>,
    pub pixel_size: u32,
    pub settings_revision: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingsIconTarget {
    pub session: u64,
    pub row: u64,
}

#[derive(Clone, Debug)]
pub struct HydratedLauncherIcon {
    pub generation: u64,
    pub identity: String,
    pub pixel_size: u32,
    pub settings_revision: u64,
    pub icon: Option<RasterIcon>,
}

#[derive(Clone, Debug)]
pub struct HydratedSwitcherIcon {
    pub generation: u64,
    pub window: TrackedWindowKey,
    pub pixel_size: u32,
    pub settings_revision: u64,
    pub presentation_icon: Option<ApplicationPresentationIcon>,
    pub custom_image_path: Option<PathBuf>,
    pub icon: Option<RasterIcon>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HydratedDockIcon {
    pub request: DockIconRequest,
    pub icon: Option<RasterIcon>,
}

#[derive(Clone, Debug)]
pub struct HydratedSettingsIcon {
    pub target: SettingsIconTarget,
    pub identity: String,
    pub icon_source: PathBuf,
    pub custom_image_path: Option<PathBuf>,
    pub pixel_size: u32,
    pub settings_revision: u64,
    pub icon: Option<RasterIcon>,
}

#[derive(Debug)]
pub enum IconHydrationResult {
    Launcher(HydratedLauncherIcon),
    Switcher(HydratedSwitcherIcon),
    Dock(HydratedDockIcon),
    Settings(HydratedSettingsIcon),
}

#[derive(Debug, Error)]
pub enum IconHydratorError {
    #[error("Lotus could not create its icon worker: {0}")]
    Thread(#[from] std::io::Error),
    #[error("Lotus could not initialize COM for its icon worker")]
    ComUnavailable,
    #[error("the icon worker stopped before it became ready")]
    WorkerExitedBeforeReady,
    #[error("the icon worker did not become ready within two seconds")]
    StartTimeout,
}

#[derive(Clone)]
pub struct LauncherIconClient {
    shared: Arc<SharedState>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Consumer {
    Launcher,
    Switcher,
    Dock,
    Settings,
}

#[derive(Clone)]
pub struct SwitcherIconClient {
    shared: Arc<SharedState>,
}

#[derive(Clone)]
pub struct DockIconClient {
    shared: Arc<SharedState>,
}

#[derive(Clone)]
pub struct SettingsIconClient {
    shared: Arc<SharedState>,
}

pub struct IconHydrator {
    shared: Arc<SharedState>,
    worker: BackgroundWorker,
}

struct SharedState {
    state: Mutex<State>,
    wake: Condvar,
    signal: WorkerSignal,
    stopping: AtomicBool,
}

#[derive(Default)]
struct State {
    pending: [VecDeque<Request>; 4],
    next: usize,
    active: Option<Request>,
    results: Vec<(Request, Option<RasterIcon>)>,
}

#[derive(Clone, Eq, PartialEq)]
enum Request {
    Launcher(LauncherIconRequest),
    Switcher(SwitcherIconRequest),
    Dock(DockIconRequest),
    Settings(SettingsIconRequest),
}

// Index by destination. Equality still checks every input, including source and revision.
impl Hash for Request {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Launcher(r) => r.identity.hash(state),
            Self::Switcher(r) => r.window.hash(state),
            Self::Dock(r) => r.identity.hash(state),
            Self::Settings(r) => (r.target.session, r.target.row).hash(state),
        }
    }
}

impl Request {
    const fn consumer(&self) -> Consumer {
        match self {
            Self::Launcher(_) => Consumer::Launcher,
            Self::Switcher(_) => Consumer::Switcher,
            Self::Dock(_) => Consumer::Dock,
            Self::Settings(_) => Consumer::Settings,
        }
    }

    fn finish(self, icon: Option<RasterIcon>) -> IconHydrationResult {
        match self {
            Self::Launcher(r) => IconHydrationResult::Launcher(HydratedLauncherIcon {
                generation: r.generation,
                identity: r.identity,
                pixel_size: r.pixel_size,
                settings_revision: r.settings_revision,
                icon,
            }),
            Self::Switcher(r) => IconHydrationResult::Switcher(HydratedSwitcherIcon {
                generation: r.generation,
                window: r.window,
                pixel_size: r.pixel_size,
                settings_revision: r.settings_revision,
                presentation_icon: r.presentation_icon,
                custom_image_path: r.custom_image_path,
                icon,
            }),
            Self::Dock(request) => {
                IconHydrationResult::Dock(HydratedDockIcon { request, icon })
            }
            Self::Settings(r) => IconHydrationResult::Settings(HydratedSettingsIcon {
                target: r.target,
                identity: r.identity,
                icon_source: r.icon_source,
                custom_image_path: r.custom_image_path,
                pixel_size: r.pixel_size,
                settings_revision: r.settings_revision,
                icon,
            }),
        }
    }
}

enum WorkerStartupError {
    ComUnavailable,
}

impl IconHydrator {
    pub fn start() -> Result<Self, IconHydratorError> {
        let shared = Arc::new(SharedState {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            signal: WorkerSignal::new(WorkerWake::Icons),
            stopping: AtomicBool::new(false),
        });
        let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("lotus-icon-hydrator".to_owned())
            .spawn(move || hydrate_icons(&worker_shared, &ready_sender))?;
        let stop_shared = Arc::clone(&shared);
        let mut worker = BackgroundWorker::new(worker, move || {
            stop_icon_hydrator(&stop_shared);
        });

        match ready_receiver.recv_timeout(START_TIMEOUT) {
            Ok(Ok(())) => Ok(Self { shared, worker }),
            Ok(Err(WorkerStartupError::ComUnavailable)) => {
                worker.shutdown();
                Err(IconHydratorError::ComUnavailable)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                worker.shutdown();
                Err(IconHydratorError::WorkerExitedBeforeReady)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                drop(ready_receiver);
                worker.shutdown();
                Err(IconHydratorError::StartTimeout)
            }
        }
    }

    pub fn launcher_client(&self) -> LauncherIconClient {
        LauncherIconClient {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn switcher_client(&self) -> SwitcherIconClient {
        SwitcherIconClient {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn dock_client(&self) -> DockIconClient {
        DockIconClient {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn settings_client(&self) -> SettingsIconClient {
        SettingsIconClient {
            shared: Arc::clone(&self.shared),
        }
    }

    pub fn drain(&self) -> Vec<IconHydrationResult> {
        let results = std::mem::take(&mut lock(&self.shared.state).results);
        if results.len() == MAX_PENDING_RESULTS {
            self.shared.wake.notify_one();
        }
        results
            .into_iter()
            .map(|(request, icon)| request.finish(icon))
            .collect()
    }
}

impl Drop for IconHydrator {
    fn drop(&mut self) {
        self.worker.shutdown();
    }
}

fn stop_icon_hydrator(shared: &SharedState) {
    {
        let _state = lock(&shared.state);
        shared.stopping.store(true, Ordering::Release);
    }
    shared.wake.notify_all();
}

impl LauncherIconClient {
    pub fn request_launcher(&self, requests: Vec<LauncherIconRequest>) {
        request(
            &self.shared,
            Consumer::Launcher,
            requests.into_iter().map(Request::Launcher).collect(),
        );
    }
}

impl SwitcherIconClient {
    pub fn request_switcher(&self, requests: Vec<SwitcherIconRequest>) {
        if !requests.is_empty() {
            METRICS.record_switcher_requests(requests.len());
        }
        request(
            &self.shared,
            Consumer::Switcher,
            requests.into_iter().map(Request::Switcher).collect(),
        );
    }
}

impl DockIconClient {
    pub fn request_dock(&self, requests: Vec<DockIconRequest>) {
        request(
            &self.shared,
            Consumer::Dock,
            requests.into_iter().map(Request::Dock).collect(),
        );
    }
}

impl SettingsIconClient {
    pub fn request_settings(&self, requests: Vec<SettingsIconRequest>) {
        request(
            &self.shared,
            Consumer::Settings,
            requests.into_iter().map(Request::Settings).collect(),
        );
    }
}

fn request(shared: &SharedState, consumer: Consumer, requests: Vec<Request>) {
    // Each submission replaces one consumer's full list of missing icons.
    let mut wanted = HashMap::with_capacity(requests.len());
    for (index, request) in requests.iter().enumerate() {
        wanted.entry(request).or_insert(index);
    }
    let mut state = lock(&shared.state);
    if shared.stopping.load(Ordering::Acquire) {
        return;
    }
    let mut keep = |request: &Request| {
        request.consumer() != consumer || wanted.remove(request).is_some()
    };
    if let Some(active) = &state.active
        && !keep(active)
    {
        state.active = None;
    }
    state.results.retain(|(request, _)| keep(request));
    let mut needed = vec![false; requests.len()];
    for index in wanted.into_values() {
        needed[index] = true;
    }
    state.pending[consumer as usize] = requests
        .into_iter()
        .zip(needed)
        .filter_map(|(request, needed)| needed.then_some(request))
        .collect();
    drop(state);
    shared.wake.notify_one();
}

fn hydrate_icons(
    shared: &SharedState,
    ready: &mpsc::SyncSender<Result<(), WorkerStartupError>>,
) {
    let Some(_apartment) = ComApartment::enter() else {
        let _ = ready.send(Err(WorkerStartupError::ComUnavailable));
        return;
    };
    if ready.send(Ok(())).is_err() {
        return;
    }

    let mut native_icons = FileCache::default();
    let mut custom_images = FileCache::default();

    while let Some(work) = next_work(shared) {
        let icon = work.raster(&mut native_icons, &mut custom_images);
        publish(shared, icon);
    }
}

fn next_work(shared: &SharedState) -> Option<Request> {
    let mut state = lock(&shared.state);
    loop {
        if shared.stopping.load(Ordering::Acquire) {
            return None;
        }
        // The sole producer waits for space instead of evicting a visible icon.
        if state.results.len() < MAX_PENDING_RESULTS {
            for _ in 0..state.pending.len() {
                let index = state.next;
                state.next = (index + 1) % state.pending.len();
                if let Some(request) = state.pending[index].pop_front() {
                    state.active = Some(request.clone());
                    return Some(request);
                }
            }
        }
        state = shared
            .wake
            .wait(state)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
}

impl Request {
    fn raster(
        &self,
        native_icons: &mut FileCache<NativeIconCache>,
        custom_images: &mut FileCache<CustomImageCache>,
    ) -> Option<RasterIcon> {
        let custom = match self {
            Self::Launcher(r) => &r.custom_image_path,
            Self::Switcher(r) => &r.custom_image_path,
            Self::Dock(r) => &r.custom_image_path,
            Self::Settings(r) => &r.custom_image_path,
        };
        let icon = custom
            .as_deref()
            .and_then(|path| custom_images.image(path))
            .or_else(|| match self {
                Self::Launcher(r) => native_icons.icon(&r.icon_source, r.pixel_size),
                Self::Settings(r) => native_icons.icon(&r.icon_source, r.pixel_size),
                Self::Switcher(r) => hydrate_presentation_icon(
                    r.window,
                    &r.executable_path,
                    r.presentation_icon.as_ref(),
                    r.pixel_size,
                    native_icons,
                ),
                Self::Dock(r) => match r.window {
                    Some(window) => hydrate_presentation_icon(
                        window,
                        &r.executable_path,
                        Some(&r.presentation_icon),
                        r.pixel_size,
                        native_icons,
                    ),
                    None => native_icons
                        .icon(r.presentation_icon.fallback_path().as_ref(), r.pixel_size),
                },
            })?;
        if let Self::Settings(r) = self {
            thumbnail::fit(icon, r.pixel_size, &r.identity)
        } else {
            Some(icon)
        }
    }
}

fn hydrate_presentation_icon(
    window: TrackedWindowKey,
    executable_path: &std::path::Path,
    presentation_icon: Option<&ApplicationPresentationIcon>,
    pixel_size: u32,
    native_icons: &mut FileCache<NativeIconCache>,
) -> Option<RasterIcon> {
    let presentation_icon = presentation_icon?;
    match presentation_icon {
        ApplicationPresentationIcon::NativeWindow { fallback_path, .. } => {
            if is_shared_host_executable(&executable_path.to_string_lossy()) {
                window_icon(window, pixel_size)
                    .or_else(|| native_icons.icon(fallback_path.as_ref(), pixel_size))
            } else {
                native_icons
                    .icon(fallback_path.as_ref(), pixel_size)
                    .or_else(|| window_icon(window, pixel_size))
            }
        }
        ApplicationPresentationIcon::Source(source)
            if crate::assets::native_icon::is_shell_namespace_path(source.as_ref()) =>
        {
            if is_shared_host_executable(&executable_path.to_string_lossy()) {
                window_icon(window, pixel_size)
                    .or_else(|| native_icons.icon(source.as_ref(), pixel_size))
                    .or_else(|| native_icons.icon(executable_path, pixel_size))
            } else {
                native_icons
                    .icon(executable_path, pixel_size)
                    .or_else(|| window_icon(window, pixel_size))
                    .or_else(|| native_icons.icon(source.as_ref(), pixel_size))
            }
        }
        ApplicationPresentationIcon::Source(source) => native_icons
            .icon(source.as_ref(), pixel_size)
            .or_else(|| window_icon(window, pixel_size))
            .or_else(|| native_icons.icon(executable_path, pixel_size)),
    }
}

fn window_icon(window: TrackedWindowKey, pixel_size: u32) -> Option<RasterIcon> {
    crate::assets::native_icon::window_icon(window, pixel_size)
        .ok()
        .flatten()
}

fn publish(shared: &SharedState, icon: Option<RasterIcon>) {
    let mut state = lock(&shared.state);
    // Only the worker installs an active request. Once cancelled, even a later
    // identical submission cannot revalidate an obsolete completion.
    let Some(request) = state.active.take() else {
        return;
    };
    if shared.stopping.load(Ordering::Acquire) {
        return;
    }
    if matches!(request, Request::Switcher(_)) {
        METRICS.record_switcher_results(1);
    }
    state.results.push((request, icon));
    drop(state);
    shared.signal.notify();
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
