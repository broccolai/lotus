//! Disposable diagnostic only. Never add this group to the sign-in controller.
mod classes;
mod trace;

use windows::Win32::Foundation::{E_NOTIMPL, HANDLE};
use windows::Win32::System::Com::{CoCreateGuid, IServiceProvider};
use windows::Win32::System::Ole::IObjectWithSite;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS, DESKTOP_CREATEMENU,
    DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS,
    GetThreadDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop, SetThreadDesktop,
    UOI_NAME,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
    DispatcherQueueOptions, RO_INIT_SINGLETHREADED, RoInitialize,
};
use windows::Win32::UI::Shell::IProfferService;
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use windows::core::{GUID, HSTRING, Interface, PCWSTR};

use super::super::material::{IImmersiveShellComponent, Services};
use super::super::{DesktopHost, DesktopMode};
use super::{Apartment, Result, monitor_count, verified};
use crate::diagnostics::record_diagnostic;

fn log(message: &str) {
    use std::io::Write;
    let _ = writeln!(std::io::stderr(), "{message}");
    record_diagnostic("shell.snap_probe", message);
}

fn name(desktop: HDESK) -> Result<String> {
    let mut text = [0_u16; 256];
    unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(text.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&text))?,
            None,
        )?;
    }
    Ok(String::from_utf16(
        &text[..text
            .iter()
            .position(|&c| c == 0)
            .ok_or("Bad desktop name")?],
    )?)
}

fn require_isolated(expected: &str) -> Result<()> {
    let current = unsafe { GetThreadDesktop(GetCurrentThreadId())? };
    let input = unsafe {
        OpenInputDesktop(DESKTOP_CONTROL_FLAGS::default(), false, DESKTOP_READOBJECTS)?
    };
    let active = name(input);
    unsafe { CloseDesktop(input)? };
    if name(current)? != expected || active?.eq_ignore_ascii_case(expected) {
        return Err("Expected a private inactive desktop".into());
    }
    Ok(())
}

/// Run once in a dedicated, disposable process. Never switch the input desktop.
pub fn check_native_snap() -> Result<()> {
    let result = isolated();
    if let Err(error) = &result {
        log(&format!("Probe stopped: {error}"));
    }
    result
}

fn isolated() -> Result<()> {
    super::verify_native_trial()?;
    classes::verify()?;
    let id = format!("LotusSnap-{:?}", unsafe { CoCreateGuid()? });
    let access = DESKTOP_CREATEMENU.0
        | DESKTOP_CREATEWINDOW.0
        | DESKTOP_ENUMERATE.0
        | DESKTOP_READOBJECTS.0
        | DESKTOP_WRITEOBJECTS.0;
    let desktop = unsafe {
        CreateDesktopW(
            &HSTRING::from(&id),
            PCWSTR::null(),
            None,
            DESKTOP_CONTROL_FLAGS::default(),
            access,
            None,
        )?
    };
    // Keep the handle alive until the worker exits, including COM rundown.
    let raw = desktop.0 as usize;
    let worker = std::thread::Builder::new()
        .name("snap-probe".into())
        .spawn(move || run(HDESK(raw as *mut _), &id).map_err(|e| e.to_string()));
    let result = worker.map(std::thread::JoinHandle::join);
    unsafe { CloseDesktop(desktop)? };
    result?.map_err(|_| "Snap worker panicked")??;
    Ok(())
}

fn run(desktop: HDESK, id: &str) -> Result<()> {
    unsafe { SetThreadDesktop(desktop)? };
    require_isolated(id)?;
    if !unsafe { GetShellWindow() }.is_invalid() {
        return Err("Private desktop already has a shell".into());
    }
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let _apartment = Apartment;
    let dispatcher = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: u32::try_from(size_of::<DispatcherQueueOptions>())?,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_NONE,
        })?
    };
    let _owner = DesktopHost::create(DesktopMode::Wallpaper)?;
    require_isolated(id)?;
    let shell = unsafe { GetShellWindow() };
    if shell.is_invalid()
        || super::super::host() != Some(shell)
        || unsafe { GetWindowThreadProcessId(shell, None) }
            != unsafe { GetCurrentThreadId() }
    {
        return Err("Private desktop owner mismatch".into());
    }
    log("Isolated shell owner confirmed");
    let result = probe(id);
    let shutdown = dispatcher.ShutdownQueueAsync()?;
    let thread = unsafe { GetCurrentThreadId() };
    shutdown.when(move |_| {
        let _ = unsafe {
            super::PostThreadMessageW(
                thread,
                super::STOP,
                super::WPARAM(0),
                super::LPARAM(0),
            )
        };
    })?;
    super::pump()?;
    shutdown.GetResults()?;
    result
}

