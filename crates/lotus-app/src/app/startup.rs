use std::fs;

use lotus_core::settings::{
    DockSettings, SettingsLoadSource, SettingsStore, SettingsStoreError, decode_settings,
};
use lotus_windows::desktop::host::Supervisor;
use lotus_windows::single_instance::SingleInstance;
use lotus_windows::startup::{StartupMode, parse_startup_args, wait_for_restart_source};

use super::{AppError, Session};

pub(super) struct Launch {
    pub(super) instance: SingleInstance,
    pub(super) mode: StartupMode,
    pub(super) session: Session,
    pub(super) open_settings: bool,
    pub(super) open_onboarding: bool,
    pub(super) diagnostic_lease: Option<SingleInstance>,
    pub(super) settings: DockSettings,
    pub(super) store: SettingsStore,
    pub(super) post_install_health: Option<lotus_windows::update::PostInstallHealthCheck>,
}

pub(super) fn prepare() -> Result<Option<Launch>, AppError> {
    let startup = parse_startup_args(std::env::args_os().skip(1))?;
    if startup.post_install_health || startup.cleanup_update.is_some() {
        return Err(AppError::LegacyUpdateHandoff);
    }
    if matches!(
        startup.mode,
        StartupMode::Standard | StartupMode::Development
    ) {
        if lotus_windows::desktop::host::running() {
            return Ok(None);
        }
        return Err(AppError::SupervisorRequired);
    }

    wait_for_restart_source(startup.restart_after)?;
    let inherited = Supervisor::inherited();
    let supervisor = inherited.as_ref().filter(|host| host.is_attached());
    let session = Session::new(startup.mode);
    let Some(instance) = SingleInstance::acquire(startup.mode)? else {
        return Ok(None);
    };
    let diagnostic_lease = if session.integrates_shell() && supervisor.is_none() {
        Some(SingleInstance::acquire_shell_lease()?.ok_or(AppError::ShellMaintenance)?)
    } else {
        None
    };
    if session.integrates_shell() && lotus_windows::desktop::dock_blocked() {
        return Err(AppError::DesktopAlreadyRunning);
    }

    let live_sign_in =
        session.integrates_shell() && supervisor.is_some_and(Supervisor::active_sign_in);
    let (settings, store, open_onboarding) = load_settings(session, live_sign_in)?;
    // Setup requests the dock editor once, even for a returning preview user.
    let open_onboarding = open_onboarding || (live_sign_in && first_run_pending());
    let post_install_health = if live_sign_in {
        prepare_installed_health(&store)
    } else {
        None
    };
    lotus_windows::diagnostics::record_diagnostic(
        "startup.session",
        &format!("session={session:?} supervised={}", supervisor.is_some()),
    );
    Ok(Some(Launch {
        instance,
        diagnostic_lease,
        mode: startup.mode,
        session,
        open_settings: startup.open_settings && !open_onboarding,
        open_onboarding,
        settings,
        store,
        post_install_health,
    }))
}

fn first_run_pending() -> bool {
    lotus_windows::update::is_installed().unwrap_or(false)
        && std::env::current_exe()
            .is_ok_and(|exe| exe.with_file_name("lotus-first-run.pending").is_file())
}

pub(super) fn finish_first_run() {
    if first_run_pending()
        && let Ok(exe) = std::env::current_exe()
        && let Err(error) = fs::remove_file(exe.with_file_name("lotus-first-run.pending"))
    {
        lotus_windows::diagnostics::record_message("startup.first_run", &error.to_string());
    }
}

fn prepare_installed_health(
    store: &SettingsStore,
) -> Option<lotus_windows::update::PostInstallHealthCheck> {
    let health = (|| {
        if !lotus_windows::update::is_installed().map_err(|error| error.to_string())? {
            return Ok(None);
        }
        let health = lotus_windows::update::prepare_post_install_health()
            .map_err(|error| error.to_string())?;
        if health.is_some() {
            validate_post_install_files(store)?;
        }
        Ok::<_, String>(health)
    })();
    match health {
        Ok(health) => health,
        Err(error) => {
            lotus_windows::diagnostics::record_message(
                "update.post_install_preflight",
                &error,
            );
            None
        }
    }
}

fn validate_post_install_files(store: &SettingsStore) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let directory = executable
        .parent()
        .ok_or("Invalid installed Lotus directory")?;
    for component in [
        "lotus.exe",
        "lotus-shell.exe",
        lotus_settings_protocol::EXECUTABLE,
    ] {
        if !directory.join(component).is_file() {
            return Err(format!("The installed {component} is missing"));
        }
    }
    fs::File::open(store.settings_path())
        .map_err(|error| format!("Lotus settings could not be read: {error}"))?;
    Ok(())
}

fn load_settings(
    session: Session,
    live_sign_in: bool,
) -> Result<(DockSettings, SettingsStore, bool), AppError> {
    let live = lotus_windows::desktop::host::profile_directory()
        .ok_or(AppError::MissingLocalAppData)?;
    let settings_directory = if live_sign_in {
        live
    } else {
        // Keep rehearsal and diagnostic edits out of the sign-in profile.
        let isolated = live.join(if session.integrates_shell() {
            "rehearsal"
        } else {
            "preview"
        });
        seed_preview_settings(&live, &isolated)?;
        isolated
    };
    let store = SettingsStore::new(settings_directory);

    // Existing profiles may have a missing or stale onboarding version.
    let fresh =
        !store
            .settings_path()
            .try_exists()
            .map_err(|source| SettingsStoreError::Io {
                operation: "check settings at",
                path: store.settings_path(),
                source,
            })?;

    if fresh {
        let imported = live_sign_in
            .then(|| companion_preferences(&store))
            .flatten();
        let mut initial = if let Some(settings) = imported {
            settings
        } else {
            let mut defaults = decode_settings(include_str!(
                "../../../lotus-core/assets/settings.default.json"
            ))?;
            if !env!("CARGO_PKG_VERSION_PRE").is_empty() {
                defaults.update_channel = lotus_core::settings::UpdateChannel::Alpha;
            }
            defaults
        };
        if session.integrates_shell() {
            enforce_shell_search(&mut initial);
        }
        store.save(&initial)?;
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
    if session.integrates_shell() {
        enforce_shell_search(&mut settings);
    }
    Ok((settings, store, live_sign_in && fresh))
}

// Never load the companion store in place. Its migration and recovery paths write files.
fn companion_preferences(store: &SettingsStore) -> Option<DockSettings> {
    let legacy = store.directory().parent()?.join("settings.json");
    let source = fs::read_to_string(legacy).ok()?;
    let mut settings = decode_settings(source.trim_start_matches('\u{feff}')).ok()?;
    if settings.schema_version > lotus_core::settings::CURRENT_SETTINGS_SCHEMA_VERSION {
        return None;
    }
    settings.onboarding_version = 0;
    Some(settings)
}

/// The shell relies on Search as its way into Windows.
/// Use the same restrictions at load and Apply, including after a draft edit.
pub(super) fn enforce_shell_search(settings: &mut DockSettings) {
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
