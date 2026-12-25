use std::path::{Path, PathBuf};
use std::{env, fs};

use lotus_core::application::ApplicationEntry;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::{VT_UI1, VT_VECTOR};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_CommonStartup,
    FOLDERID_ControlPanelFolder, FOLDERID_Desktop, FOLDERID_Programs,
    FOLDERID_PublicDesktop, FOLDERID_Startup, GPFIDL_DEFAULT, IEnumShellItems, IShellItem,
    IShellItem2, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SHGetPathFromIDListEx,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{BSTR, GUID, Interface};

use super::super::identity::APP_USER_MODEL_ID;
use super::super::launch::{
    command_line_parameters, decode_internet_shortcut, resolve_executable,
    shortcut_arguments,
};
use super::shortcuts::{chromium_web_app_identity, is_shortcut, shortcut_entry};
use crate::com::{ComApartment, take_task_string};
use crate::system::folders::known_folder;

const BEST_SHORTCUT: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_USER_MODEL_ID.fmtid,
    pid: 10,
};
const LINK_ARGUMENTS: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674),
    pid: 100,
};
const LINK_TARGET_PARSING_PATH: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25),
    pid: 2,
};

pub(super) fn program_folders() -> impl Iterator<Item = PathBuf> {
    [
        known_folder(&FOLDERID_Programs),
        known_folder(&FOLDERID_CommonPrograms),
    ]
    .into_iter()
    .flatten()
}

// Keep filtering and materialization on the same snapshot of each shortcut.
pub(super) struct ResolvedEntry {
    pub entry: ApplicationEntry,
    pub resolved_target: Option<PathBuf>,
    pub embedded_arguments: Option<String>,
    pub parsed_arguments: Vec<String>,
}

impl ResolvedEntry {
    pub(super) fn resolve(entry: ApplicationEntry) -> Self {
        let resolved_target = resolve_executable(&entry.launch_target);
        Self::with_target(entry, resolved_target)
    }

    fn with_target(entry: ApplicationEntry, resolved_target: Option<PathBuf>) -> Self {
        let embedded_arguments = shortcut_arguments(Path::new(&entry.launch_target));
        let parsed_arguments = embedded_arguments
            .as_deref()
            .or(entry.arguments.as_deref())
            .map(command_line_parameters)
            .unwrap_or_default();
        Self {
            entry,
            resolved_target,
            embedded_arguments,
            parsed_arguments,
        }
    }
}

pub(super) struct MenuEntries {
    pub programs: Vec<ResolvedEntry>,
    pub apps: Vec<(ApplicationEntry, Option<PathBuf>)>,
    pub extra: Vec<ResolvedEntry>,
}

pub(super) fn discover_start_menu_entries() -> MenuEntries {
    let programs = discover_entries(program_folders());
    let apps = discover_shell_folder_entries(&FOLDERID_AppsFolder, apps_folder_entry);
    let mut extra = discover_desktop_web_apps();
    let control_panel =
        discover_shell_folder_entries(&FOLDERID_ControlPanelFolder, control_panel_entry);
    for entry in control_panel {
        if !programs
            .iter()
            .map(|program| &program.entry)
            .chain(apps.iter().map(|(app, _)| app))
            .chain(extra.iter().map(|item| &item.entry))
            .any(|existing| existing.name.eq_ignore_ascii_case(&entry.name))
        {
            extra.push(ResolvedEntry::resolve(entry));
        }
    }
    MenuEntries {
        programs,
        apps,
        extra,
    }
}

