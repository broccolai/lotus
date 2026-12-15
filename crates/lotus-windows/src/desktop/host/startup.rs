//! The Windows Pro Custom User Interface policy skips Explorer's startup pass.
//! Read Windows' existing selections once. Never maintain a second preference list.
use std::collections::HashSet;
use std::path::Path;

use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};

use crate::activation::launch_target;
use crate::launch::expand_environment_variables;
use crate::search_catalog::known_folder;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

pub fn launch_startup_apps() {
    // Keep file and registry reads off the supervisor's watchdog thread.
    if let Err(error) = std::thread::Builder::new()
        .name("lotus-startup".into())
        .spawn(|| {
            for (target, args) in collect() {
                if super::ending_session() || super::desktop_present() || !super::running()
                {
                    break;
                }
                if launch_target(&target, args.as_deref()).is_err() {
                    crate::diagnostics::record_message(
                        "desktop.startup",
                        "Could not queue a Windows startup item",
                    );
                }
            }
        })
    {
        crate::diagnostics::record_error("desktop.startup", &error);
    }
}

fn collect() -> Vec<(String, Option<String>)> {
    let mut items = Vec::new();
    for (root, path, group) in [
        (LOCAL_MACHINE, RUN, "Run"),
        (
            LOCAL_MACHINE,
            r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            "Run32",
        ),
        (CURRENT_USER, RUN, "Run"),
    ] {
        let Ok(key) = root.open(path) else {
            continue;
        };
        let Ok(values) = key.values() else {
            continue;
        };
        for (name, value) in values {
            if name.eq_ignore_ascii_case("Lotus") || !enabled(root, group, &name) {
                continue;
            }
            let Ok(command) = String::try_from(value) else {
                continue;
            };
            if let Some(item) = parse(&command) {
                items.push(item);
            }
        }
    }
    for (root, folder) in [
        (CURRENT_USER, FOLDERID_Startup),
        (LOCAL_MACHINE, FOLDERID_CommonStartup),
    ] {
        let Some(dir) = known_folder(&folder) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for file in entries.flatten() {
            let path = file.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !(name.to_ascii_lowercase().ends_with(".lnk")
                || name.to_ascii_lowercase().ends_with(".exe"))
                || name.eq_ignore_ascii_case("Lotus.lnk")
                || name.eq_ignore_ascii_case("lotus.exe")
                || !enabled(root, "StartupFolder", name)
                || !path.is_file()
            {
                continue;
            }
            if let Some(target) = path.to_str() {
                items.push((target.to_owned(), None));
            }
        }
    }
    let mut seen = HashSet::new();
    items.retain(|(path, args)| seen.insert((path.to_lowercase(), args.clone())));
    items
}

fn enabled(root: &Key, group: &str, name: &str) -> bool {
    // StartupApproved is a Windows implementation detail. Missing entries
    // are ordinary startup registrations. Skip unfamiliar explicit states.
    let path = format!(r"{APPROVED}\{group}");
    [CURRENT_USER, root].into_iter().all(|key| {
        let Ok(approval) = key.open(&path) else {
            return true;
        };
        let Ok(value) = approval.get_value(name) else {
            return true;
        };
        matches!(value.first(), Some(2 | 6))
    })
}

fn parse(command: &str) -> Option<(String, Option<String>)> {
    let expanded = expand_environment_variables(command)?;
    let text = expanded.trim();
    let (path, tail) = if let Some(rest) = text.strip_prefix('"') {
        rest.split_once('"')?
    } else {
        let end = text
            .to_ascii_lowercase()
            .match_indices(".exe")
            .map(|(i, _)| i + 4)
            .find(|&end| {
                text[end..].is_empty() || text[end..].starts_with(char::is_whitespace)
            })?;
        text.split_at(end)
    };
    let file = Path::new(path);
    if !file.is_absolute()
        || path.starts_with(r"\\")
        || !path.to_ascii_lowercase().ends_with(".exe")
        || file.file_name()?.eq_ignore_ascii_case("lotus.exe")
        || !file.is_file()
    {
        return None;
    }
    let args = tail.trim();
    Some((path.to_owned(), (!args.is_empty()).then(|| args.to_owned())))
}
