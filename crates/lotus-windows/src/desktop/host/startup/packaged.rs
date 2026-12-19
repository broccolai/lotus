//! Use the sign-in contract so Windows supplies `StartupTask` activation data.
//! The guarded MTA owns the complete view and every task through dispatch.
mod abi;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::System::WinRT::{
    RO_INIT_MULTITHREADED, RoActivateInstance, RoGetActivationFactory, RoInitialize,
    RoUninitialize,
};
use windows::core::{HSTRING, Interface};

use self::abi::{Activator, AsyncInfo, Operation, Statics, Task, View};
use super::{AliasCheck, Claims};
use crate::diagnostics::record_diagnostic;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STATICS: &str = "Windows.ApplicationModel.Internal.StartupTaskInternal";
const ACTIVATOR: &str = "Windows.ApplicationModel.Internal.StartupTaskActivator";
pub(super) const LOG: &str = "desktop.startup.packaged";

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
    super::super::verified::verify_one_of(
        &[],
        DLL,
        &[
            // 26100.8737
            [
                0xac, 0xe0, 0x91, 0xb1, 0x2e, 0xe2, 0xd3, 0x65, 0x14, 0xea, 0x89, 0xe2,
                0xd0, 0x3e, 0x15, 0xb4, 0x49, 0xfb, 0x98, 0x7f, 0xda, 0xe1, 0x59, 0x90,
                0x2a, 0x14, 0x9c, 0x83, 0x11, 0x7c, 0x8a, 0x9e,
            ],
            // 26100.10248
            [
                0x1e, 0xee, 0x4d, 0xe6, 0x83, 0xc7, 0x99, 0xd1, 0x0a, 0x37, 0xad, 0x87,
                0xe7, 0x87, 0xd9, 0xc9, 0x3b, 0x49, 0x88, 0x26, 0x64, 0x3d, 0x41, 0x35,
                0x4d, 0xca, 0x47, 0x0a, 0xd0, 0x24, 0x15, 0xbf,
            ],
        ],
    )
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub(super) fn run(claims: Option<AliasCheck>) {
    if !super::active() {
        return;
    }
    if let Err(stage) = start(claims) {
        record_diagnostic(LOG, stage);
    }
}

fn start(claims: Option<AliasCheck>) -> std::result::Result<(), &'static str> {
    verify().map_err(|_| "unverified registration or build")?;
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(|_| "MTA unavailable")?;
    let _apartment = Apartment;
    let enumeration = Instant::now();
    let view = enabled_tasks()?;
    record_diagnostic(
        LOG,
        &format!("enumeration_ms={}", enumeration.elapsed().as_millis()),
    );
    let mut size = 0;
    unsafe { (view.vtable().size)(view.as_raw(), &raw mut size).ok() }
        .map_err(|_| "task count unavailable")?;
    if size == 0 || !super::active() {
        record_diagnostic(LOG, "selected=0");
        return Ok(());
    }

    let activator = unsafe { RoActivateInstance(&HSTRING::from(ACTIVATOR)) }
        .and_then(|instance| instance.cast::<Activator>())
        .map_err(|_| "activator unavailable")?;
    dispatch(
        size,
        claims,
        super::active,
        |index| read(&view, index),
        crate::activation::packaged::matching_alias,
        |task| {
            let mut pid = 0;
            unsafe {
                (activator.vtable().activate)(
                    activator.as_raw(),
                    task.as_raw(),
                    &raw mut pid,
                )
            }
        },
    );
    Ok(())
}

fn enabled_tasks() -> std::result::Result<View, &'static str> {
    let factory: Statics = unsafe { RoGetActivationFactory(&HSTRING::from(STATICS)) }
        .map_err(|_| "factory unavailable")?;
    let mut operation = None;
    unsafe { (factory.vtable().enabled)(factory.as_raw(), &raw mut operation).ok() }
        .map_err(|_| "enumeration failed")?;
    let operation = operation
        .ok_or("missing startup operation")?
        .cast::<Operation>()
        .map_err(|_| "unexpected startup operation interface")?;
    let info = operation
        .cast::<AsyncInfo>()
        .map_err(|_| "async info unavailable")?;
    let start = Instant::now();
    wait_for_completion(
        || {
            let mut status = 0;
            unsafe { (info.vtable().status)(info.as_raw(), &raw mut status).ok() }
                .map_err(|_| "status unavailable")?;
            Ok(status)
        },
        || super::active() && start.elapsed() < Duration::from_secs(5),
        || {
            // IAsyncInfo::Cancel is best effort. Never consume late results.
            let _ = unsafe { (info.vtable().cancel)(info.as_raw()) };
        },
    )?;

    let mut view = None;
    unsafe { (operation.vtable().results)(operation.as_raw(), &raw mut view).ok() }
        .map_err(|_| "results unavailable")?;
    view.ok_or("missing startup task list")?
        .cast::<View>()
        .map_err(|_| "unexpected startup task list interface")
}

