use lotus_core::settings::ApplicationIconOverride;
use lotus_windows::WindowHandle;

use super::applications::SettingsApplicationRecord;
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
