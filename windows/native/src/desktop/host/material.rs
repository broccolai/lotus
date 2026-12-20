//! Optional, process-isolated Windows acrylic policy experiment.
//! Only a supervised real sign-in can request it. Never start the full shell.
mod components;
mod services;
use std::io::Read;

pub(super) use components::{IImmersiveShellComponent, IImmersiveShellComponent_Impl};
pub(super) use services::Services;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
    DispatcherQueueOptions, RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP,
};

use super::policy::Policy;
use super::{Supervisor, ending_session, selected_by_policy};
use crate::diagnostics::record_diagnostic;
use crate::window::interaction::next_message;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STOP: u32 = WM_APP + 81;
const DRAINED: u32 = WM_APP + 82;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

pub fn run_material_helper() -> Result<()> {
    let parent = Supervisor::inherited().ok_or("Missing sign-in supervisor")?;
    if !parent.active_sign_in()
        || ending_session()
        || !selected_by_policy(&std::env::current_exe()?)
    {
        return Err("Not a supervised sign-in".into());
    }
    require_missing_policy()?;

    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let _apartment = Apartment;
    let options = DispatcherQueueOptions {
        dwSize: u32::try_from(size_of::<DispatcherQueueOptions>())?,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_NONE,
    };
    let dispatcher = unsafe { CreateDispatcherQueueController(options)? };
    let thread = unsafe { GetCurrentThreadId() };
    // Ensure the thread queue exists before the stop notification is possible.
    let mut msg = MSG::default();
    let _ = unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE) };
    let result = run_components(thread, &parent);
    let shutdown = dispatcher.ShutdownQueueAsync()?;
    shutdown.when(move |_| wake(thread, DRAINED))?;
    pump(DRAINED)?;
    shutdown.GetResults()?;
    result
}

fn require_missing_policy() -> Result<()> {
    match Policy::read() {
        Policy::NoData | Policy::Missing => Ok(()),
        policy => Err(format!("Component experiment skipped, policy={policy:?}").into()),
    }
}

fn wake(thread: u32, message: u32) {
    let _ = unsafe { PostThreadMessageW(thread, message, WPARAM(0), LPARAM(0)) };
}

fn run_components(thread: u32, parent: &Supervisor) -> Result<()> {
    // Closing the supervisor's pipe, including on a crash, ends the helper.
    std::thread::Builder::new()
        .name("material-owner".into())
        .spawn(move || {
            let _ = std::io::stdin().read_exact(&mut [0_u8; 1]);
            wake(thread, STOP);
        })?;
    let active = components::Components::start(parent)?;
    if let Some(owner) = parent.window() {
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(owner),
                super::MATERIAL_READY,
                WPARAM(std::process::id() as usize),
                LPARAM(0),
            )?;
        }
    }
    record_diagnostic(
        "shell.components",
        &format!("subscribed policy={:?}", Policy::read()),
    );
    if parent.active_sign_in() && !ending_session() {
        pump(STOP)?;
    }
    drop(active);
    record_diagnostic("shell.components", "services stopped");
    Ok(())
}

fn pump(until: u32) -> Result<()> {
    while let Some(message) = next_message()? {
        if message.is_thread_message() && message.id() == until {
            break;
        }
        message.dispatch();
    }
    Ok(())
}
