use std::fs;

use lotus_core::settings::{
    CURRENT_ONBOARDING_VERSION, DockSettings, SettingsLoadSource, SettingsStore,
    SettingsStoreError, decode_settings,
};
use lotus_windows::single_instance::SingleInstance;
use lotus_windows::startup::{StartupMode, parse_startup_args, wait_for_restart_source};

use super::{AppError, Session};

pub(super) struct Launch {
    pub(super) instance: SingleInstance,
    pub(super) mode: StartupMode,
    pub(super) session: Session,
    pub(super) open_settings: bool,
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
    let supervisor = lotus_windows::desktop::host::Supervisor::inherited()
        .filter(lotus_windows::desktop::host::Supervisor::is_attached);
    let standalone = startup.mode == StartupMode::StandaloneShell;
    let Some(instance) = SingleInstance::acquire(startup.mode)? else {
        return Ok(None);
    };
    let diagnostic_lease = if standalone && supervisor.is_none() {
        Some(SingleInstance::acquire_shell_lease()?.ok_or(AppError::ShellMaintenance)?)
    } else {
        None
    };
    if standalone && lotus_windows::desktop::dock_blocked() {
        return Err(AppError::DesktopAlreadyRunning);
    }

    let (settings, store) = load_settings(startup.mode)?;
    let session = Session::new(
        startup.mode,
        settings.onboarding_version < CURRENT_ONBOARDING_VERSION,
    );
    let post_install_health = if standalone
        && supervisor
            .as_ref()
            .is_some_and(lotus_windows::desktop::host::Supervisor::active_sign_in)
    {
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
        open_settings: startup.open_settings,
        settings,
        store,
        post_install_health,
    }))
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
        "unins000.exe",
    ] {
        if !directory.join(component).is_file() {
            return Err(format!("The installed {component} is missing"));
        }
    }
    fs::File::open(store.settings_path())
        .map_err(|error| format!("Lotus settings could not be read: {error}"))?;
    Ok(())
}

fn load_settings(mode: StartupMode) -> Result<(DockSettings, SettingsStore), AppError> {
    let live = lotus_windows::desktop::host::profile_directory()
        .ok_or(AppError::MissingLocalAppData)?;
    let settings_directory = if mode == StartupMode::StandaloneShell
        && lotus_windows::desktop::host::Supervisor::inherited()
            .is_some_and(|host| host.active_sign_in())
    {
        live
    } else {
        // Keep rehearsal and diagnostic edits out of the sign-in profile.
        let isolated = live.join(if mode == StartupMode::StandaloneShell {
            "rehearsal"
        } else {
            "preview"
        });
        seed_preview_settings(&live, &isolated)?;
        isolated
    };
    let store = SettingsStore::new(settings_directory);

    let settings_existed = store.settings_path().exists();

    if !settings_existed {
        let mut shipped_defaults = decode_settings(include_str!(
            "../../../lotus-core/assets/settings.default.json"
        ))?;
        if mode == StartupMode::StandaloneShell {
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

/// The shell relies on Search as its way into Windows.
/// Use the same restrictions at load and Apply, including after a draft edit.
pub(super) fn standalone_settings(settings: &mut DockSettings) {
    settings.onboarding_version = CURRENT_ONBOARDING_VERSION;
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
