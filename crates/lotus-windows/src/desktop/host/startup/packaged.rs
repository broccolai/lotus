//! Use the sign-in contract so Windows supplies `StartupTask` activation data.
//! An unavailable service permits alias fallback only before dispatch begins.
mod abi;

use std::collections::HashSet;
use std::time::{Duration, Instant};

use windows::Win32::System::WinRT::{
    RO_INIT_MULTITHREADED, RoActivateInstance, RoGetActivationFactory, RoInitialize,
    RoUninitialize,
};
use windows::core::{HSTRING, Interface};

use self::abi::{Activator, AsyncInfo, Statics, Task, View};
use crate::diagnostics::record_diagnostic;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STATICS: &str = "Windows.ApplicationModel.Internal.StartupTaskInternal";
const ACTIVATOR: &str = "Windows.ApplicationModel.Internal.StartupTaskActivator";
const LOG: &str = "desktop.startup.packaged";

fn verify() -> Result<()> {
    const DLL: &str = "Windows.ApplicationModel.dll";
    let path = super::super::windows_directory()?
        .join("System32")
        .join(DLL);
    for class in [STATICS, ACTIVATOR] {
        let key = windows_registry::LOCAL_MACHINE.open(format!(
            r"SOFTWARE\Microsoft\WindowsRuntime\ActivatableClassId\{class}"
        ))?;
        if key.get_u32("ActivationType")? != 0
            || !key
                .get_string("DllPath")?
                .eq_ignore_ascii_case(&path.to_string_lossy())
        {
            return Err("unexpected startup class registration".into());
        }
    }
    super::super::verified::verify(
        &[],
        DLL,
        [
            0xac, 0xe0, 0x91, 0xb1, 0x2e, 0xe2, 0xd3, 0x65, 0x14, 0xea, 0x89, 0xe2, 0xd0,
            0x3e, 0x15, 0xb4, 0x49, 0xfb, 0x98, 0x7f, 0xda, 0xe1, 0x59, 0x90, 0x2a, 0x14,
            0x9c, 0x83, 0x11, 0x7c, 0x8a, 0x9e,
        ],
    )
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(super) fn run(classic: &[(String, Option<String>)]) -> Result<()> {
    verify()?;
    // All references stay on this worker and drop before RoUninitialize.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let _apartment = Apartment;
    let view = enabled_tasks()?;
    let mut size = 0;
    unsafe { (view.vtable().size)(view.as_raw(), &raw mut size).ok()? };
    if size == 0 || !super::active() {
        return Ok(());
    }

    let instance = unsafe { RoActivateInstance(&HSTRING::from(ACTIVATOR))? };
    let activator = instance.cast::<Activator>()?;
    dispatch(&view, size, &activator, classic);
    Ok(())
}

fn enabled_tasks() -> Result<View> {
    let factory: Statics = unsafe { RoGetActivationFactory(&HSTRING::from(STATICS))? };
    let mut operation = None;
    unsafe { (factory.vtable().enabled)(factory.as_raw(), &raw mut operation).ok()? };
    let operation = operation.ok_or("missing startup operation")?;
    let info = operation.cast::<AsyncInfo>()?;
    let start = Instant::now();
    loop {
        let mut status = 0;
        unsafe { (info.vtable().status)(info.as_raw(), &raw mut status).ok()? };
        if status != 0 {
            break;
        }
        if start.elapsed() >= Duration::from_secs(5) || !super::active() {
            return Err("startup enumeration interrupted".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let mut view = None;
    unsafe { (operation.vtable().results)(operation.as_raw(), &raw mut view).ok()? };
    view.ok_or_else(|| "missing startup task list".into())
}

// Once Windows has accepted a request, even a subsequent HRESULT failure
// cannot prove the app did not start. Never replay this batch via aliases.
fn dispatch(
    view: &View,
    size: u32,
    activator: &Activator,
    classic: &[(String, Option<String>)],
) {
    let mut seen = HashSet::new();
    let mut accepted = 0;
    let mut failed = 0;
    for index in 0..size {
        if !super::active() {
            break;
        }
        match select(view, index, &mut seen, classic) {
            Ok(Some(task)) if super::active() => {
                let mut pid = 0;
                let result = unsafe {
                    (activator.vtable().activate)(
                        activator.as_raw(),
                        task.as_raw(),
                        &raw mut pid,
                    )
                };
                if result.is_ok() {
                    accepted += 1;
                } else {
                    failed += 1;
                    record_diagnostic(LOG, &format!("Activate failed: {result:?}"));
                }
            }
            Ok(_) => {}
            Err(error) => {
                failed += 1;
                record_diagnostic(LOG, &format!("reading startup task: {error}"));
            }
        }
    }
    let skipped = size - accepted - failed;
    record_diagnostic(
        LOG,
        &format!("selected={size} accepted={accepted} failed={failed} skipped={skipped}"),
    );
}

fn select(
    view: &View,
    index: u32,
    seen: &mut HashSet<(String, String)>,
    classic: &[(String, Option<String>)],
) -> Result<Option<Task>> {
    let mut task = None;
    unsafe { (view.vtable().at)(view.as_raw(), index, &raw mut task).ok()? };
    let task = task.ok_or("missing startup task")?;
    let mut state = 0;
    let mut identity = HSTRING::new();
    let mut id = HSTRING::new();
    unsafe {
        (task.vtable().state)(task.as_raw(), &raw mut state).ok()?;
        (task.vtable().identity)(task.as_raw(), &raw mut identity).ok()?;
        (task.vtable().task_id)(task.as_raw(), &raw mut id).ok()?;
    }
    // StartupTaskState::Enabled and EnabledByPolicy only.
    if !matches!(state, 2 | 4) || identity.is_empty() || id.is_empty() {
        return Ok(None);
    }
    let identity = String::try_from(&identity)?;
    if !seen.insert((identity.to_lowercase(), String::try_from(&id)?))
        || crate::activation::packaged::application_alias(&identity).is_some_and(|alias| {
            classic
                .iter()
                .any(|(path, _)| path.eq_ignore_ascii_case(&alias))
        })
    {
        return Ok(None);
    }
    Ok(Some(task))
}
