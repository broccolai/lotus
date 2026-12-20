//! Current-user one-shot commands only. Keep deferred-delete, Safe Mode
//! and machine servicing registrations for Windows. Never issue elevation.
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use windows::Win32::System::Registry::{KEY_QUERY_VALUE, KEY_SET_VALUE};
use windows::Win32::UI::Shell::{REST_NOCURRENTUSERRUNONCE, SHRestricted};
use windows_registry::{CURRENT_USER, Transaction, Type, Value};

use super::classic;
use crate::applications::launch::expand_environment_variables;
use crate::diagnostics::record_diagnostic;

const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RESTART: &str = "Application Restart #";

pub(super) struct Entry {
    name: String,
    value: Value,
    command: classic::Command,
}

impl Entry {
    pub(super) fn is_restart(&self) -> bool {
        self.name.starts_with(RESTART)
    }

    // Compare and consume in one transaction. A second owner, changed value,
    // denied access or missing transaction support leaves dispatch to Windows.
    fn consume(&self) -> windows_registry::Result<bool> {
        let transaction = Transaction::new()?;
        let key = CURRENT_USER
            .options()
            .access((KEY_QUERY_VALUE | KEY_SET_VALUE).0)
            .transaction(&transaction)
            .open(RUN_ONCE)?;
        if key.get_value(&self.name)? != self.value {
            return Ok(false);
        }
        key.remove_value(&self.name)?;
        drop(key);
        transaction.commit()?;
        Ok(true)
    }
}

fn eligible(name: &str, value: &Value) -> Option<classic::Command> {
    if name.is_empty() || name.starts_with(['!', '*']) || !value.len().is_multiple_of(2) {
        return None;
    }
    let text = String::try_from(value.clone()).ok()?;
    if text.encode_utf16().count() > 260 || text.contains('\0') {
        return None;
    }
    let expanded = if value.ty() == Type::ExpandString {
        expand_environment_variables(&text)?
    } else {
        text
    };
    classic::parse(&expanded, Path::is_file)
}

pub(super) fn collect() -> Vec<Entry> {
    if unsafe { SHRestricted(REST_NOCURRENTUSERRUNONCE) } != 0
        || !matches!(super::logon::elevated(), Ok(false))
    {
        return Vec::new();
    }
    let Ok(key) = CURRENT_USER.open(RUN_ONCE) else {
        return Vec::new();
    };
    let Ok(values) = key.values() else {
        return Vec::new();
    };
    values
        .take_while(|_| super::active())
        .filter_map(|(name, value)| {
            let command = eligible(&name, &value)?;
            Some(Entry {
                name,
                value,
                command,
            })
        })
        .collect()
}

pub(super) fn deliver(entries: Vec<Entry>, group: &str) {
    let selected = entries.len();
    if selected == 0 {
        return;
    }
    let mut accepted = 0;
    let mut failed = 0;
    for entry in entries {
        if !super::active() {
            break;
        }
        let mut process = Command::new(&entry.command.target);
        if let Some(arguments) = &entry.command.arguments {
            process.raw_arg(arguments);
        }
        // Ordinary RunOnce is consumed before launch, including launch failure.
        // Use an explicit executable so no shell verb can request elevation.
        if matches!(entry.consume(), Ok(true)) {
            if process.spawn().is_ok() {
                accepted += 1;
            } else {
                failed += 1;
            }
        }
    }
    let skipped = selected - accepted - failed;
    record_diagnostic(
        "desktop.startup.once",
        &format!(
            "group={group} selected={selected} accepted={accepted} failed={failed} skipped={skipped}"
        ),
    );
}
