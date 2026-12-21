use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use std::{io, thread};

use lotus_core::application::{
    ApplicationCatalogSnapshot, ApplicationEntry, ApplicationKey, InstalledCatalog,
    InstalledCatalogCandidate, LaunchSpec, RegisteredApplication,
    application_provider_keys, is_reliable_registered_id, normalized_executable_name,
    normalized_path,
};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Storage::Packaging::Appx::VerifyApplicationUserModelId;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;
use windows::core::HSTRING;

use super::shortcuts::{missing_local_file, stale_shortcut};
use super::sources::{MenuEntries, discover_start_menu_entries, program_folders};
use crate::applications::launch::{
    command_line_parameters, resolve_executable, shortcut_arguments,
};
use crate::diagnostics::responsiveness::METRICS;
use crate::window::messages::SEARCH_CATALOG_WAKE as SEARCH_CATALOG_WAKE_MESSAGE;

type Discovery = dyn Fn() -> MenuEntries + Send + Sync + 'static;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefreshStatus {
    Started,
    Fresh,
    InProgress,
}

pub struct SearchCatalogCache {
    state: Arc<Mutex<CacheState>>,
    discovery: Arc<Discovery>,
    owner_thread: u32,
}

// One-shot directory signals. Arm before discovery on the existing worker so
// changes during a scan remain visible. Never open directories on the UI thread.
#[derive(Debug)]
struct MenuWatch(usize);

impl MenuWatch {
    fn open(path: &Path) -> Option<Self> {
        use windows::Win32::Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME,
            FILE_NOTIFY_CHANGE_LAST_WRITE, FindFirstChangeNotificationW,
        };
        let path = HSTRING::from(path.as_os_str());
        // SAFETY: The path lives through the call. This object owns the notification.
        unsafe {
            FindFirstChangeNotificationW(
                &path,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
            )
        }
        .ok()
        .map(|handle| Self(handle.0.expose_provenance()))
    }

    fn handle(&self) -> windows::Win32::Foundation::HANDLE {
        windows::Win32::Foundation::HANDLE(std::ptr::with_exposed_provenance_mut(self.0))
    }

    fn changed(&self) -> bool {
        use windows::Win32::Foundation::WAIT_TIMEOUT;
        use windows::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: Borrowed handle is live. Failure also invalidates the cache.
        unsafe { WaitForSingleObject(self.handle(), 0) != WAIT_TIMEOUT }
    }
}

impl Drop for MenuWatch {
    fn drop(&mut self) {
        // SAFETY: This is the sole owner of a FindFirstChangeNotification handle.
        let _ = unsafe {
            windows::Win32::Storage::FileSystem::FindCloseChangeNotification(self.handle())
        };
    }
}

#[derive(Debug)]
struct CacheState {
    watches: Vec<MenuWatch>,
    snapshot: Arc<ApplicationCatalogSnapshot>,
    refreshed_at: Option<Instant>,
    active_refresh: Option<u64>,
    next_refresh: u64,
    next_generation: u64,
}

impl Default for CacheState {
    fn default() -> Self {
        Self {
            watches: Vec::new(),
            snapshot: Arc::new(ApplicationCatalogSnapshot::new(0, Vec::new())),
            refreshed_at: None,
            active_refresh: None,
            next_refresh: 0,
            next_generation: 0,
        }
    }
}

impl Default for SearchCatalogCache {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchCatalogCache {
    pub fn new() -> Self {
        Self::with_discovery(discover_start_menu_entries)
    }

    pub fn snapshot(&self) -> Arc<ApplicationCatalogSnapshot> {
        lock(&self.state).snapshot.clone()
    }

