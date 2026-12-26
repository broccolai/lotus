use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use lotus_core::application::ApplicationEntry;
use lotus_windows::applications::activation::{
    ActivationError, LaunchTicket, launch_target, take_launch_completions,
};
use lotus_windows::desktop::SystemCommand;
use lotus_windows::system::dialog::show_unowned_error;

use crate::ShellRuntime;

enum LaunchOrigin {
    Search(ApplicationEntry, String),
    System(&'static str),
}

thread_local! {
    // Native admission bounds all outstanding tickets, including completions.
    static PENDING: RefCell<HashMap<LaunchTicket, LaunchOrigin>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn launch_search(entry: ApplicationEntry, query: String) {
    let ticket = match launch_target(&entry.launch_target, entry.invocation_arguments()) {
        Ok(ticket) => ticket,
        Err(error) => {
            report_failure(&format!("open {}", entry.name), &error);
            return;
        }
    };
    PENDING.with(|pending| {
        pending
            .borrow_mut()
            .insert(ticket, LaunchOrigin::Search(entry, query))
    });
}

pub(crate) fn launch_system(
    command: SystemCommand,
    operation: &'static str,
) -> Result<(), ActivationError> {
    let ticket = command.launch()?;
    PENDING.with(|pending| {
        // Identical requests share a ticket. Preserve Search usage attribution.
        pending
            .borrow_mut()
            .entry(ticket)
            .or_insert(LaunchOrigin::System(operation));
    });
    Ok(())
}

pub(crate) fn poll(shell: &mut ShellRuntime) {
    for completion in take_launch_completions() {
        let origin =
            PENDING.with(|pending| pending.borrow_mut().remove(&completion.ticket));
        match completion.result {
            Ok(()) => {
                if let Some(LaunchOrigin::Search(entry, query)) = origin {
                    shell.record_successful_launcher_launch(&entry, &query);
                }
            }
            Err(error) => {
                lotus_windows::diagnostics::record_error("activation.shell_launch", &error);
                match origin {
                    Some(LaunchOrigin::Search(entry, _)) => {
                        report_failure(&format!("open {}", entry.name), &error);
                    }
                    Some(LaunchOrigin::System(operation)) => {
                        report_failure(operation, &error);
                    }
                    None => report_failure("open that application or link", &error),
                }
            }
        }
    }
}

// A Windows failure dialog runs a nested message loop. Keep it off the dock
// thread and never make the user dismiss a stack of identical failures.
pub(crate) fn report_failure(operation: &str, error: &ActivationError) {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::Relaxed) {
        return;
    }
    let message = format!("Lotus could not {operation}.\n\n{error}");
    if std::thread::Builder::new()
        .name("lotus-launch-error".into())
        .spawn(move || {
            show_unowned_error("Lotus", &message);
            OPEN.store(false, Ordering::Relaxed);
        })
        .is_err()
    {
        OPEN.store(false, Ordering::Relaxed);
    }
}
