use std::path::Path;

use lotus_windows::activation::{launch_target, take_launch_completions};
use lotus_windows::desktop::host::{self, Action, DesktopHost};
use lotus_windows::diagnostics::record_message;

use super::Result;
use super::dock::{Dock, Next, Poll};
use super::permission::Mode;
use super::session::Session;

pub(super) enum End {
    Return,
    SignOut,
}

pub(super) fn run(executable: &Path, mode: Mode) -> Result<End> {
    lotus_windows::dpi::enable_per_monitor_v2()?;

    let (mut background, session) = Session::begin(mode)?;
    supervise(executable, &mut background, session)
}

fn supervise(
    executable: &Path,
    background: &mut DesktopHost,
    mut session: Option<Session>,
) -> Result<End> {
    let rehearsal = session.is_none();
    let mut dock = Dock::start(executable, false, rehearsal)?;
    let mut failures = 0;
    let end = loop {
        let action = background.next_action()?;
        if host::ending_session() {
            break End::SignOut;
        }
        match action {
            Action::SignOut => break End::SignOut,
            Action::Files => launch("%USERPROFILE%"),
            Action::TaskManager => launch(r"%SystemRoot%\System32\Taskmgr.exe"),
            Action::Restart => dock.stop(Next::Restart { settings: false }),
            Action::RestartSettings(pid) => {
                if pid == dock.id() {
                    dock.stop(Next::Restart { settings: true });
                }
            }
            Action::FirstFrame(pid) => {
                if let Some(session) = &mut session
                    && dock.first_frame(pid)
                {
                    session.first_frame(pid)?;
                }
            }
            Action::Material(enable) => {
                if let Some(session) = &mut session
                    && (!enable || (dock.ready() && !host::another_desktop(dock.id())))
                {
                    session.material(enable);
                }
            }
            Action::MaterialReady(pid) => {
                if let Some(session) = &mut session {
                    session.material_ready(pid);
                }
            }
            Action::Return => dock.stop(Next::Quit),
            Action::Tick => {
                match tick(&mut dock, session.as_mut(), &mut failures, background)? {
                    None => {}
                    Some(Next::Quit) => break End::Return,
                    Some(Next::Restart { settings }) => {
                        dock = Dock::start(executable, settings, rehearsal)?;
                    }
                }
            }
        }
    };
    if let Some(mut session) = session {
        // Sign-out can arrive before the next timer notices a competing shell.
        if host::another_desktop(dock.id()) {
            session.disqualify_native();
        }
        session.finish(background);
    }
    Ok(end)
}

// A replacement is requested only after the old process has exited.
fn tick(
    dock: &mut Dock,
    mut session: Option<&mut Session>,
    failures: &mut u8,
    desktop: &mut DesktopHost,
) -> Result<Option<Next>> {
    for completion in take_launch_completions() {
        if let Err(error) = completion.result {
            record_message("shell.launch", &error.to_string());
        }
    }

    let mut competing = host::another_desktop(dock.id());
    if !dock.quitting() && !competing {
        let change = desktop.maintain_desktop(dock.id());
        if !matches!(change, host::DesktopChange::Unchanged) {
            competing = host::another_desktop(dock.id());
        }
        if !competing && let Some(session) = &mut session {
            session.desktop_changed(change);
        }
    }
    if competing {
        dock.stop(Next::Quit);
    }
    let poll = dock.poll()?;
    if let Some(session) = &mut session {
        if competing || matches!(poll, Poll::Failed | Poll::Stopped { clean: false, .. }) {
            session.disqualify_native();
        }
        if !dock.quitting()
            && !matches!(
                poll,
                Poll::Stopped {
                    next: Next::Quit,
                    ..
                }
            )
        {
            session.tick();
        }
    }

    match poll {
        Poll::Stopped { next, .. } => Ok(Some(next)),
        Poll::Failed => {
            *failures += 1;
            if *failures > 2 {
                return Err("Stopped after three consecutive dock failures".into());
            }
            record_message("shell.recovery", "Retrying dock after failure");
            Ok(Some(Next::Restart { settings: false }))
        }
        Poll::Waiting => Ok(None),
        Poll::Responsive { stable } => {
            if let Some(session) = session {
                session.first_frame(dock.id())?;
                session.confirm_native(desktop);
            }
            if stable {
                *failures = 0;
            }
            Ok(None)
        }
    }
}

fn launch(target: &str) {
    if let Err(error) = launch_target(target, None) {
        record_message("shell.launch", &error.to_string());
    }
}
