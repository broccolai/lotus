//! Standalone sign-ins can lack Explorer's `AppsFolder` activation broker. Only
//! launch a desktop alias declared by the same installed application.
use std::path::{Path, PathBuf};

use roxmltree::{Document, Node};
use windows::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};
use windows::core::{HSTRING, PWSTR};

pub(crate) fn application_alias(identity: &str) -> Option<String> {
    resolve(identity, None)
}

/// Only for comparing an existing Run command with a native startup task.
/// An execution alias cannot supply `StartupTask` activation data.
pub(crate) fn matching_alias(identity: &str, task_id: &str) -> Option<String> {
    resolve(identity, Some(task_id))
}

pub(crate) fn alias_directory() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps"))
}

// Slack and Paint repeat some or all of the application target on their alias.
// A different executable, entry point or command line is a separate launch.
fn alias_extension(app: Node<'_, '_>, node: Node<'_, '_>) -> bool {
    node.has_tag_name("Extension")
        && node.attribute("Category") == Some("windows.appExecutionAlias")
        && same_target(app, node)
}

fn same_target(app: Node<'_, '_>, node: Node<'_, '_>) -> bool {
    !node.has_attribute("Parameters")
        && ["Executable", "EntryPoint"].iter().all(|&key| {
            node.attribute(key)
                .is_none_or(|value| Some(value) == app.attribute(key))
        })
}

// UAP10 and UAP11 qualify launch options with XML namespaces. Looking
// up only the unqualified "Parameters" attribute loses that distinction.
fn overrides_launch(node: Node<'_, '_>) -> bool {
    node.attributes().any(|attribute| {
        matches!(
            attribute.name(),
            "Parameters" | "CurrentDirectoryPath" | "HostId" | "StartPage"
        )
    })
}

fn resolve(identity: &str, task_id: Option<&str>) -> Option<String> {
    let (family, id) = identity.split_once('!')?;
    if !family.contains('_')
        || !family
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return None;
    }
    let manifest = manifest(family)?;
    let doc = Document::parse(&manifest).ok()?;
    let alias = declared_alias(&doc, id, task_id)?;
    let aliases = alias_directory()?;
    let path = aliases.join(family).join(alias);
    if !alias_link(&path) || !alias_link(&aliases.join(alias)) {
        return None;
    }
    path.to_str().map(str::to_owned)
}

fn declared_alias<'a>(
    doc: &'a Document<'_>,
    id: &str,
    task_id: Option<&str>,
) -> Option<&'a str> {
    let mut apps = doc.descendants().filter(|node| {
        node.has_tag_name("Application")
            && node.attribute("EntryPoint") == Some("Windows.FullTrustApplication")
            && node.attribute("Id") == Some(id)
    });
    let app = apps.next()?;
    if let Some(task_id) = task_id {
        // Different tasks of one app may start different executables or pass
        // distinct parameters. An AUMID alone is not evidence of a duplicate.
        let mut tasks = app.descendants().filter(|node| {
            node.has_tag_name("StartupTask") && node.attribute("TaskId") == Some(task_id)
        });
        let extension = tasks.next()?.parent_element()?;
        if apps.next().is_some()
            || tasks.next().is_some()
            || !extension.has_tag_name("Extension")
            || extension.attribute("Category") != Some("windows.startupTask")
            || !same_target(app, extension)
            || overrides_launch(extension)
        {
            return None;
        }
    }

    let exe = Path::new(app.attribute("Executable")?)
        .file_name()?
        .to_str()?;
    let alias = app
        .descendants()
        .filter(|node| alias_extension(app, *node))
        .filter(|node| task_id.is_none() || !overrides_launch(*node))
        .flat_map(|node| node.descendants())
        .filter(|node| node.has_tag_name("ExecutionAlias"))
        .filter_map(|node| node.attribute("Alias"))
        .find(|name| {
            name.eq_ignore_ascii_case(exe) && name.to_ascii_lowercase().ends_with(".exe")
        })?;
    if task_id.is_some() {
        let declarations = doc.descendants().filter(|node| {
            node.has_tag_name("ExecutionAlias")
                && node
                    .attribute("Alias")
                    .is_some_and(|name| name.eq_ignore_ascii_case(alias))
        });
        if declarations.count() != 1 {
            return None;
        }
    }
    Some(alias)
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