    pub fn refresh_if_stale(&self, maximum_age: Duration) -> io::Result<RefreshStatus> {
        let (refresh, generation) = {
            let mut state = lock(&self.state);
            if state.active_refresh.is_some() {
                return Ok(RefreshStatus::InProgress);
            }
            if state
                .refreshed_at
                .is_some_and(|updated| updated.elapsed() < maximum_age)
                && !state.watches.iter().any(MenuWatch::changed)
            {
                return Ok(RefreshStatus::Fresh);
            }
            state.next_refresh = state.next_refresh.wrapping_add(1).max(1);
            let refresh = state.next_refresh;
            state.next_generation = state.next_generation.wrapping_add(1).max(1);
            let generation = state.next_generation;
            state.active_refresh = Some(refresh);
            (refresh, generation)
        };

        let state = Arc::clone(&self.state);
        let discovery = Arc::clone(&self.discovery);
        let owner_thread = self.owner_thread;
        let spawn = thread::Builder::new()
            .name("lotus-start-menu-catalog".into())
            .spawn(move || {
                let completion = RefreshCompletion {
                    state: Arc::clone(&state),
                    owner_thread,
                    refresh,
                };
                let build_started = Instant::now();
                let watches = program_folders()
                    .filter_map(|path| MenuWatch::open(&path))
                    .collect();
                let catalog = build_registered_catalog(discovery());
                let entry_count = catalog.applications.len();
                let snapshot = Arc::new(ApplicationCatalogSnapshot::with_launchers(
                    generation,
                    catalog.applications,
                    catalog.launchers,
                ));
                let lock_wait_started = Instant::now();
                let (replaced, lock_wait, lock_hold) = {
                    let mut state = lock(&state);
                    let lock_wait = lock_wait_started.elapsed();
                    let lock_hold_started = Instant::now();
                    if state.active_refresh != Some(refresh) {
                        return;
                    }
                    state.watches = watches;
                    state.refreshed_at = Some(Instant::now());
                    let replaced = std::mem::replace(&mut state.snapshot, snapshot);
                    (replaced, lock_wait, lock_hold_started.elapsed())
                };
                drop(replaced);
                METRICS.record_application_catalog_lock(lock_wait, lock_hold);
                METRICS.record_application_catalog(
                    generation,
                    entry_count,
                    catalog.duplicate_merges,
                    catalog.ambiguous_aliases,
                    build_started.elapsed(),
                );
                drop(completion);
            });
        if let Err(error) = spawn {
            let mut state = lock(&self.state);
            if state.active_refresh == Some(refresh) {
                state.active_refresh = None;
            }
            return Err(error);
        }
        Ok(RefreshStatus::Started)
    }

    fn with_discovery(discovery: impl Fn() -> MenuEntries + Send + Sync + 'static) -> Self {
        let cache = Self {
            state: Arc::new(Mutex::new(CacheState::default())),
            discovery: Arc::new(discovery),
            owner_thread: unsafe { GetCurrentThreadId() },
        };
        let _ = cache.refresh_if_stale(Duration::ZERO);
        cache
    }
}

fn build_registered_catalog(menu: MenuEntries) -> InstalledCatalog {
    let mut candidates = menu
        .programs
        .into_iter()
        .filter_map(|program| {
            materialize_resolved(program.entry, program.resolved_target.as_deref())
        })
        .collect::<Vec<_>>();
    let links = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            (candidate.application.launch.target.to_lowercase(), index)
        })
        .collect::<HashMap<_, _>>();
    for (entry, shortcut) in menu.apps {
        let Some(shell) = materialize_registered_application(entry) else {
            continue;
        };
        if let Some(path) = shortcut.and_then(|path| path.to_str().map(str::to_lowercase))
            && let Some(&index) = links.get(&path)
            && attach_shell_alias(&mut candidates[index], &shell)
        {
            continue;
        }
        candidates.push(shell);
    }
    candidates.extend(
        menu.extra
            .into_iter()
            .filter_map(materialize_registered_application),
    );
    reconcile_self_launchers(&mut candidates);
    InstalledCatalog::new(&candidates)
}

const NATIVE_DEFAULT: u8 = 0;

// The PIDL links two representations of one launch. Invoke the original
// shortcut so Windows handles its working directory, arguments and installer.
fn attach_shell_alias(
    link: &mut InstalledCatalogCandidate,
    shell: &InstalledCatalogCandidate,
) -> bool {
    let app = &mut link.application;
    if matches!((&app.app_user_model_id, &shell.application.app_user_model_id),
        (Some(a), Some(b)) if !a.eq_ignore_ascii_case(b))
        || (shell.search_entry.arguments.is_some()
            && shell.search_entry.arguments != link.search_entry.arguments)
    {
        return false;
    }
    if app.app_user_model_id.is_none() && shell.application.app_user_model_id.is_some() {
        app.key.clone_from(&shell.application.key);
        app.id.clone_from(&shell.application.id);
        app.app_user_model_id
            .clone_from(&shell.application.app_user_model_id);
        link.search_entry
            .app_user_model_id
            .clone_from(&app.app_user_model_id);
    }
    link.preference = NATIVE_DEFAULT;
    app.launch_aliases.push(shell.application.launch.clone());
    app.launch_aliases
        .extend(LaunchSpec::new(&shell.search_entry.icon_source, None));
    app.launch_aliases.sort();
    app.launch_aliases.dedup();
    true
}

