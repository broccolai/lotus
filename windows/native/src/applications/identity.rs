use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use lotus_core::application::{
    LaunchSpec, ObservedProperty, WindowApplicationFactsObservation,
};
use lotus_core::window::WindowId;
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::Variant::VT_NULL;
use windows::Win32::UI::Shell::PropertiesSystem::{
    IPropertyStore, SHGetPropertyStoreForWindow,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::IsWindow;
use windows::core::{BSTR, GUID, Interface, PCWSTR};

use crate::com::ComApartment;

const APP_USER_MODEL_FORMAT: GUID = GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3);
pub(super) const APP_USER_MODEL_ID: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_USER_MODEL_FORMAT,
    pid: 5,
};
const RELAUNCH_COMMAND: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_USER_MODEL_FORMAT,
    pid: 2,
};
const RELAUNCH_ICON: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_USER_MODEL_FORMAT,
    pid: 3,
};
const RELAUNCH_DISPLAY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_USER_MODEL_FORMAT,
    pid: 4,
};
const PREVENT_PINNING: PROPERTYKEY = PROPERTYKEY {
    fmtid: APP_USER_MODEL_FORMAT,
    pid: 9,
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct RelaunchApplication {
    target: String,
    arguments: Option<String>,
}

pub(crate) fn window_application_identity_in_apartment(
    window: WindowId,
) -> Option<WindowApplicationFactsObservation> {
    let window = window_handle(window)?;

    let properties: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(window) }.ok()?;

    // This runs on the tracker worker. Resolving the executable is required to find the
    // complete unquoted target instead of treating the first whitespace-delimited token
    // as an executable.
    let relaunch = match observed_string_property(&properties, &RELAUNCH_COMMAND) {
        ObservedProperty::Unavailable => ObservedProperty::Unavailable,
        ObservedProperty::Value(command) => ObservedProperty::Value(
            command
                .as_deref()
                .and_then(relaunch_application)
                .and_then(|launch| {
                    LaunchSpec::new(&launch.target, launch.arguments.as_deref())
                }),
        ),
    };
    Some(WindowApplicationFactsObservation {
        window_app_user_model_id: observed_string_property(&properties, &APP_USER_MODEL_ID),
        relaunch,
        display_name: observed_string_property(&properties, &RELAUNCH_DISPLAY_NAME),
        icon_resource: observed_string_property(&properties, &RELAUNCH_ICON),
        prevent_pinning: observed_bool_property(&properties, &PREVENT_PINNING),
    })
}

pub(crate) fn shortcut_application_id(path: &Path) -> Option<String> {
    let _apartment = ComApartment::enter()?;
    let shortcut: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
    let persist: IPersistFile = shortcut.cast().ok()?;
    let path = wide_null(path.as_os_str());
    unsafe { persist.Load(PCWSTR(path.as_ptr()), STGM_READ) }.ok()?;
    let properties: IPropertyStore = shortcut.cast().ok()?;

    match observed_string_property(&properties, &APP_USER_MODEL_ID) {
        ObservedProperty::Value(value) => value,
        ObservedProperty::Unavailable => None,
    }
}

fn relaunch_application(command: &str) -> Option<RelaunchApplication> {
    parse_relaunch_application(command, |candidate| {
        crate::applications::launch::resolve_executable(candidate).is_some()
            || candidate.starts_with("shell:")
    })
}

fn parse_relaunch_application(
    command: &str,
    is_launchable: impl Fn(&str) -> bool,
) -> Option<RelaunchApplication> {
    let values = crate::applications::launch::command_line_arguments(command);
    if values.is_empty() {
        return None;
    }
    let target_length =
        (1..=values.len()).find(|length| is_launchable(&values[..*length].join(" ")))?;
    let target = values[..target_length].join(" ");
    let parameters = &values[target_length..];

    Some(RelaunchApplication {
        target,
        arguments: (!parameters.is_empty()).then(|| {
            parameters
                .iter()
                .map(|argument| quote_argument(argument))
                .collect::<Vec<_>>()
                .join(" ")
        }),
    })
}

fn observed_string_property(
    properties: &IPropertyStore,
    key: &PROPERTYKEY,
) -> ObservedProperty<Option<String>> {
    let Ok(value) = (unsafe { properties.GetValue(key) }) else {
        return ObservedProperty::Unavailable;
    };
    if value.is_empty() || value.vt() == VT_NULL {
        return ObservedProperty::Value(None);
    }
    let Ok(value) = BSTR::try_from(&value) else {
        return ObservedProperty::Unavailable;
    };
    let value = value.to_string();
    let value = value.trim();

    ObservedProperty::Value((!value.is_empty()).then(|| value.to_owned()))
}

fn observed_bool_property(
    properties: &IPropertyStore,
    key: &PROPERTYKEY,
) -> ObservedProperty<bool> {
    let Ok(value) = (unsafe { properties.GetValue(key) }) else {
        return ObservedProperty::Unavailable;
    };
    if value.is_empty() || value.vt() == VT_NULL {
        return ObservedProperty::Value(false);
    }
    match bool::try_from(&value) {
        Ok(value) => ObservedProperty::Value(value),
        Err(_) => ObservedProperty::Unavailable,
    }
}

fn window_handle(window: WindowId) -> Option<HWND> {
    let address = usize::try_from(window.get()).ok()?;
    if address == 0 {
        return None;
    }

    let window = HWND(std::ptr::with_exposed_provenance_mut::<c_void>(address));
    unsafe { IsWindow(Some(window)) }
        .as_bool()
        .then_some(window)
}

fn wide_null(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn quote_argument(value: &str) -> String {
    if !value.is_empty()
        && !value
            .chars()
            .any(|character| character.is_whitespace() || character == '"')
    {
        return value.to_owned();
    }

    let mut quoted = String::from("\"");
    let mut backslashes = 0;
    for character in value.chars() {
        match character {
            '\\' => backslashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                quoted.push_str(&"\\".repeat(backslashes));
                quoted.push(character);
                backslashes = 0;
            }
        }
    }
    quoted.push_str(&"\\".repeat(backslashes * 2));
    quoted.push('"');
    quoted
}
