use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use lotus_core::search::ApplicationEntry;
use lotus_windows::activation::{
    ActivationError, LaunchTicket, launch_target, take_launch_completions,
};

use super::modules::ModuleHost;

thread_local! {
    // Native admission bounds all outstanding tickets, including completions.
    static SEARCH_LAUNCHES: RefCell<HashMap<LaunchTicket, ApplicationEntry>> =
        RefCell::new(HashMap::new());
}

pub(super) fn launch_search(entry: ApplicationEntry) -> Result<(), ActivationError> {
    let ticket = launch_target(&entry.launch_target, entry.invocation_arguments())?;
    SEARCH_LAUNCHES.with(|pending| pending.borrow_mut().insert(ticket, entry));
    Ok(())
}

pub(super) fn poll(auxiliary: &mut ModuleHost) {
    for completion in take_launch_completions() {
        let entry =
            SEARCH_LAUNCHES.with(|pending| pending.borrow_mut().remove(&completion.ticket));
        match completion.result {
            Ok(()) => {
                if let Some(entry) = entry {
                    auxiliary.record_successful_launcher_launch(&entry);
                }
            }
            Err(error) => {
                lotus_windows::diagnostics::record_error("activation.shell_launch", &error);
                let target = entry
                    .as_ref()
                    .map_or("that application or link", |app| app.name.as_str());
                report_failure(target, &error);
            }
        }
    }
}

// A Windows failure dialog runs a nested message loop. Keep it off the dock
// thread and never make the user dismiss a stack of identical failures.
pub(super) fn report_failure(target: &str, error: &ActivationError) {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::Relaxed) {
        return;
    }
    let message = format!("Lotus could not open {target}.\n\n{error}");
    if std::thread::Builder::new()
        .name("lotus-launch-error".into())
        .spawn(move || {
            lotus_windows::dialog::show_unowned_error("Lotus", &message);
            OPEN.store(false, Ordering::Relaxed);
        })
        .is_err()
    {
        OPEN.store(false, Ordering::Relaxed);
    }
}
