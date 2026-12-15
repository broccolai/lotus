use std::fs;
use std::path::PathBuf;

use lotus_core::settings::{
    CURRENT_ONBOARDING_VERSION, DockSettings, SettingsLoadSource, SettingsStore,
    SettingsStoreError, decode_settings,
};
use lotus_windows::single_instance::SingleInstance;
use lotus_windows::startup::{
    self as startup_registration, StartupMode, parse_startup_args, wait_for_restart_source,
};

use super::{AppError, Session};

pub(super) struct Launch {
    pub(super) instance: SingleInstance,
    pub(super) mode: StartupMode,
    pub(super) session: Session,
    pub(super) open_settings: bool,
    pub(super) startup_registration_allowed: bool,
    pub(super) settings: DockSettings,
    pub(super) store: SettingsStore,
    pub(super) post_install_health: Option<lotus_windows::update::PostInstallHealthCheck>,
}

#[derive(Clone, Copy)]
struct StartupEnvironment {
    mode: StartupMode,
    manages_installed_update_state: bool,
    cleans_requested_staging: bool,
    syncs_startup_registration: bool,
}

impl StartupEnvironment {
    fn detect(mode: StartupMode) -> Self {
        let installer_managed = if mode.allows_update_operations() {
            match lotus_windows::update::is_installer_managed_executable() {
                Ok(installed) => installed,
                Err(error) => {
                    lotus_windows::diagnostics::record_error(
                        "update.installer_managed_detection",
                        &error,
                    );
                    false
                }
            }
        } else {
            false
        };
        Self {
            mode,
            manages_installed_update_state: mode.allows_update_operations()
                && installer_managed,
            cleans_requested_staging: mode.allows_update_operations(),
            syncs_startup_registration: mode.allows_startup_registration()
                && installer_managed,
        }
    }
}

pub(super) fn prepare() -> Result<Option<Launch>, AppError> {
    let startup = parse_startup_args(std::env::args_os().skip(1))?;
    let _restart_wait = wait_for_restart_source(startup.restart_after)?;
    if startup.mode == StartupMode::StandaloneShell
        && lotus_windows::desktop::shell_present()
    {
        return Err(AppError::DesktopAlreadyRunning);
    }
    let environment = StartupEnvironment::detect(startup.mode);
    record_launch_context(environment);

    let post_install_health = if environment.manages_installed_update_state {
        startup.post_install_health
            || lotus_windows::update::post_install_health_pending().unwrap_or(true)
            || lotus_windows::update::interrupted_install_health_pending().unwrap_or(true)
    } else {
        false
    };
    if environment.cleans_requested_staging
        && let Some(directory) = startup.cleanup_update.as_deref()
        && let Err(error) =
            lotus_windows::update::cleanup_requested_staging_directory(directory)
    {
        lotus_windows::diagnostics::record_error("update.cleanup_requested", &error);
    }

    let Some(instance) = SingleInstance::acquire(startup.mode)? else {
        return Ok(None);
    };
    let Some(PreparedSettings {
        settings,
        store,
        post_install_health,
    }) = prepare_settings(environment, post_install_health)?
    else {
        return Ok(None);
    };
    let session = Session::new(
        environment.mode,
        settings.onboarding_version < CURRENT_ONBOARDING_VERSION,
    );
    lotus_windows::diagnostics::record_diagnostic(
        "startup.session",
        &format!(
            "session={session:?} shell_effects_allowed={}",
            session.integrates_shell()
        ),
    );
    if environment.syncs_startup_registration && session != Session::Setup {
        let _ = sync_startup_preference(settings.start_with_windows);
    }
    Ok(Some(Launch {
        instance,
        mode: environment.mode,
        session,
        open_settings: startup.open_settings,
        startup_registration_allowed: environment.syncs_startup_registration,
        settings,
        store,
        post_install_health,
    }))
}

