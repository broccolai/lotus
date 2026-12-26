//! On-demand, read-only automatic Recent destinations for one dock menu.

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::Duration;
use std::{fs, ptr};

use lotus_core::application::is_reliable_registered_id;
use lotus_ui::theme::InterfaceFont;
use windows::Management::Policies::NamedPolicy;
use windows::System::{Launcher, User};
use windows::Win32::Foundation::{LPARAM, S_OK, WPARAM};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};
use windows::Win32::Storage::Packaging::Appx::VerifyApplicationUserModelId;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize};
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::Win32::UI::Shell::{
    ADLT_RECENT, ASSOC_FILTER_NONE, ApplicationDocumentLists, BHID_DataObject,
    IApplicationDocumentLists, IAssocHandler, IEnumObjects, IObjectWithAppUserModelID,
    IShellItem, IShellItemArray, IShellLinkW, SHAssocEnumHandlers,
    SHCreateItemFromParsingName, SHCreateShellItemArrayFromShellItem, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_NULL};
use windows::core::{HRESULT, HSTRING, IUnknown, Interface, h};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Value};

use crate::com::take_task_string;
use crate::graphics::context_menu_surface::recent_labels;

const LIMIT: u32 = 8;
const MAX_ROWS: usize = 4;
const MAX_HANDLERS: usize = 64;

const EXTENSIONS: &[&str] = &[
    "txt", "md", "pdf", "docx", "xlsx", "pptx", "png", "jpg", "jpeg",
];

// Bound stalled shell calls even across rapid menu replacements.
static WORKERS: AtomicUsize = AtomicUsize::new(0);
struct WorkerSlot;
impl Drop for WorkerSlot {
    fn drop(&mut self) {
        WORKERS.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Reply {
    labels: OnceLock<Vec<(usize, String)>>,
    revoked: AtomicBool,
}

/// One channel per popup. Dropping its only sender cancels the snapshot.
/// Paths and COM interfaces never cross into the presentation thread.
pub struct RecentMenu {
    reply: Arc<Reply>,
    selection: mpsc::Sender<usize>,
}

impl RecentMenu {
    pub fn request(app_id: String, font: InterfaceFont, dpi: u32) -> Option<Self> {
        WORKERS
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 2).then_some(n + 1)
            })
            .ok()?;
        let slot = WorkerSlot;
        let thread = unsafe { GetCurrentThreadId() };
        let (selection, commands) = mpsc::channel();
        let reply = Arc::new(Reply::default());
        let worker = Arc::downgrade(&reply);
        std::thread::Builder::new()
            .name("lotus-recent".into())
            .spawn(move || {
                let _slot = slot;
                if unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.is_err() {
                    return;
                }
                let apartment = Apartment;
                let Some(documents) =
                    RecentDocuments::query(&app_id, || worker.strong_count() != 0)
                else {
                    return;
                };
                let wake = || unsafe {
                    let _ = PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0));
                };
                {
                    // Fit the entire bounded snapshot first. Distinct paths can
                    // share a basename or collide after trimming. Suppress both
                    // and let later unambiguous rows fill the menu in shell order.
                    let mut labels = recent_labels(&font, dpi, documents.labels());
                    labels.truncate(MAX_ROWS);
                    if labels.is_empty() || !history_enabled() {
                        return;
                    }
                    let Some(reply) = worker.upgrade() else {
                        return;
                    };
                    let _ = reply.labels.set(labels);
                    wake();
                }
                loop {
                    match commands.recv_timeout(Duration::from_millis(500)) {
                        Ok(index) => {
                            if documents.open(index).is_none() {
                                drop(apartment);
                                // The dialog also logs its text. Keep document data private.
                                crate::system::dialog::show_unowned_error(
                                    "Lotus",
                                    "Lotus could not open this recent document.",
                                );
                            }
                            return;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) if history_enabled() => {}
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Some(reply) = worker.upgrade() {
                                reply.revoked.store(true, Ordering::Release);
                                wake();
                            }
                            return;
                        }
                    }
                }
            })
            .ok()?;
        Some(Self { reply, selection })
    }

    pub fn labels(&self) -> Option<&[(usize, String)]> {
        self.reply.labels.get().map(Vec::as_slice)
    }

    pub fn revoked(&self) -> bool {
        self.reply.revoked.load(Ordering::Acquire)
    }

    pub fn select(self, index: usize) {
        if !self.revoked()
            && self
                .labels()
                .is_some_and(|rows| rows.iter().any(|(i, _)| *i == index))
        {
            let _ = self.selection.send(index);
        }
    }
}