fn discover_desktop_web_apps() -> Vec<ResolvedEntry> {
    let mut candidates = desktop_roots()
        .into_iter()
        .enumerate()
        .flat_map(|(root_index, root)| {
            supported_files(&root)
                .into_iter()
                .filter(|path| is_shortcut(path))
                .filter_map(move |path| {
                    let name = display_name(&path)?;
                    if should_exclude(&name) {
                        return None;
                    }
                    let item = ResolvedEntry::resolve(ApplicationEntry::new(
                        name,
                        path.to_string_lossy(),
                        None,
                    ));
                    chromium_web_app_identity(
                        &item.parsed_arguments,
                        item.resolved_target.as_deref(),
                    )
                    .then(|| (item.entry.name.to_lowercase(), root_index, item, path))
                })
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| {
        (&left.0, left.1)
            .cmp(&(&right.0, right.1))
            .then_with(|| compare_paths(&left.3, &right.3))
    });
    candidates.into_iter().map(|(_, _, item, _)| item).collect()
}

fn desktop_roots() -> Vec<PathBuf> {
    let mut candidates = [
        known_folder(&FOLDERID_Desktop),
        known_folder(&FOLDERID_PublicDesktop),
        env::var_os("USERPROFILE").map(|profile| PathBuf::from(profile).join("Desktop")),
        env::var_os("PUBLIC").map(|public| PathBuf::from(public).join("Desktop")),
        env::var_os("OneDrive").map(|onedrive| PathBuf::from(onedrive).join("Desktop")),
        env::var_os("OneDriveConsumer")
            .map(|onedrive| PathBuf::from(onedrive).join("Desktop")),
        env::var_os("OneDriveCommercial")
            .map(|onedrive| PathBuf::from(onedrive).join("Desktop")),
    ]
    .into_iter()
    .flatten()
    .filter(|path| path.is_dir())
    .collect::<Vec<_>>();
    candidates.sort_by_key(|path| path_sort_key(path));
    candidates.dedup_by(|left, right| path_sort_key(left) == path_sort_key(right));
    candidates
}

fn discover_shell_folder_entries<T>(
    folder_id: &GUID,
    make_entry: fn(&IShellItem, String) -> Option<T>,
) -> Vec<T> {
    let Some(_apartment) = ComApartment::enter() else {
        return Vec::new();
    };
    let Ok(folder) =
        (unsafe { SHGetKnownFolderItem::<IShellItem>(folder_id, KF_FLAG_DEFAULT, None) })
    else {
        return Vec::new();
    };
    let Ok(enumerator) =
        (unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) })
    else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    loop {
        let mut item = [None];
        let mut fetched = 0;
        if unsafe { enumerator.Next(&mut item, Some(&raw mut fetched)) }.is_err()
            || fetched == 0
        {
            break;
        }
        let Some(item) = item[0].take() else {
            continue;
        };
        let Some(name) = shell_item_text(&item, SIGDN_NORMALDISPLAY) else {
            continue;
        };
        if name.starts_with("::{") {
            continue;
        }
        if let Some(entry) = make_entry(&item, name) {
            entries.push(entry);
        }
    }
    entries
}

fn apps_folder_entry(
    item: &IShellItem,
    name: String,
) -> Option<(ApplicationEntry, Option<PathBuf>)> {
    let identity = shell_item_text(item, SIGDN_PARENTRELATIVEPARSING)?;
    if should_exclude(&name)
        || identity.starts_with("http://")
        || identity.starts_with("https://")
    {
        return None;
    }
    let apps_folder_target = format!(r"shell:AppsFolder\{identity}");
    let item = item.cast::<IShellItem2>().ok();
    let canonical_target = item
        .as_ref()
        .and_then(|item| shell_item_property(item, &LINK_TARGET_PARSING_PATH));
    let arguments = item
        .as_ref()
        .and_then(|item| shell_item_property(item, &LINK_ARGUMENTS));
    let launch_target = canonical_target.unwrap_or_else(|| apps_folder_target.clone());

    let app_id = item
        .as_ref()
        .and_then(|item| shell_item_property(item, &APP_USER_MODEL_ID))
        .unwrap_or(identity);
    // Packaged identities keep their original AppsFolder activation.
    let path = if app_id.contains('!') {
        None
    } else {
        item.as_ref().and_then(best_shortcut)
    };
    Some((
        ApplicationEntry::new(name, launch_target, Some(apps_folder_target))
            .with_arguments(arguments.as_deref())
            .with_app_user_model_id(app_id),
        path,
    ))
}

