use std::path::PathBuf;

use windows::Win32::UI::Shell::{KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::core::GUID;

use crate::com::take_task_string;

pub(crate) fn known_folder(folder: &GUID) -> Option<PathBuf> {
    let path = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) }.ok()?;
    unsafe { take_task_string(path) }.ok().map(PathBuf::from)
}