// Some installers also register a nested shortcut that asks the very same
// executable to start itself. Keep profiles and real updater commands distinct.
fn reconcile_self_launchers(candidates: &mut [InstalledCatalogCandidate]) {
    for index in 0..candidates.len() {
        let variant = &candidates[index];
        let Some(args) = &variant.effective_launch.arguments else {
            continue;
        };
        let Some(id) = &variant.application.app_user_model_id else {
            continue;
        };
        let target = &variant.effective_launch.target;
        if !is_self_launch(target, args) {
            continue;
        }
        if let Some(default) = candidates.iter().find(|other| {
            other.preference == NATIVE_DEFAULT
                && other.effective_launch.arguments.is_none()
                && other.effective_launch.target.eq_ignore_ascii_case(target)
                && other
                    .application
                    .name
                    .eq_ignore_ascii_case(&variant.application.name)
                && other
                    .application
                    .app_user_model_id
                    .as_ref()
                    .is_some_and(|other_id| other_id.eq_ignore_ascii_case(id))
        }) {
            candidates[index].effective_launch = default.effective_launch.clone();
        }
    }
}

fn is_self_launch(target: &str, arguments: &str) -> bool {
    let Some(executable) = Path::new(target).file_name().and_then(|name| name.to_str())
    else {
        return false;
    };
    let params = command_line_parameters(arguments);
    matches!(params.as_slice(), [flag, file]
        if flag.eq_ignore_ascii_case("--processStart") && executable.eq_ignore_ascii_case(file))
}