fn record_launch_context(environment: StartupEnvironment) {
    lotus_windows::diagnostics::record_diagnostic(
        "startup.launch_context",
        &format!(
            "mode={:?} mode_allows_shell={} startup_registration_allowed={} installer_managed={}",
            environment.mode,
            environment.mode.allows_shell_integration(),
            environment.syncs_startup_registration,
            environment.manages_installed_update_state,
        ),
    );
    lotus_windows::diagnostics::record_state(
        "startup.launch_state",
        &[
            ("development", u64::from(environment.mode.is_development())),
            (
                "preview",
                u64::from(environment.mode == StartupMode::Preview),
            ),
            ("debug_build", u64::from(cfg!(debug_assertions))),
            (
                "installer_managed",
                u64::from(environment.manages_installed_update_state),
            ),
            (
                "registration_allowed",
                u64::from(environment.syncs_startup_registration),
            ),
            (
                "updates_allowed",
                u64::from(environment.mode.allows_update_operations()),
            ),
        ],
    );
}

struct PreparedSettings {
    settings: DockSettings,
    store: SettingsStore,
    post_install_health: Option<lotus_windows::update::PostInstallHealthCheck>,
}

fn prepare_settings(
    environment: StartupEnvironment,
    post_install_health: bool,
) -> Result<Option<PreparedSettings>, AppError> {
    let (settings, store) = load_settings(environment.mode)?;
    let recovery_notice = if environment.mode.allows_update_operations() {
        match lotus_windows::update::recover_failed_update_notice(environment.mode) {
            Ok(Some(notice)) => Some(notice),
            Ok(None) if environment.manages_installed_update_state => {
                match lotus_windows::update::recover_startup(post_install_health) {
                    Ok(notice) => notice,
                    Err(error) => {
                        lotus_windows::diagnostics::record_error("update.recovery", &error);
                        Some(format!(
                            "Lotus found an incomplete update, but could not clean it safely. Please re-run the Lotus installer to repair the installation.\n\n{error}"
                        ))
                    }
                }
            }
            Ok(None) => None,
            Err(error) => {
                lotus_windows::diagnostics::record_error("update.recovery", &error);
                Some(format!(
                    "Lotus found an incomplete update, but could not clean it safely. Please re-run the Lotus installer to repair the installation.\n\n{error}"
                ))
            }
        }
    } else {
        None
    };
    let mut pending_post_install_health = None;
    if environment.manages_installed_update_state {
        if !post_install_health {
            std::thread::spawn(|| {
                for error in lotus_windows::update::cleanup_stale_staging() {
                    lotus_windows::diagnostics::record_error(
                        "update.cleanup_stale",
                        &error,
                    );
                }
            });
        }
        if post_install_health {
            pending_post_install_health = Some(
                match validate_post_install_health(&store, settings.start_with_windows) {
                    Ok(health) => health,
                    Err(error) => {
                        lotus_windows::diagnostics::record_message(
                            "update.post_install_health",
                            &error,
                        );
                        let message = format!(
                            "Lotus could not complete its post-install health check. Native shell integration was not started.\n\n{error}\n\nPlease re-run the Lotus installer and choose Repair."
                        );
                        if let Err(journal_error) =
                            lotus_windows::update::fail_post_install_health(&message)
                        {
                            lotus_windows::diagnostics::record_error(
                                "update.post_install_health_journal",
                                &journal_error,
                            );
                        }
                        lotus_windows::dialog::show_unowned_error(
                            "Lotus repair required",
                            &message,
                        );
                        return Ok(None);
                    }
                },
            );
            lotus_windows::diagnostics::record_message(
                "update.post_install_preflight",
                "installed executables, bridge DLLs, settings, and startup registration passed preflight",
            );
        }
    }
    if let Some(notice) = recovery_notice {
        lotus_windows::diagnostics::record_message("update.recovered", &notice);
        lotus_windows::dialog::show_unowned_error("Lotus Update", &notice);
    }

    Ok(Some(PreparedSettings {
        settings,
        store,
        post_install_health: pending_post_install_health,
    }))
}

fn sync_startup_preference(
    enabled: bool,
) -> Result<(), startup_registration::StartupRegistrationError> {
    if let Err(error) = startup_registration::sync(enabled) {
        lotus_windows::diagnostics::record_error("startup.registration", &error);
        return Err(error);
    }
    Ok(())
}

