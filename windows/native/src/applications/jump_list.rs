//! On-demand, read-only automatic Recent destinations for one dock menu.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{fs, ptr};

use lotus_core::application::is_reliable_registered_id;
use windows::Management::Policies::NamedPolicy;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::Win32::UI::Shell::{
    ADLT_RECENT, ApplicationDocumentLists, IApplicationDocumentLists, IEnumObjects,
    IShellItem, IShellLinkW, SIGDN_FILESYSPATH,
};
use windows::core::{HRESULT, HSTRING, IUnknown, Interface, h};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Value};

use crate::com::take_task_string;

const LIMIT: u32 = 8;

// NamedPolicy needs WinRT and shell enumeration needs an STA.
struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

/// Keep only for the originating popup. Never log or persist document data.
pub struct RecentDocuments {
    app_id: String,
    paths: Vec<PathBuf>,
}

impl RecentDocuments {
    /// Call on a worker only after an explicit menu request. Supply the original
    /// window/shortcut AUMID, never an inferred executable or normalized dock key.
    pub fn query(app_id: &str) -> Option<Self> {
        if !is_reliable_registered_id(app_id)
            || app_id.contains(':')
            || app_id.chars().any(|c| c.is_control() || c.is_whitespace())
            || app_id.encode_utf16().count() > 128
        {
            return None;
        }
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.ok()?;
        let _sta = Apartment;
        if !history_enabled() {
            return None;
        }
        let lists: IApplicationDocumentLists = unsafe {
            CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)
        }
        .ok()?;
        unsafe { lists.SetAppID(&HSTRING::from(app_id)) }.ok()?;
        let items: IEnumObjects = unsafe { lists.GetList(ADLT_RECENT, LIMIT) }.ok()?;
        let mut paths: Vec<PathBuf> = Vec::new();
        for _ in 0..LIMIT {
            let mut raw = [ptr::null_mut()];
            let mut fetched = 0;
            // Next returns S_FALSE at EOF. Request IUnknown so a link doesn't
            // terminate enumeration before a later document.
            unsafe { items.Next(&IUnknown::IID, &mut raw, Some(&raw mut fetched)) }.ok()?;
            if raw[0].is_null() {
                break;
            }
            // Next transferred one reference. Release it here on this STA.
            let object = unsafe { IUnknown::from_raw(raw[0]) };
            if fetched != 1 {
                return None;
            }
            if let Some(path) = document_path(&object)
                && !paths.iter().any(|p| p.file_name() == path.file_name())
            {
                paths.push(path);
            }
        }
        (!paths.is_empty() && history_enabled()).then(|| Self {
            app_id: app_id.to_owned(),
            paths,
        })
    }

    /// Use the original enumeration index, scoped to this exact popup.
    pub fn labels(&self) -> impl Iterator<Item = (usize, &str)> {
        self.paths
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((i, p.file_name()?.to_str()?)))
    }

    /// Consume the popup on explicit selection. Returns one data argument for
    /// an independently verified app handler. Never execute this path as a target.
    pub fn select(self, current_app_id: &str, index: usize) -> Option<PathBuf> {
        if self.app_id != current_app_id {
            return None;
        }
        let path = self.paths.into_iter().nth(index)?;
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.ok()?;
        let _sta = Apartment;
        (history_enabled() && local_file(&path)).then_some(path)
    }
}

fn document_path(object: &IUnknown) -> Option<PathBuf> {
    if object.cast::<IShellLinkW>().is_ok() {
        return None;
    }
    let item: IShellItem = object.cast().ok()?;
    let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    if name.is_null() {
        return None;
    }
    let text = unsafe { take_task_string(name) }.ok()?;
    let path = PathBuf::from(&text);
    (document_name(&text) && local_file(&path)).then_some(path)
}

fn document_name(text: &str) -> bool {
    let [drive, b':', b'\\', ..] = text.as_bytes() else {
        return false;
    };
    if !drive.is_ascii_alphabetic()
        || text[3..].contains([':', '/', '"', '<', '>', '|', '?', '*'])
        || text[3..]
            .split('\\')
            .any(|s| s.is_empty() || s.ends_with(['.', ' ']))
        || text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return false;
    }
    matches!(
        Path::new(text)
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("txt" | "md" | "pdf" | "docx" | "xlsx" | "pptx" | "png" | "jpg" | "jpeg")
    )
}

fn local_file(path: &Path) -> bool {
    let Some(root) = path.ancestors().last() else {
        return false;
    };
    if unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) } != DRIVE_FIXED {
        return false;
    }
    let mut current = root.to_owned();
    for part in path.iter().skip(2) {
        current.push(part);
        let Ok(metadata) = fs::symlink_metadata(&current) else {
            return false;
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return false;
        }
        if current == path {
            return metadata.is_file();
        }
    }
    false
}

fn history_enabled() -> bool {
    const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
    CURRENT_USER
        .open(ADVANCED)
        .and_then(|k| k.get_value("Start_TrackDocs"))
        .is_ok_and(|v| v == Value::from(1_u32))
        && [CURRENT_USER, LOCAL_MACHINE].into_iter().all(|hive| {
            unrestricted(hive, POLICY, "NoRecentDocsHistory")
                && unrestricted(hive, POLICY, "NoRecentDocsMenu")
        })
        && NamedPolicy::GetPolicyFromPath(h!("Start"), h!("HideRecentJumplists"))
            .and_then(|policy| policy.GetInt32())
            .is_ok_and(|value| value == 0)
}

fn unrestricted(hive: &Key, key: &str, name: &str) -> bool {
    match hive.open(key).and_then(|k| k.get_value(name)) {
        Ok(value) => value == Value::from(0_u32),
        Err(error) => {
            [HRESULT::from_win32(2), HRESULT::from_win32(3)].contains(&error.code())
        }
    }
}