struct Group {
    provider: IServiceProvider,
    registry: IProfferService,
    published: Vec<(&'static str, IImmersiveShellComponent)>,
    subscribed: Vec<usize>,
}

impl Group {
    fn publish(&mut self, name: &'static str, class: GUID) -> Result<()> {
        log(&format!("create {name}"));
        let component = classes::create(class)?;
        log(&format!("publish {name}"));
        unsafe {
            component
                .publish(self.provider.as_raw(), self.registry.as_raw())
                .ok()?;
        };
        self.published.push((name, component));
        Ok(())
    }

    fn subscribe(&mut self, index: usize) -> windows::core::Result<()> {
        let (name, component) = &self.published[index];
        log(&format!("subscribe {name}"));
        let status = unsafe { component.subscribe(self.provider.as_raw()) };
        log(&format!("{name} subscribe {status:?}"));
        status.ok()?;
        self.subscribed.push(index);
        Ok(())
    }

    fn complete(&self, index: usize) -> Result<()> {
        let (name, component) = &self.published[index];
        if *name == "snap" && super::lab::is_disposable_guest()? {
            return self.complete_snap(component);
        }
        let status = unsafe { component.complete() };
        log(&format!("{name} complete {status:?}"));
        if *name == "snap" && status == E_NOTIMPL {
            log("Unsited control only. Snap initialization failed.");
        } else {
            status.ok()?;
        }
        Ok(())
    }

    // The controller sets the site after subscription. Snap uses it to query
    // view visibility during delayed initialization. Keep this guest-only.
    fn complete_snap(&self, component: &IImmersiveShellComponent) -> Result<()> {
        use windows::core::IUnknown;

        let site = component.cast::<IObjectWithSite>()?;
        if unsafe { site.GetSite::<IUnknown>() }.is_ok() {
            return Err("Snap already has a site".into());
        }
        let provider = self.provider.cast::<IUnknown>()?;
        // Both objects stay alive through completion. Disconnect even on error
        // before releasing the published services in reverse order.
        unsafe { site.SetSite(&provider)? };
        let connected = unsafe { site.GetSite::<IUnknown>() };
        let status = if connected.is_ok_and(|current| current == provider) {
            let status = unsafe { component.complete() };
            log(&format!("snap complete with site {status:?}"));
            status.ok().map_err(Into::into)
        } else {
            Err("Snap site identity mismatch".into())
        };
        unsafe { site.SetSite(None::<&IUnknown>)? };
        status
    }

    fn stop(&mut self) -> Result<()> {
        let mut result = Ok(());
        while let Some(index) = self.subscribed.pop() {
            let (name, component) = &self.published[index];
            let status = unsafe { component.unsubscribe(self.provider.as_raw()) };
            log(&format!("{name} unsubscribe {status:?}"));
            result = result.and(status.ok());
        }
        while let Some((name, component)) = self.published.pop() {
            let status = unsafe { component.shutdown(self.registry.as_raw()) };
            log(&format!("{name} shutdown {status:?}"));
            result = result.and(status.ok());
        }
        Ok(result?)
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn probe(id: &str) -> Result<()> {
    let services: IServiceProvider = Services::default().into();
    let missing = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut group = Group {
        registry: services.cast()?,
        provider: trace::Trace(services, missing.clone()).into(),
        published: Vec::new(),
        subscribed: Vec::new(),
    };
    for (name, class) in [
        ("messages", verified::MESSAGES),
        ("monitors", verified::MONITORS),
        ("settings", verified::SETTINGS),
        ("environment", verified::ENVIRONMENT),
        ("notifications", verified::NOTIFICATIONS),
    ] {
        group.publish(name, class)?;
    }
    for index in 0..group.published.len() {
        group.subscribe(index)?;
    }
    for index in 0..group.published.len() {
        group.complete(index)?;
    }
    let count = monitor_count(&group.provider)?;
    let expected = crate::platform::windows::display::all_displays()?.len();
    log(&format!("monitor objects {count}/{expected}"));
    if count == 0 || count as usize != expected {
        return Err("Monitor baseline failed".into());
    }
    require_isolated(id)?;
    let baseline = group.published.len();
    for (name, class) in classes::CANDIDATES {
        group.publish(name, class)?;
    }
    let index_of = |class| -> Result<usize> {
        let offset = classes::CANDIDATES
            .iter()
            .position(|(_, id)| *id == class)
            .ok_or("Missing Snap prerequisite")?;
        Ok(baseline + offset)
    };
    for class in classes::LOCAL {
        let index = index_of(class)?;
        group.subscribe(index)?;
        group.complete(index)?;
    }
    require_isolated(id)?;
    missing.set(false);
    let views = group.subscribe(index_of(classes::VIEW_MANAGER)?);
    let blocked = missing.get();
    group.stop()?;
    match views {
        Err(error)
            if blocked && error.code() == windows::Win32::Foundation::E_NOINTERFACE =>
        {
            log(
                "Blocked: Application View Manager requires Immersive Application Manager. Snap UI and input untested.",
            );
            Ok(())
        }
        Err(error) => Err(error.into()),
        Ok(()) => Err(
            "Unexpected view manager success. Review dependencies before proceeding".into(),
        ),
    }
}
