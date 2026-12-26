use serde_json::{Map, Value};

use super::codec::SettingsDecodeError;

pub(super) fn decode_compatible_value(source: &str) -> Result<Value, SettingsDecodeError> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let compatible_json = strip_json_comments_and_trailing_commas(source);
    let mut value: Value = serde_json::from_str(&compatible_json)?;
    if let Some(object) = value.as_object_mut() {
        object.retain(|key, _| {
            !RETIRED_PROPERTIES
                .iter()
                .any(|name| name.eq_ignore_ascii_case(key))
        });
        canonicalize_properties(object, PROPERTY_NAMES)?;
        for property in COLLECTION_PROPERTIES {
            if object.get(*property).is_some_and(Value::is_null) {
                object.insert((*property).to_owned(), Value::Array(Vec::new()));
            }
        }
        normalize_entries(object, "pinnedApps", PINNED_APP_PROPERTIES)?;
        normalize_entries(object, "applicationIconOverrides", ICON_OVERRIDE_PROPERTIES)?;
    }
    repair_legacy_null_strings(&mut value);
    normalize_signed_integer_fields(&mut value)?;
    Ok(value)
}

fn canonicalize_properties(
    object: &mut Map<String, Value>,
    properties: &[&str],
) -> Result<(), SettingsDecodeError> {
    for (name, value) in std::mem::take(object) {
        let canonical = properties
            .iter()
            .find(|property| property.eq_ignore_ascii_case(&name));
        let name = canonical.map_or(name, |property| (*property).to_owned());
        if object.insert(name.clone(), value).is_some() {
            return Err(SettingsDecodeError(format!("duplicate property `{name}`")));
        }
    }
    Ok(())
}

fn normalize_entries(
    object: &mut Map<String, Value>,
    collection: &str,
    properties: &[&str],
) -> Result<(), SettingsDecodeError> {
    if let Some(entries) = object.get_mut(collection).and_then(Value::as_array_mut) {
        for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
            canonicalize_properties(entry, properties)?;
            if entry.get("matchExecutables").is_some_and(Value::is_null) {
                entry.insert("matchExecutables".to_owned(), Value::Array(Vec::new()));
            }
        }
    }
    Ok(())
}

fn strip_json_comments_and_trailing_commas(source: &str) -> String {
    let mut bytes = source.as_bytes().to_vec();
    strip_comments(&mut bytes);
    strip_trailing_commas(&mut bytes);

    String::from_utf8(bytes).expect("replacing ASCII JSON syntax preserves UTF-8")
}

fn strip_comments(bytes: &mut [u8]) {
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;

    while index < bytes.len() {
        if in_string {
            match bytes[index] {
                b'\\' if !escaped => escaped = true,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            index += 1;
            continue;
        }

        match bytes[index] {
            b'"' => {
                in_string = true;
                index += 1;
            }
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index = erase_line_comment(bytes, index);
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = erase_block_comment(bytes, index);
            }
            _ => index += 1,
        }
    }
}

fn erase_line_comment(bytes: &mut [u8], mut index: usize) -> usize {
    while index < bytes.len() && !matches!(bytes[index], b'\r' | b'\n') {
        bytes[index] = b' ';
        index += 1;
    }

    index
}

fn erase_block_comment(bytes: &mut [u8], mut index: usize) -> usize {
    bytes[index] = b' ';
    bytes[index + 1] = b' ';
    index += 2;

    while index < bytes.len() {
        if bytes[index] == b'*' && bytes.get(index + 1) == Some(&b'/') {
            bytes[index] = b' ';
            bytes[index + 1] = b' ';
            return index + 2;
        }
        if !matches!(bytes[index], b'\r' | b'\n') {
            bytes[index] = b' ';
        }
        index += 1;
    }

    index
}