// NamedPolicy needs WinRT and shell enumeration needs an STA.
struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

/// Keep only for the originating popup. Never log or persist document data.
struct RecentDocuments {
    app_id: String,
    paths: Vec<PathBuf>,
}

impl RecentDocuments {
    /// Call on a worker only after an explicit menu request. Supply the original
    /// window/shortcut AUMID, never an inferred executable or normalized dock key.
    fn query(app_id: &str, current: impl Fn() -> bool) -> Option<Self> {
        if !is_reliable_registered_id(app_id)
            || app_id.contains(':')
            || app_id.chars().any(|c| c.is_control() || c.is_whitespace())
            || app_id.encode_utf16().count() > 128
            || unsafe { VerifyApplicationUserModelId(&HSTRING::from(app_id)) }.is_err()
        {
            return None;
        }
        if !history_enabled() {
            return None;
        }
        let supported: Vec<_> = EXTENSIONS
            .iter()
            .copied()
            .filter(|ext| current() && handler_for(app_id, ext).is_some())
            .collect();
        if supported.is_empty() || !current() || !history_enabled() {
            return None;
        }
        let lists: IApplicationDocumentLists = unsafe {
            CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)
        }
        .ok()?;
        unsafe { lists.SetAppID(&HSTRING::from(app_id)) }.ok()?;
        if !current() || !history_enabled() {
            return None;
        }
        // GetList can include pinned destinations without identifying them as
        // such. It does not expose another application's custom tasks.
        let items: IEnumObjects = unsafe { lists.GetList(ADLT_RECENT, LIMIT) }.ok()?;
        let mut paths: Vec<PathBuf> = Vec::new();
        for _ in 0..LIMIT {
            if !current() {
                return None;
            }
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
                && supported.contains(&extension(&path)?.as_str())
                && !paths.contains(&path)
            {
                paths.push(path);
            }
        }
        (!paths.is_empty() && history_enabled()).then(|| Self {
            app_id: app_id.to_owned(),
            paths,
        })
    }

    /// Keep the path index scoped to this exact popup.
    fn labels(&self) -> impl Iterator<Item = (usize, &str)> {
        self.paths
            .iter()
            .enumerate()
            .filter_map(|(i, p)| Some((i, p.file_name()?.to_str()?)))
    }

    // One literal shell item and the verified AUMID. No association fallback.
    fn open(self, index: usize) -> Option<()> {
        let path = self.paths.get(index)?;
        if !history_enabled() || !local_file(path) {
            return None;
        }
        let handler = handler_for(&self.app_id, &extension(path)?)?;
        if !history_enabled() || !local_file(path) {
            return None;
        }
        let item: IShellItem =
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None) }
                .ok()?;
        // Reject shell parsing that resolves to a different filesystem name.
        if file_path(&item)?.as_os_str() != path.as_os_str() {
            return None;
        }
        let array: IShellItemArray =
            unsafe { SHCreateShellItemArrayFromShellItem(&item) }.ok()?;
        let data: IDataObject =
            unsafe { array.BindToHandler(None, &BHID_DataObject) }.ok()?;
        let invoker = unsafe { handler.CreateInvoker(&data) }.ok()?;
        // The generated Result<()> projection also accepts S_FALSE, which
        // explicitly means this handler does not support the selection.
        let support = unsafe { (invoker.vtable().SupportsSelection)(invoker.as_raw()) };
        if support != S_OK || !history_enabled() || !local_file(path) {
            return None;
        }
        unsafe { invoker.Invoke() }.ok()
    }
}

