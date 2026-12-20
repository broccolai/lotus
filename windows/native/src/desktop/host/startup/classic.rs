//! Only registrations supply commands. `StartupApproved` can veto a registration,
//! but cannot create one, even if it names a known executable.
use std::collections::HashSet;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::System::Registry::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};
use windows::Win32::UI::Shell::{FOLDERID_CommonStartup, FOLDERID_Startup};
use windows::core::HRESULT;
use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE, Type, Value};

use crate::applications::launch::expand_environment_variables;
use crate::diagnostics::record_diagnostic;
use crate::system::folders::known_folder;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const POLICY_RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer\Run";
const APPROVED: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

pub(super) struct Command {
    pub target: String,
    pub arguments: Option<String>,
}

impl Command {
    pub fn is_bare_alias(&self, root: &Path) -> bool {
        self.arguments.is_none()
            && Path::new(&self.path_key())
                .parent()
                .and_then(Path::parent)
                .is_some_and(|dir| dir == Path::new(&root.to_string_lossy().to_lowercase()))
    }

    pub fn path_key(&self) -> String {
        self.target.replace('/', r"\").to_lowercase()
    }
}

#[derive(Default)]
struct Selection {
    items: Vec<Command>,
    seen: HashSet<(String, Option<String>)>,
    disabled: usize,
    unknown: usize,
    excluded: usize,
    duplicates: usize,
    unavailable: usize,
}

impl Selection {
    fn consider(&mut self, approval: Approval, command: impl FnOnce() -> Option<Command>) {
        match approval {
            Approval::Disabled => self.disabled += 1,
            Approval::Unknown => self.unknown += 1,
            Approval::Allowed => {
                let Some(command) = command() else {
                    self.excluded += 1;
                    return;
                };

                let path = command.path_key();
                if self.seen.insert((path, command.arguments.clone())) {
                    self.items.push(command);
                } else {
                    self.duplicates += 1;
                }
            }
        }
    }
}

pub(super) fn collect(policy: &super::logon::RunPolicy) -> Vec<Command> {
    let started = std::time::Instant::now();
    let mut selection = Selection::default();
    // Explorer enumerates policy before ordinary Run within each hive.
    // Policy rows have no StartupApproved namespace. Never borrow a veto or
    // an approval from a same-named ordinary app. Keep Lotus's Run vetoes.
    let mut policy_selected = 0;
    for (allowed, root, view, group) in [
        (policy.machine, LOCAL_MACHINE, KEY_WOW64_64KEY, None),
        (policy.machine, LOCAL_MACHINE, KEY_WOW64_64KEY, Some("Run")),
        (policy.user, CURRENT_USER, KEY_WOW64_64KEY, None),
        (policy.user, CURRENT_USER, KEY_WOW64_64KEY, Some("Run")),
        (
            policy.machine,
            LOCAL_MACHINE,
            KEY_WOW64_32KEY,
            Some("Run32"),
        ),
    ] {
        if !allowed {
            continue;
        }
        let before = selection.items.len();
        let path = if group.is_some() {
            RUN
        } else {
            POLICY_RUN
        };
        let key = match root.options().read().access(view.0).open(path) {
            Ok(key) => key,
            Err(error) => {
                selection.unavailable += usize::from(!missing(error.code()));
                continue;
            }
        };
        let Ok(values) = key.values() else {
            selection.unavailable += 1;
            continue;
        };
        for (name, value) in values {
            if !super::active() {
                return Vec::new();
            }
            if name.eq_ignore_ascii_case("Lotus") {
                continue;
            }
            let state =
                group.map_or(Approval::Allowed, |group| approval(root, group, &name));
            selection.consider(state, || {
                if !value.len().is_multiple_of(2) {
                    return None;
                }
                let command = String::try_from(value).ok()?;
                let expanded = expand_environment_variables(&command)?;
                parse(&expanded, Path::is_file)
            });
        }
        if group.is_none() {
            policy_selected += selection.items.len() - before;
        }
    }

    let run = selection.items.len();
    let invalid_command = selection.excluded;
    for (root, folder) in [
        (LOCAL_MACHINE, FOLDERID_CommonStartup),
        (CURRENT_USER, FOLDERID_Startup),
    ] {
        let Some(entries) =
            known_folder(&folder).and_then(|dir| std::fs::read_dir(dir).ok())
        else {
            selection.unavailable += 1;
            continue;
        };
        for entry in entries {
            if !super::active() {
                return Vec::new();
            }
            let Ok(entry) = entry else {
                selection.unavailable += 1;
                continue;
            };
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                selection.excluded += 1;
                continue;
            };
            selection
                .consider(approval(root, "StartupFolder", name), || folder_item(&path));
        }
    }

