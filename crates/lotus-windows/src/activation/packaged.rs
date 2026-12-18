//! Standalone sign-ins can lack Explorer's `AppsFolder` activation broker. Only
//! launch a desktop alias declared by the same installed application.
use std::path::Path;

use roxmltree::{Document, Node};
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::core::{HSTRING, PWSTR};
use windows_registry::CURRENT_USER;

const STATE: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";

pub(crate) fn application_alias(identity: &str) -> Option<String> {
    let (family, id) = identity.split_once('!')?;
    resolve(family, |app| app.attribute("Id") == Some(id))
}

pub(crate) fn startup_aliases() -> Vec<String> {
    let Ok(root) = CURRENT_USER.open(STATE) else {
        return Vec::new();
    };
    let mut aliases = Vec::new();
    for family in root.keys().into_iter().flatten() {
        let Ok(package) = root.open(&family) else {
            continue;
        };
        for task in package.keys().into_iter().flatten() {
            // Missing, disabled and unfamiliar states never imply permission.
            if package
                .open(&task)
                .and_then(|key| key.get_u32("State"))
                .ok()
                != Some(2)
            {
                continue;
            }
            if let Some(alias) = resolve(&family, |app| {
                app.descendants().any(|node| {
                    startup_extension(node)
                        && node.children().any(|child| {
                            child.has_tag_name("StartupTask")
                                && child.attribute("TaskId") == Some(task.as_str())
                        })
                })
            }) {
                aliases.push(alias);
            }
        }
    }
    aliases
}

fn startup_extension(node: Node<'_, '_>) -> bool {
    node.has_tag_name("Extension")
        && node.attribute("Category") == Some("windows.startupTask")
        && ["Executable", "EntryPoint", "Parameters"]
            .iter()
            .all(|&key| !node.has_attribute(key))
}

// Slack and Paint repeat some or all of the application target on their alias.
// A different executable, entry point or command line is a separate launch.
fn alias_extension(app: Node<'_, '_>, node: Node<'_, '_>) -> bool {
    node.has_tag_name("Extension")
        && node.attribute("Category") == Some("windows.appExecutionAlias")
        && !node.has_attribute("Parameters")
        && ["Executable", "EntryPoint"].iter().all(|&key| {
            node.attribute(key)
                .is_none_or(|value| Some(value) == app.attribute(key))
        })
}

fn resolve(family: &str, matches: impl Fn(Node<'_, '_>) -> bool) -> Option<String> {
    if !family.contains('_')
        || !family
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return None;
    }
    let manifest = manifest(family)?;
    let doc = Document::parse(&manifest).ok()?;
    let app = doc.descendants().find(|node| {
        node.has_tag_name("Application")
            && node.attribute("EntryPoint") == Some("Windows.FullTrustApplication")
            && matches(*node)
    })?;
    let exe = Path::new(app.attribute("Executable")?)
        .file_name()?
        .to_str()?;
    let alias = app
        .descendants()
        .filter(|node| alias_extension(app, *node))
        .flat_map(|node| node.descendants())
        .filter(|node| node.has_tag_name("ExecutionAlias"))
        .filter_map(|node| node.attribute("Alias"))
        .find(|name| {
            name.eq_ignore_ascii_case(exe) && name.to_ascii_lowercase().ends_with(".exe")
        })?;
    let aliases = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join(r"Microsoft\WindowsApps");
    let path = aliases.join(family).join(alias);
    if !alias_link(&path) || !alias_link(&aliases.join(alias)) {
        return None;
    }
    path.to_str().map(str::to_owned)
}

fn alias_link(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;

    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    path.symlink_metadata().is_ok_and(|meta| {
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && !meta.is_symlink()
    })
}

fn manifest(family: &str) -> Option<String> {
    let family = HSTRING::from(family);
    let mut name = [0_u16; 256];
    let mut full_name = PWSTR::null();
    let mut count = 1;
    let mut len = 256;
    // Only accept a single registered package. Windows returns a borrowed
    // pointer into name, which remains alive for the path lookup.
    unsafe {
        GetPackagesByPackageFamily(
            &family,
            &raw mut count,
            Some(&raw mut full_name),
            &raw mut len,
            Some(PWSTR(name.as_mut_ptr())),
        )
        .ok()
        .ok()?;
    }
    if count != 1 || full_name.is_null() {
        return None;
    }
    let mut path = [0_u16; 512];
    len = 512;
    unsafe {
        GetPackagePathByFullName(full_name, &raw mut len, Some(PWSTR(path.as_mut_ptr())))
            .ok()
            .ok()?;
    }
    let folder = String::from_utf16(path.get(..(len as usize).checked_sub(1)?)?).ok()?;
    std::fs::read_to_string(Path::new(&folder).join("AppxManifest.xml")).ok()
}