// System.AppUserModel.BestShortcut is an optional absolute ITEMIDLIST.
// Only match it against already discovered shortcuts, never launch it directly.
fn best_shortcut(item: &IShellItem2) -> Option<PathBuf> {
    // SAFETY: Only borrow the vector after checking its tag. The owned
    // PROPVARIANT keeps the storage alive through the shell call.
    let value = unsafe { item.GetProperty(&BEST_SHORTCUT) }.ok()?;
    if value.vt() != (VT_VECTOR | VT_UI1) {
        return None;
    }
    let vector = unsafe { value.Anonymous.Anonymous.Anonymous.caub };
    if vector.pElems.is_null() || !(4..=65536).contains(&vector.cElems) {
        return None;
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(vector.pElems, vector.cElems as usize) };
    if !complete_id_list(bytes) {
        return None;
    }
    let mut path = vec![0u16; 32768];
    // SAFETY: The shell supplied a terminated PIDL and the output slice
    // owns the writable capacity passed by the bindings.
    unsafe { SHGetPathFromIDListEx(vector.pElems.cast(), &mut path, GPFIDL_DEFAULT) }
        .ok()
        .ok()?;
    let len = path.iter().position(|&unit| unit == 0)?;
    Some(PathBuf::from(String::from_utf16(&path[..len]).ok()?))
}

fn complete_id_list(mut bytes: &[u8]) -> bool {
    while let [lo, hi, ..] = bytes {
        let size = usize::from(u16::from_le_bytes([*lo, *hi]));
        match size {
            0 => return bytes.len() == 2,
            1 => return false,
            _ if size > bytes.len() => return false,
            _ => bytes = &bytes[size..],
        }
    }
    false
}

fn control_panel_entry(item: &IShellItem, name: String) -> Option<ApplicationEntry> {
    if should_exclude(&name) {
        return None;
    }
    let parsing_name = shell_item_text(item, SIGDN_DESKTOPABSOLUTEPARSING)?;
    let target = format!("shell:{parsing_name}");
    Some(ApplicationEntry::new(name, target.clone(), Some(target)).hidden_until_search())
}