fn wait_for_completion(
    mut status: impl FnMut() -> std::result::Result<i32, &'static str>,
    active: impl Fn() -> bool,
    cancel: impl FnOnce(),
) -> std::result::Result<(), &'static str> {
    loop {
        let state = status()?;
        if !active() {
            if state == 0 {
                cancel();
            }
            return Err("enumeration interrupted");
        }
        match state {
            0 => std::thread::sleep(Duration::from_millis(20)),
            1 => return Ok(()),
            2 => return Err("enumeration canceled"),
            _ => return Err("enumeration unsuccessful"),
        }
    }
}

struct Registration<T> {
    identity: String,
    id: String,
    state: Option<i32>,
    task: T,
}

fn read(view: &View, index: u32) -> Result<Registration<Task>> {
    let mut task = None;
    unsafe { (view.vtable().at)(view.as_raw(), index, &raw mut task).ok()? };
    let task = task.ok_or("missing startup task")?.cast::<Task>()?;
    let mut state = 0;
    let mut identity = HSTRING::new();
    let mut id = HSTRING::new();
    unsafe {
        (task.vtable().identity)(task.as_raw(), &raw mut identity).ok()?;
        (task.vtable().task_id)(task.as_raw(), &raw mut id).ok()?;
    }
    let status = unsafe { (task.vtable().state)(task.as_raw(), &raw mut state) };
    Ok(Registration {
        identity: String::try_from(&identity)?,
        id: String::try_from(&id)?,
        state: status.is_ok().then_some(state),
        task,
    })
}

fn dispatch<T>(
    size: u32,
    claims: Option<AliasCheck>,
    active: impl Fn() -> bool,
    mut read: impl FnMut(u32) -> Result<Registration<T>>,
    alias: impl Fn(&str, &str) -> Option<String>,
    mut activate: impl FnMut(&T) -> windows::core::HRESULT,
) {
    // Stage in Windows order. An explicit veto wins even when it follows an
    // enabled duplicate. Distinct TaskIds of one application remain distinct.
    let mut positions = HashMap::new();
    let mut tasks: Vec<Option<Registration<T>>> = Vec::new();
    let mut unreadable = 0;
    let mut duplicates = 0;
    let mut blocked = 0;
    for index in 0..size {
        if !active() {
            return;
        }
        let Ok(item) = read(index) else {
            unreadable += 1;
            continue;
        };
        if item.identity.trim().is_empty()
            || item.id.trim().is_empty()
            || item.identity.contains('\0')
            || item.id.contains('\0')
        {
            unreadable += 1;
            continue;
        }
        let key = (item.identity.to_lowercase(), item.id.clone());
        let enabled = matches!(item.state, Some(2 | 4));
        if let Some(&position) = positions.get(&key) {
            duplicates += 1;
            if !enabled {
                tasks[position] = None;
            }
        } else {
            positions.insert(key, tasks.len());
            tasks.push(enabled.then_some(item));
        }
        if !enabled {
            blocked += 1;
        }
    }

    let mut handed_off = 0;
    let mut deferred = 0;
    if let Some(check) = claims {
        let mut owned = Claims::new();
        let mut collisions = Vec::new();
        for (index, item) in tasks.iter().enumerate() {
            let Some(item) = item else {
                continue;
            };
            if !active() {
                return;
            }
            if let Some(path) = alias(&item.identity, &item.id)
                && check.candidates.contains(&path.to_lowercase())
            {
                owned.insert(path.to_lowercase());
                collisions.push(index);
            }
        }
        // Zero-capacity handoff precedes the first Activate. After a timeout
        // classic owns its registrations. Never race or retry a claimed alias.
        let matched = owned.len();
        if check.reply.send(owned).is_ok() {
            handed_off = matched;
        } else {
            deferred = collisions.len();
            for index in collisions {
                tasks[index] = None;
            }
        }
    }

    let selected = tasks.iter().flatten().count();
    record_diagnostic(
        LOG,
        &format!(
            "enumerated={size} selected={selected} blocked={blocked} duplicates={duplicates} unreadable={unreadable} aliases_claimed={handed_off} deferred={deferred}"
        ),
    );
    let dispatch_started = Instant::now();
    let mut accepted = 0;
    let mut failed = 0;
    for item in tasks.into_iter().flatten() {
        if !active() {
            break;
        }
        // Leave a count of completed requests if the next synchronous call stalls.
        if accepted + failed > 0 {
            record_diagnostic(
                LOG,
                &format!("dispatching accepted={accepted} failed={failed}"),
            );
        }
        let result = activate(&item.task);
        if result.is_ok() {
            accepted += 1;
        } else {
            failed += 1;
            record_diagnostic(LOG, &format!("Activate failed hr={:#010x}", result.0));
        }
    }
    let elapsed = dispatch_started.elapsed().as_millis();
    let skipped = selected - accepted - failed;
    record_diagnostic(
        LOG,
        &format!(
            "selected={selected} accepted={accepted} failed={failed} skipped={skipped} dispatch_ms={elapsed}"
        ),
    );
}