// WinRT discovery alone does not prove ActivateForFile support (guest Paint
// returned E_APPLICATION_NOT_REGISTERED). Resolve the actual Open With object
// afresh at selection and bind the selection to that same object only.
fn handler_for(app_id: &str, extension: &str) -> Option<IAssocHandler> {
    let suffix = HSTRING::from(format!(".{extension}"));
    let apps = Launcher::FindFileHandlersAsync(&suffix).ok()?.join().ok()?;
    let expected = HSTRING::from(app_id);
    if !apps
        .into_iter()
        .any(|app| app.AppUserModelId().is_ok_and(|id| id == expected))
    {
        return None;
    }
    let handlers = unsafe { SHAssocEnumHandlers(&suffix, ASSOC_FILTER_NONE) }.ok()?;
    let mut found = None;
    // Require EOF to prove uniqueness. Never guess from the executable, UI
    // name, ProgID or the order in which Windows presents handlers.
    for _ in 0..=MAX_HANDLERS {
        let mut slot = [None];
        let mut fetched = 0;
        unsafe { handlers.Next(&mut slot, Some(&raw mut fetched)) }.ok()?;
        let [handler] = slot;
        let handler = match (fetched, handler) {
            (0, None) => return found,
            (1, Some(handler)) => handler,
            _ => return None,
        };
        if handler_id(&handler).as_deref() != Some(app_id) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(handler);
    }
    None
}

fn handler_id(handler: &IAssocHandler) -> Option<String> {
    let identity: IObjectWithAppUserModelID = handler.cast().ok()?;
    let value = unsafe { identity.GetAppID() }.ok()?;
    if value.is_null() {
        return None;
    }
    unsafe { take_task_string(value) }.ok()
}

fn extension(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}

fn document_path(object: &IUnknown) -> Option<PathBuf> {
    if object.cast::<IShellLinkW>().is_ok() {
        return None;
    }
    let item: IShellItem = object.cast().ok()?;
    file_path(&item)
}

fn file_path(item: &IShellItem) -> Option<PathBuf> {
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
    extension(Path::new(text)).is_some_and(|ext| EXTENSIONS.contains(&ext.as_str()))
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
    let preference = |hive| read_setting(hive, ADVANCED, "Start_TrackDocs");
    tracking_enabled(preference(CURRENT_USER), || preference(LOCAL_MACHINE))
        && [CURRENT_USER, LOCAL_MACHINE].into_iter().all(|hive| {
            ["NoRecentDocsHistory", "NoRecentDocsMenu"]
                .into_iter()
                .all(|name| {
                    read_setting(hive, POLICY, name)
                        .is_ok_and(|value| value.is_none_or(|v| v == Value::from(0_u32)))
                })
        })
        && jump_list_policy_allows().unwrap_or(false)
}

// The shell checks HKCU, then HKLM, then defaults to enabled. Only a
// confirmed missing setting can advance to the next source.
fn tracking_enabled(
    user: Result<Option<Value>, ()>,
    machine: impl FnOnce() -> Result<Option<Value>, ()>,
) -> bool {
    match user {
        Ok(None) => machine(),
        value => value,
    }
    .is_ok_and(|value| value.is_none_or(|v| v == Value::from(1_u32)))
}

fn read_setting(hive: &Key, key: &str, name: &str) -> Result<Option<Value>, ()> {
    match hive.open(key).and_then(|k| k.get_value(name)) {
        Ok(value) => Ok(Some(value)),
        Err(error)
            if [HRESULT::from_win32(2), HRESULT::from_win32(3)].contains(&error.code()) =>
        {
            Ok(None)
        }
        Err(_) => Err(()),
    }
}

fn jump_list_policy_allows() -> windows::core::Result<bool> {
    let area = h!("Start");
    let name = h!("HideRecentJumplists");
    let device = NamedPolicy::GetPolicyFromPath(area, name)?;
    if device.GetInt32()? != 0 {
        return Ok(false);
    }
    let user = User::GetDefault()?;
    Ok(NamedPolicy::GetPolicyFromPathForUser(&user, area, name)?.GetInt32()? == 0)
}
