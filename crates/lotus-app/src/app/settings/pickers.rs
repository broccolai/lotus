use lotus_core::settings::ApplicationIconOverride;
use lotus_settings::scene::{SettingsApplicationRecord, SettingsScene};
use lotus_windows::WindowHandle;
use lotus_windows::dialog::show_error;

use super::SettingsRuntime;

impl SettingsRuntime {
    pub(in crate::app) fn open_font_picker(&mut self) {
        self.pointer_cancelled();
        let families = match lotus_windows::font::installed_font_families() {
            Ok(families) => families,
            Err(error) => {
                lotus_windows::diagnostics::record_error("settings.font_catalog", &error);
                show_error(
                    self.owner(),
                    "Lotus Settings",
                    "Installed fonts could not be loaded. The recommended fonts are still available.",
                );
                Vec::new()
            }
        };
        self.scene.show_font_picker(families);
        self.invalidate();
    }
}

pub(in crate::app) enum MascotImageOutcome {
    Updated,
    Unchanged,
}

pub(in crate::app) enum ApplicationIconOutcome {
    Updated,
    Unchanged,
}

pub(in crate::app) enum ColorOutcome {
    Changed,
    Unchanged,
}

pub(in crate::app) fn choose_mascot_image(
    owner: WindowHandle,
    settings_directory: &std::path::Path,
    scene: &mut SettingsScene,
) -> MascotImageOutcome {
    match pick_mascot_image(owner, settings_directory) {
        Ok(Some(stored)) => {
            scene.set_mascot_image_path(Some(stored));
            MascotImageOutcome::Updated
        }
        Ok(None) => MascotImageOutcome::Unchanged,
        Err(error) => {
            show_error(owner, "Lotus Settings", &error);
            MascotImageOutcome::Unchanged
        }
    }
}

pub(super) fn pick_mascot_image(
    owner: WindowHandle,
    settings_directory: &std::path::Path,
) -> Result<Option<String>, String> {
    let path = lotus_windows::image_picker::choose_image(owner)
        .map_err(|error| format!("Lotus could not open the image picker.\n\n{error}"))?;
    path.map(|path| {
        lotus_assets::import_custom_image(&path, settings_directory)
            .map(|stored| stored.to_string_lossy().into_owned())
            .map_err(|error| format!("Lotus could not use that image.\n\n{error}"))
    })
    .transpose()
}

pub(in crate::app) fn choose_application_icon(
    id: &str,
    owner: WindowHandle,
    settings_directory: &std::path::Path,
    scene: &mut SettingsScene,
    applications: &[SettingsApplicationRecord],
) -> ApplicationIconOutcome {
    let Some(record) = applications
        .iter()
        .find(|record| record.id.eq_ignore_ascii_case(id))
    else {
        return ApplicationIconOutcome::Unchanged;
    };

    match pick_application_icon(record, owner, settings_directory) {
        Ok(Some(override_)) => {
            scene.set_application_icon_override(override_);
            ApplicationIconOutcome::Updated
        }
        Ok(None) => ApplicationIconOutcome::Unchanged,
        Err(error) => {
            show_error(owner, "Lotus Settings", &error);
            ApplicationIconOutcome::Unchanged
        }
    }
}

pub(super) fn pick_application_icon(
    record: &SettingsApplicationRecord,
    owner: WindowHandle,
    settings_directory: &std::path::Path,
) -> Result<Option<ApplicationIconOverride>, String> {
    let path = lotus_windows::image_picker::choose_image(owner)
        .map_err(|error| format!("Lotus could not open the image picker.\n\n{error}"))?;
    let Some(path) = path else {
        return Ok(None);
    };
    let stored = lotus_assets::import_application_icon(&path, settings_directory)
        .map_err(|error| format!("Lotus could not use that image.\n\n{error}"))?;
    Ok(Some(ApplicationIconOverride {
        id: record.id.clone(),
        image_path: stored.to_string_lossy().into_owned(),
        app_user_model_id: record.app_user_model_id.clone(),
        match_executables: record.match_executables.clone(),
        ..Default::default()
    }))
}

#[derive(Clone, Copy)]
pub(in crate::app) enum ColorTarget {
    Background,
    Accent,
    Foreground,
}

pub(in crate::app) fn choose_color(
    scene: &mut SettingsScene,
    owner: WindowHandle,
    target: ColorTarget,
) -> ColorOutcome {
    let initial = match target {
        ColorTarget::Background => &scene.draft().background_color,
        ColorTarget::Accent => &scene.draft().accent_color,
        ColorTarget::Foreground => &scene.draft().foreground_color,
    };

    match lotus_windows::color_picker::choose_color(owner, initial) {
        Ok(Some(color)) => {
            match target {
                ColorTarget::Background => scene.set_background_color(color),
                ColorTarget::Accent => scene.set_accent_color(color),
                ColorTarget::Foreground => scene.set_foreground_color(color),
            }
            ColorOutcome::Changed
        }
        Ok(None) => ColorOutcome::Unchanged,
        Err(error) => {
            show_error(
                owner,
                "Lotus Settings",
                &format!("Lotus could not open the color picker.\n\n{error}"),
            );
            ColorOutcome::Unchanged
        }
    }
}