// AppsFolder discovery retains the shell path as the icon source even when
// Windows supplies a link target. Only use it for the exact enumerated ID.
fn apps_folder_preference(entry: &ApplicationEntry, unresolved: bool) -> Option<u8> {
    let id = entry.icon_source.strip_prefix(r"shell:AppsFolder\")?;
    if entry.app_user_model_id.as_deref() != Some(id) {
        return None;
    }
    if id.contains('!')
        && unsafe { VerifyApplicationUserModelId(&HSTRING::from(id)) }.is_ok()
    {
        return Some(0);
    }
    // A classic shell entry with a missing link property is a last resort.
    (unresolved && missing_local_file(Path::new(&entry.launch_target))).then_some(3)
}

fn materialize_registered_application(
    entry: ApplicationEntry,
) -> Option<InstalledCatalogCandidate> {
    let resolved_target = resolve_executable(&entry.launch_target);
    materialize_resolved(entry, resolved_target.as_deref())
}

fn materialize_resolved(
    mut entry: ApplicationEntry,
    resolved_target: Option<&Path>,
) -> Option<InstalledCatalogCandidate> {
    let path = Path::new(&entry.launch_target);
    let embedded_arguments = shortcut_arguments(path);
    // Keep the resolved executable as identity evidence. A shortcut carrying
    // its own arguments must still be invoked through the original link.
    let shell_preference = embedded_arguments
        .is_none()
        .then(|| apps_folder_preference(&entry, resolved_target.is_none()))
        .flatten();
    if shell_preference.is_some() {
        entry.launch_target.clone_from(&entry.icon_source);
    } else if resolved_target.is_none() && stale_shortcut(path) {
        return None;
    }
    let arguments = embedded_arguments
        .clone()
        .or_else(|| entry.arguments.clone());
    let preference = shell_preference
        .unwrap_or_else(|| catalog_preference(arguments.as_deref(), resolved_target));
    let invocation_arguments = embedded_arguments
        .is_none()
        .then(|| entry.invocation_arguments())
        .flatten();
    let launch = LaunchSpec::new(&entry.launch_target, invocation_arguments)?;
    let canonical_launch = resolved_target
        .and_then(|target| LaunchSpec::new(target.to_string_lossy(), arguments.as_deref()));
    let executable =
        resolved_target.and_then(|target| normalized_path(&target.to_string_lossy()));
    let mut aliases = executable
        .as_deref()
        .and_then(normalized_executable_name)
        .into_iter()
        .collect::<Vec<_>>();
    let parsed_arguments = arguments
        .as_deref()
        .map(command_line_parameters)
        .unwrap_or_default();
    let provider_keys = application_provider_keys(
        entry.app_user_model_id.as_deref(),
        executable.as_deref(),
        &parsed_arguments,
    );
    let is_host_app = provider_keys.iter().any(|key| key.starts_with("chromium:"))
        || executable
            .as_deref()
            .and_then(normalized_executable_name)
            .as_deref()
            .is_some_and(is_host_application);
    if !parsed_arguments.is_empty() {
        let mut values = parsed_arguments.iter().map(String::as_str);
        while let Some(argument) = values.next() {
            if argument.eq_ignore_ascii_case("--processStart")
                && let Some(value) = values.next().and_then(normalized_executable_name)
            {
                aliases.push(value);
            }
        }
    }
    aliases.sort();
    aliases.dedup();
    let canonical_identity = canonical_launch.as_ref().unwrap_or(&launch);
    entry.app_user_model_id = entry
        .app_user_model_id
        .as_deref()
        .map(str::trim)
        .filter(|id| is_reliable_registered_id(id))
        .map(str::to_owned);
    let (id, key) = if let Some(id) = &entry.app_user_model_id {
        (id.clone(), ApplicationKey::Registered(id.to_lowercase()))
    } else {
        let signature = canonical_identity.signature();
        (
            signature.clone(),
            ApplicationKey::LaunchSignature(signature),
        )
    };
    let effective_launch = canonical_identity.clone();
    let launch_aliases = canonical_launch
        .filter(|canonical| canonical != &launch)
        .into_iter()
        .collect();
    let application = RegisteredApplication {
        key,
        id,
        name: entry.name.clone(),
        launch,
        launch_aliases,
        icon_source: entry.icon_source.clone(),
        app_user_model_id: entry.app_user_model_id.clone(),
        canonical_executables: executable.clone().into_iter().collect(),
        executable_aliases: aliases,
        provider_keys,
        is_host_app,
    };
    let search_entry = if embedded_arguments.is_some() {
        entry.with_embedded_arguments(arguments.as_deref())
    } else {
        entry.with_arguments(arguments.as_deref())
    };
    Some(InstalledCatalogCandidate {
        application,
        search_entry,
        preference: preference + 1,
        effective_launch,
    })
}

fn is_host_application(executable: &str) -> bool {
    windows_registry::CLASSES_ROOT
        .open(format!("Applications\\{executable}"))
        .and_then(|key| key.get_value("IsHostApp"))
        .is_ok()
}

fn catalog_preference(arguments: Option<&str>, resolved_target: Option<&Path>) -> u8 {
    if arguments.is_some_and(|arguments| {
        command_line_parameters(arguments)
            .iter()
            .map(String::as_str)
            .any(|argument| argument.eq_ignore_ascii_case("--processStart"))
    }) {
        return 0;
    }
    if resolved_target
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_lowercase().starts_with("app-"))
    {
        return 2;
    }
    1
}

struct RefreshCompletion {
    state: Arc<Mutex<CacheState>>,
    owner_thread: u32,
    refresh: u64,
}

impl Drop for RefreshCompletion {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        if state.active_refresh != Some(self.refresh) {
            return;
        }
        state.active_refresh = None;
        drop(state);
        let _ = unsafe {
            PostThreadMessageW(
                self.owner_thread,
                SEARCH_CATALOG_WAKE_MESSAGE,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::MenuWatch;

    #[test]
    fn menu_changes_invalidate_a_fresh_snapshot() {
        let dir = std::env::temp_dir().join(format!("lotus-menu-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let nested = dir.join("tools");
        fs::create_dir(&nested).unwrap();
        let link = nested.join("launch.lnk");
        let watch = MenuWatch::open(&dir).unwrap();
        assert!(!watch.changed());
        fs::write(&link, []).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while !watch.changed() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        let changed = watch.changed();
        drop(watch);
        fs::remove_file(link).unwrap();
        fs::remove_dir(nested).unwrap();
        fs::remove_dir(dir).unwrap();
        assert!(changed);
    }
}