fn strip_trailing_commas(bytes: &mut [u8]) {
    let mut in_string = false;
    let mut escaped = false;

    for index in 0..bytes.len() {
        if in_string {
            match bytes[index] {
                b'\\' if !escaped => escaped = true,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
        } else if bytes[index] == b'"' {
            in_string = true;
        } else if bytes[index] == b',' {
            let next = bytes[index + 1..]
                .iter()
                .copied()
                .find(|byte| !byte.is_ascii_whitespace());
            if matches!(next, Some(b'}' | b']')) {
                bytes[index] = b' ';
            }
        }
    }
}

fn repair_legacy_null_strings(value: &mut Value) {
    let Some(object) = value.as_object_mut() else {
        return;
    };

    replace_null_string(object, "backgroundColor", "#11141A");
    replace_null_string(object, "accentColor", "#F5A5A5");
    replace_null_string(object, "foregroundColor", "#F7F8FB");

    if let Some(pinned_apps) = object.get_mut("pinnedApps").and_then(Value::as_array_mut) {
        for app in pinned_apps.iter_mut().filter_map(Value::as_object_mut) {
            for property in ["id", "name", "launchTarget"] {
                replace_null_string(app, property, "");
            }
        }
    }
    if let Some(overrides) = object
        .get_mut("applicationIconOverrides")
        .and_then(Value::as_array_mut)
    {
        for override_ in overrides.iter_mut().filter_map(Value::as_object_mut) {
            for property in ["id", "imagePath"] {
                replace_null_string(override_, property, "");
            }
        }
    }
}

fn replace_null_string(object: &mut Map<String, Value>, property: &str, replacement: &str) {
    if object.get(property).is_some_and(Value::is_null) {
        object.insert(property.to_owned(), Value::String(replacement.to_owned()));
    }
}

fn normalize_signed_integer_fields(value: &mut Value) -> Result<(), SettingsDecodeError> {
    let Some(object) = value.as_object_mut() else {
        return Ok(());
    };

    for &(property, minimum, maximum) in INTEGER_BOUNDS {
        let Some(number) = object.get(property).and_then(Value::as_number) else {
            continue;
        };
        if number.is_f64() {
            continue;
        }

        let Some(integer) = number.as_i64() else {
            return Err(integer_range_error(property));
        };
        if integer < i64::from(i32::MIN) || integer > i64::from(i32::MAX) {
            return Err(integer_range_error(property));
        }

        object.insert(
            property.to_owned(),
            Value::from(integer.clamp(minimum, maximum)),
        );
    }

    Ok(())
}

fn integer_range_error(property: &str) -> SettingsDecodeError {
    SettingsDecodeError(format!(
        "property `{property}` is outside the .NET Int32 range"
    ))
}

const RETIRED_PROPERTIES: &[&str] = &[
    "startWithWindows",
    "replaceWindowsTaskbar",
    "exclusiveTaskbarReplacement",
    "notificationBadgeStyle",
    "notificationDisabledApps",
];

const COLLECTION_PROPERTIES: &[&str] = &[
    "hiddenExecutables",
    "itemOrder",
    "pinnedApps",
    "applicationIconOverrides",
];

const INTEGER_BOUNDS: &[(&str, i64, i64)] = &[
    ("iconSize", 24, 72),
    ("itemSpacing", 2, 24),
    ("horizontalPadding", 4, 48),
    ("verticalPadding", 4, 32),
    ("bottomOffset", 0, 96),
    ("screenEdgeInset", 0, 96),
    ("cornerRadius", 0, 48),
    ("tileGap", 0, 32),
    ("tileMargin", 0, 32),
    ("appearanceVersion", 0, 2_147_483_647),
    ("searchResultLimit", 1, 8),
];

const PROPERTY_NAMES: &[&str] = &[
    "schemaVersion",
    "iconSize",
    "itemSpacing",
    "horizontalPadding",
    "verticalPadding",
    "bottomOffset",
    "screenEdgeInset",
    "cornerRadius",
    "appearanceVersion",
    "onboardingVersion",
    "backgroundOpacity",
    "useAcrylic",
    "backgroundColor",
    "accentColor",
    "foregroundColor",
    "interfaceFont",
    "mascotImagePath",
    "showAppDock",
    "showUnpinnedRunningApps",
    "showRunningIndicators",
    "showOtherDisplayIndicators",
    "showAppBadges",
    "showOnAllMonitors",
    "showDesktopButton",
    "showSystemStatus",
    "dockZone",
    "systemStatusZone",
    "showVolumeStatus",
    "showHdrStatus",
    "showNetworkStatus",
    "showBackgroundAppsStatus",
    "showDateTimeStatus",
    "showDateInStatus",
    "use24HourTime",
    "showMediaControls",
    "showMediaMetadata",
    "mediaZone",
    "updateChannel",
    "hideWhenFullscreen",
    "autoHideDock",
    "searchEnabled",
    "searchOpenWithWindowsKey",
    "altTabEnabled",
    "tilingEnabled",
    "tileGap",
    "tileMargin",
    "windowPickerStyle",
    "searchResultLimit",
    "applicationNameOverrides",
    "applicationIconOverrides",
    "hiddenExecutables",
    "itemOrder",
    "pinnedApps",
];

const PINNED_APP_PROPERTIES: &[&str] = &[
    "id",
    "name",
    "launchTarget",
    "arguments",
    "iconSource",
    "appUserModelId",
    "matchExecutables",
];

const ICON_OVERRIDE_PROPERTIES: &[&str] =
    &["id", "imagePath", "appUserModelId", "matchExecutables"];
