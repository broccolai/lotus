use std::path::{Component, Path, Prefix};
use std::ptr;

use lotus_core::application::is_reliable_registered_id;
use lotus_core::search::ApplicationEntry;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{
    IShellLinkDataList, IShellLinkW, SLDF_HAS_DARWINID, SLGP_RAWPATH, ShellLink,
};
use windows::core::{HSTRING, Interface};

use super::super::application_identity::shortcut_application_id;
use super::super::launch::{
    ComApartment, command_line_parameters, expand_environment_variables,
    resolve_executable, shortcut_arguments,
};

pub(super) fn shortcut_entry(
    name: String,
    path: &Path,
    identity: Option<&ShortcutIdentity>,
) -> ApplicationEntry {
    let target = path.to_string_lossy().into_owned();
    let mut entry = ApplicationEntry::new(name, target.clone(), Some(target));
    if let Some(identity) = identity.and_then(ShortcutIdentity::app_user_model_id) {
        entry = entry.with_app_user_model_id(identity);
    }
    entry
}

pub(super) struct ShortcutIdentity {
    app_user_model_id: Option<String>,
}

impl ShortcutIdentity {
    pub(super) fn from_path(path: &Path) -> Option<Self> {
        is_shortcut(path).then(|| Self {
            app_user_model_id: shortcut_application_id(path)
                .filter(|id| is_reliable_registered_id(id)),
        })
    }

    fn app_user_model_id(&self) -> Option<&str> {
        self.app_user_model_id.as_deref()
    }
}

fn is_shortcut(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
}

// A failed executable lookup alone also describes virtual shell links and
// advertised installers. Only discard positive evidence of a missing file.
pub(super) fn stale_shortcut(path: &Path) -> bool {
    is_shortcut(path)
        && (missing_local_file(path)
            || raw_program(path)
                .is_some_and(|target| missing_local_file(Path::new(&target))))
}

pub(super) fn missing_local_file(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    matches!(prefix.kind(), Prefix::Disk(_))
        && path.is_absolute()
        && !path.as_os_str().as_encoded_bytes().contains(&b'%')
        && path
            .symlink_metadata()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

fn raw_program(path: &Path) -> Option<String> {
    let _apartment = ComApartment::enter()?;
    let link: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let file: IPersistFile = link.cast().ok()?;
    unsafe { file.Load(&HSTRING::from(path), STGM_READ) }.ok()?;
    let data: IShellLinkDataList = link.cast().ok()?;
    if unsafe { data.GetFlags() }.ok()? & SLDF_HAS_DARWINID.0.cast_unsigned() != 0 {
        return None;
    }
    let mut buffer = vec![0_u16; 32_768];
    unsafe { link.GetPath(&mut buffer, ptr::null_mut(), SLGP_RAWPATH.0.cast_unsigned()) }
        .ok()?;
    let end = buffer.iter().position(|unit| *unit == 0)?;
    let target = expand_environment_variables(&String::from_utf16(&buffer[..end]).ok()?)?;
    target
        .to_ascii_lowercase()
        .ends_with(".exe")
        .then_some(target)
}

pub(super) fn is_chromium_web_app_shortcut(path: &Path) -> bool {
    if !is_shortcut(path) {
        return false;
    }

    let arguments = shortcut_arguments(path);
    let target = resolve_executable(&path.to_string_lossy());
    chromium_web_app_identity(arguments.as_deref(), target.as_deref())
}

fn chromium_web_app_identity(arguments: Option<&str>, target: Option<&Path>) -> bool {
    arguments.is_some_and(chromium_web_app_arguments)
        || target
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.to_ascii_lowercase().ends_with("_proxy.exe"))
}

fn chromium_web_app_arguments(arguments: &str) -> bool {
    command_line_parameters(arguments).iter().any(|argument| {
        let argument = argument.to_ascii_lowercase();
        argument.starts_with("--app-id=") || argument.starts_with("--app=")
    })
}