    let folder = selection.items.len() - run;
    let skipped_folder_item = selection.excluded - invalid_command;
    record_diagnostic(
        "desktop.startup.selection",
        &format!(
            "selected={} disabled={} unknown={} excluded={} duplicates={} unavailable={} run={run} policy={policy_selected} folder={folder} invalid_command={invalid_command} skipped_folder_item={skipped_folder_item} discovery_ms={}",
            selection.items.len(),
            selection.disabled,
            selection.unknown,
            selection.excluded,
            selection.duplicates,
            selection.unavailable,
            started.elapsed().as_millis()
        ),
    );
    selection.items
}

fn folder_item(path: &Path) -> Option<Command> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let extension = name.rsplit_once('.')?.1;
    if !matches!(extension, "lnk" | "exe")
        || matches!(name.as_str(), "lotus.lnk" | "lotus.exe" | "lotus-shell.exe")
        || !path.is_file()
    {
        return None;
    }
    Some(Command {
        target: path.to_str()?.to_owned(),
        arguments: None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Approval {
    Allowed,
    Disabled,
    Unknown,
}

fn missing(code: HRESULT) -> bool {
    code == ERROR_FILE_NOT_FOUND.to_hresult() || code == ERROR_PATH_NOT_FOUND.to_hresult()
}

fn approval(root: &Key, group: &str, name: &str) -> Approval {
    // Machine Run32 uses the native Run32 approval group, not redirected Run.
    let path = format!(r"{APPROVED}\{group}");
    let read = |key: &Key| {
        decode(
            key.options()
                .read()
                .access(KEY_WOW64_64KEY.0)
                .open(&path)
                .and_then(|approval| approval.get_value(name)),
        )
    };
    let user = read(CURRENT_USER);
    if user == Approval::Allowed && root.as_raw() == LOCAL_MACHINE.as_raw() {
        read(LOCAL_MACHINE)
    } else {
        user
    }
}

fn decode(value: windows_registry::Result<Value>) -> Approval {
    // Only absence is permissive. This private format has a DWORD state
    // followed by a FILETIME. A truncated record or a read error is not consent.
    match value {
        Err(error) if missing(error.code()) => Approval::Allowed,
        Ok(value) if value.ty() == Type::Bytes && value.len() == 12 => match value[..4] {
            [2 | 6, 0, 0, 0] => Approval::Allowed,
            [3 | 7, 0, 0, 0] => Approval::Disabled,
            _ => Approval::Unknown,
        },
        _ => Approval::Unknown,
    }
}

pub(super) fn parse(expanded: &str, is_file: impl Fn(&Path) -> bool) -> Option<Command> {
    const SEPARATOR: [char; 2] = [' ', '\t'];
    let text = expanded.trim_start_matches(SEPARATOR);
    let quoted = text.starts_with('"');
    let (path, tail) = if let Some(rest) = text.strip_prefix('"') {
        rest.split_once('"')?
    } else {
        let end = text
            .to_ascii_lowercase()
            .match_indices(".exe")
            .map(|(i, _)| i + 4)
            .find(|&end| text[end..].is_empty() || text[end..].starts_with(SEPARATOR))?;
        text.split_at(end)
    };
    let file = Path::new(path);
    if !file.is_absolute()
        || path.as_bytes().get(1) != Some(&b':')
        || path[2..].contains([':', '"'])
        || text.contains(['\0', '\r', '\n'])
        || (!tail.is_empty() && !tail.starts_with(SEPARATOR))
        || !path.to_ascii_lowercase().ends_with(".exe")
        || file.file_name()?.eq_ignore_ascii_case("lotus.exe")
        || file.file_name()?.eq_ignore_ascii_case("lotus-shell.exe")
        || !is_file(file)
    {
        return None;
    }

    // Do not choose between a long unquoted path and an existing shorter
    // executable. Never launch a probed prefix in place of the registration.
    if !quoted {
        for (end, _) in path.match_indices(SEPARATOR) {
            if is_file(Path::new(&format!("{}.exe", &path[..end]))) {
                return None;
            }
        }
        // A second existing path can itself include the first ".exe" token.
        for (offset, _) in tail.to_ascii_lowercase().match_indices(".exe") {
            let end = path.len() + offset + 4;
            if text[path.len()..end].contains([':', '"']) {
                break;
            }
            if (text[end..].is_empty() || text[end..].starts_with(SEPARATOR))
                && is_file(Path::new(&text[..end]))
            {
                return None;
            }
        }
    }

    let args = tail.trim_start_matches(SEPARATOR);
    Some(Command {
        target: path.to_owned(),
        arguments: (!args.is_empty()).then(|| args.to_owned()),
    })
}
