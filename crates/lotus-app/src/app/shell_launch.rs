use std::cell::RefCell;
use std::collections::HashMap;

use lotus_core::search::ApplicationEntry;
use lotus_windows::WindowHandle;
use lotus_windows::activation::{
    ActivationError, LaunchTicket, launch_target, take_launch_completions,
};
use lotus_windows::dialog::show_error;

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

pub(super) fn poll(owner: WindowHandle, auxiliary: &mut ModuleHost) {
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
                show_error(
                    owner,
                    "Lotus",
                    &format!("Lotus could not open that application or link.\n\n{error}"),
                );
            }
        }
    }
}