fn shell_item_property(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    let value: PROPVARIANT = unsafe { item.GetProperty(key) }.ok()?;
    let value = BSTR::try_from(&value).ok()?.to_string();
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn shell_item_text(
    item: &IShellItem,
    format: windows::Win32::UI::Shell::SIGDN,
) -> Option<String> {
    let text = unsafe { item.GetDisplayName(format) }.ok()?;
    let text = unsafe { take_task_string(text) }.ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn discover_entries(roots: impl IntoIterator<Item = PathBuf>) -> Vec<ResolvedEntry> {
    let mut candidates = Vec::new();
    // Startup links often carry background-only arguments. They belong to
    // sign-in dispatch and can otherwise outrank the interactive shortcut.
    let startup = [
        known_folder(&FOLDERID_Startup),
        known_folder(&FOLDERID_CommonStartup),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    for (root_index, root) in roots.into_iter().enumerate() {
        for path in supported_files(&root) {
            if startup.iter().any(|folder| path.starts_with(folder)) {
                continue;
            }
            let Some(name) = display_name(&path) else {
                continue;
            };
            if should_exclude(&name) {
                continue;
            }
            candidates.push((
                catalog_priority(&path, &name),
                name.to_lowercase(),
                root_index,
                name,
                path,
            ));
        }
    }
    candidates.sort_by(|left, right| {
        (left.0, &left.1, left.2)
            .cmp(&(right.0, &right.1, right.2))
            .then_with(|| compare_paths(&left.4, &right.4))
    });
    candidates
        .into_iter()
        .filter_map(|(_, _, _, name, path)| {
            // Use the same resolution for filtering and identity within this scan.
            let resolved_target = resolve_executable(&path.to_string_lossy());
            if !is_launchable_entry(&path, resolved_target.as_deref()) {
                return None;
            }
            Some(ResolvedEntry::with_target(
                shortcut_entry(name, &path),
                resolved_target,
            ))
        })
        .collect()
}

fn supported_files(root: &Path) -> Vec<PathBuf> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();

    while let Some(directory) = pending.pop() {
        let Ok(children) = fs::read_dir(directory) else {
            continue;
        };
        for child in children.flatten() {
            let path = child.path();
            let Ok(kind) = child.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && is_supported(&path) {
                files.push(path);
            }
        }
    }

    files
}

fn compare_paths(left: &Path, right: &Path) -> std::cmp::Ordering {
    path_sort_key(left)
        .cmp(&path_sort_key(right))
        .then_with(|| left.as_os_str().cmp(right.as_os_str()))
}

fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["lnk", "url", "appref-ms", "exe"]
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
}

fn display_name(path: &Path) -> Option<String> {
    let name = path.file_stem()?.to_string_lossy();
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some(
        match name.to_ascii_lowercase().as_str() {
            "administrative tools" => "Windows Tools",
            "dfrgui" => "Defragment and Optimize Drives",
            "livecaptions" => "Live Captions",
            "recoverydrive" => "Recovery Drive",
            "security configuration management" => "Local Security Policy",
            "services" => "Services",
            "voiceaccess" => "Voice Access",
            _ => name,
        }
        .to_owned(),
    )
}

fn should_exclude(name: &str) -> bool {
    let name = name.to_lowercase();
    name.starts_with("uninstall")
        || name.ends_with(" help")
        || name.ends_with(" readme")
        || name.ends_with(" manual")
        || name.ends_with(" support center")
        || name.ends_with(" website")
        || name.ends_with(" release notes")
        || name.starts_with("documentation for ")
        || name == "windows software development kit"
}

fn is_launchable_entry(path: &Path, resolved_target: Option<&Path>) -> bool {
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("url"))
    {
        if path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("lnk"))
        {
            return resolved_target.is_none_or(|target| {
                !target
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| {
                        ["url", "htm", "html", "chm"]
                            .iter()
                            .any(|web| value.eq_ignore_ascii_case(web))
                    })
            });
        }
        return true;
    }
    let Some(contents) = fs::read(path)
        .ok()
        .and_then(|bytes| decode_internet_shortcut(&bytes))
    else {
        return false;
    };
    contents
        .lines()
        .find_map(|line| {
            let (key, value) = line.trim().split_once('=')?;
            key.eq_ignore_ascii_case("url").then_some(value)
        })
        .is_some_and(|target| {
            let target = target.trim().to_ascii_lowercase();
            !target.starts_with("http://") && !target.starts_with("https://")
        })
}

fn catalog_priority(path: &Path, name: &str) -> u8 {
    const EVERYDAY_WINDOWS: [&str; 3] = ["accessories", "accessibility", "system tools"];
    const ADVANCED_TOOLS: [&str; 5] = [
        "administrative tools",
        "application verifier",
        "visual studio tools",
        "windows kits",
        "windows powershell",
    ];
    let folders = path
        .ancestors()
        .filter_map(|ancestor| ancestor.file_name()?.to_str())
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    if folders.iter().any(|folder| {
        ADVANCED_TOOLS
            .iter()
            .any(|advanced| folder.starts_with(advanced))
    }) {
        return 2;
    }
    u8::from(
        name == "Windows Tools"
            || folders
                .iter()
                .any(|folder| EVERYDAY_WINDOWS.iter().any(|everyday| folder == everyday)),
    )
}

fn path_sort_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}