fn validate_post_install_health(
    settings_store: &SettingsStore,
    start_with_windows: bool,
) -> Result<lotus_windows::update::PostInstallHealthCheck, String> {
    let health = lotus_windows::update::prepare_post_install_health()
        .map_err(|error| error.to_string())?;
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    if !executable.is_file() {
        return Err("the installed lotus.exe is missing".to_owned());
    }
    let directory = executable
        .parent()
        .ok_or("the installed Lotus directory is invalid")?;
    if !directory.join("unins000.exe").is_file() {
        return Err("the Lotus uninstaller is missing".to_owned());
    }
    for component in [
        lotus_settings_protocol::EXECUTABLE,
        "lotus_shell_bridge.dll",
        "lotus_explorer_bridge.dll",
    ] {
        if !directory.join(component).is_file() {
            return Err(format!("the installed {component} is missing"));
        }
    }
    fs::File::open(settings_store.settings_path())
        .map_err(|error| format!("Lotus settings could not be read: {error}"))?;
    sync_startup_preference(start_with_windows).map_err(|error| error.to_string())?;
    Ok(health)
}

fn load_settings(mode: StartupMode) -> Result<(DockSettings, SettingsStore), AppError> {
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or(AppError::MissingLocalAppData)?;
    let live_settings_directory = local_app_data.join("Lotus");
    let settings_directory = if mode == StartupMode::StandaloneShell {
        live_settings_directory.join("standalone-lab")
    } else if mode.uses_isolated_settings() {
        let preview_directory = live_settings_directory.join("preview");
        seed_preview_settings(&live_settings_directory, &preview_directory)?;
        preview_directory
    } else {
        let _ = fs::remove_file(live_settings_directory.join("lotus.log"));
        live_settings_directory
    };
    let store = SettingsStore::new(settings_directory);

    let settings_existed = store.settings_path().exists();

    if !settings_existed {
        let mut shipped_defaults = decode_settings(include_str!(
            "../../../lotus-core/assets/settings.default.json"
        ))?;
        if mode == StartupMode::StandaloneShell {
            // No Explorer AppBar to reserve space against a maximized app.
            shipped_defaults.auto_hide_dock = true;
            standalone_settings(&mut shipped_defaults);
        }
        store.save(&shipped_defaults)?;
    }

    let load = store.load()?;
    match &load.source {
        SettingsLoadSource::Migrated {
            backup_path,
            from_version,
            to_version,
        } => lotus_windows::diagnostics::record_message(
            "settings.migrated",
            &format!(
                "Lotus migrated settings schema {from_version} to {to_version}. The original file is at `{}`.",
                backup_path.display()
            ),
        ),
        SettingsLoadSource::RecoveredInvalid { backup_path, error } => {
            lotus_windows::diagnostics::record_message(
                "settings.recovered_invalid",
                &format!(
                    "Lotus restored default settings after `{error}`. The original file is at `{}`.",
                    backup_path.display()
                ),
            );
        }
        SettingsLoadSource::CreatedDefaults | SettingsLoadSource::Existing => {}
    }

    let mut settings = load.settings;
    if mode == StartupMode::StandaloneShell {
        standalone_settings(&mut settings);
    }
    Ok((settings, store))
}

/// The lab relies on Search as its way into Windows and has no Explorer tray.
/// Use the same restrictions at load and Apply, including after a draft edit.
pub(super) fn standalone_settings(settings: &mut DockSettings) {
    settings.onboarding_version = CURRENT_ONBOARDING_VERSION;
    settings.start_with_windows = false;
    settings.replace_windows_taskbar = false;
    settings.exclusive_taskbar_replacement = false;
    settings.show_background_apps_status = false;
    settings.show_desktop_button = false;
    settings.search_enabled = true;
    settings.search_open_with_windows_key = true;
}

fn seed_preview_settings(
    live: &std::path::Path,
    preview: &std::path::Path,
) -> Result<(), AppError> {
    let preview_settings = preview.join("settings.json");
    if preview_settings.exists() {
        return Ok(());
    }

    fs::create_dir_all(preview).map_err(|source| SettingsStoreError::Io {
        operation: "create preview settings directory at",
        path: preview.to_owned(),
        source,
    })?;
    let live_settings = live.join("settings.json");
    if live_settings.is_file() {
        fs::copy(&live_settings, &preview_settings).map_err(|source| {
            SettingsStoreError::Io {
                operation: "copy live settings to preview at",
                path: preview_settings,
                source,
            }
        })?;
    }
    Ok(())
}
