use std::path::{Path, PathBuf};

use lotus_core::application::ApplicationIdentity;
use lotus_core::settings::DockSettings;
pub(crate) fn application_icon_path(
    settings: &DockSettings,
    app_user_model_id: Option<&str>,
    stable_id: Option<&str>,
    executable_path: &Path,
) -> Option<PathBuf> {
    let identity = ApplicationIdentity::from_path(
        app_user_model_id,
        stable_id,
        Some(executable_path),
        std::iter::empty(),
    );
    if let Some(path) = application_icon_path_for_identity(settings, &identity) {
        return Some(path);
    }
    // Search entries can carry a shortcut path instead of the catalog identity.
    // Only borrow an executable's icon when there is exactly one candidate.
    if identity.reliable_registered_id().is_some() || !stable_id?.contains(['\\', '/']) {
        return None;
    }
    let filename = executable_path.file_name()?.to_str()?;
    let mut candidates = settings
        .application_icon_overrides
        .iter()
        .filter(|entry| entry.matches(None, None, Some(filename)));
    let only = candidates.next()?;
    candidates
        .next()
        .is_none()
        .then(|| PathBuf::from(&only.image_path))
}

pub(crate) fn application_icon_path_for_identity(
    settings: &DockSettings,
    identity: &ApplicationIdentity,
) -> Option<PathBuf> {
    let custom = settings.application_icon_override_for(identity)?;
    Some(PathBuf::from(&custom.image_path))
}
