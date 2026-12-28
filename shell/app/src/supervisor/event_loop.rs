use std::path::Path;

use lotus_windows::desktop::host::{self, Action, DesktopHost};
use lotus_windows::diagnostics::{record_error, record_message};
use lotus_windows::update::LiveTrial;
use lotus_windows::window::dpi::enable_per_monitor_v2;

use super::Result;
use super::dock::{Dock, Next, Poll};
use super::permission::Mode;
use super::session::Session;

pub(super) enum End {
    Return,
    SignOut,
}

pub(super) fn run(executable: &Path, mode: Mode) -> Result<End> {
    enable_per_monitor_v2()?;

    // On errors, drop the dock and session before the desktop host.
    let rehearsal = matches!(mode, Mode::Rehearsal);
    let mut attempt = startup_attempt(executable, rehearsal);
    let (mut background, mut session, mut dock) = begin(executable, mode, &mut attempt)?;
    let mut trial: Option<LiveTrial> = None;
    let mut checking = None;
    let mut testing = false;
    let mut failures = 0;
    let end = loop {
        let action = background.next_action()?;
        if host::ending_session() {
            break End::SignOut;
        }
        match action {
            Action::SignOut => break End::SignOut,
            Action::Trial(pid) if !rehearsal && trial.is_none() && checking.is_none() => {
                checking = begin_trial(pid, &dock, session.as_ref());
            }
            Action::Trial(_) => {}
            Action::Restart | Action::RestartSettings(_) if trial.is_some() => {}
            Action::Restart => {
                attempt = None;
                dock.stop(Next::Restart { settings: false });
            }
            Action::RestartSettings(pid) => {
                if pid == dock.id() {
                    attempt = None;
                    dock.stop(Next::Restart { settings: true });
                }
            }
            Action::FirstFrame(_) if testing => {}
            Action::FirstFrame(pid) => {
                if let Some(session) = &mut session
                    && dock.first_frame(pid)
                {
                    attempt = None;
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
            Action::Return => {
                checking = None;
                trial = None;
                testing = false;
                dock.stop(Next::Quit);
            }
            Action::Tick => {
                if let Some(candidate) =
                    checked_trial(&mut checking, &dock, session.as_ref())
                {
                    trial = Some(candidate);
                    dock.stop(Next::Restart { settings: true });
                }
                if testing {
                    if host::another_desktop(dock.id()) {
                        break End::Return;
                    }
                    if let Some(committed) = finish_trial(&mut dock, &mut trial)? {
                        testing = false;
                        if committed {
                            failures = 0;
                        } else {
                            dock =
                                Dock::restart(executable, true, rehearsal, &mut attempt)?;
                        }
                    }
                    continue;
                }
                match tick(
                    &mut dock,
                    session.as_mut(),
                    &mut failures,
                    &mut background,
                    &mut attempt,
                )? {
                    None => {}
                    Some(Next::Quit) => break End::Return,
                    Some(Next::Restart { settings }) => {
                        if let Some(candidate) = &trial {
                            match Dock::trial(candidate.candidate(), settings) {
                                Ok(replacement) => {
                                    dock = replacement;
                                    testing = true;
                                    continue;
                                }
                                Err(e) => {
                                    record_error("update.rollback_live", e.as_ref());
                                    trial = None;
                                }
                            }
                        }
                        dock =
                            Dock::restart(executable, settings, rehearsal, &mut attempt)?;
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
        session.finish(&mut background);
    }
    Ok(end)
}

fn begin(
    executable: &Path,
    mode: Mode,
    attempt: &mut Option<lotus_windows::update::StartupAttempt>,
) -> Result<(DesktopHost, Option<Session>, Dock)> {
    let rehearsal = matches!(mode, Mode::Rehearsal);
    // Keep rollback trials on the original path. Validate the replacement
    // against its startup record before executing any of its code.
    let can_prepare = attempt.is_none();
    let mut prepared = None;
    let (background, mut session) = Session::begin(mode, attempt, || {
        if can_prepare {
            prepared = Dock::prepare(executable);
        }
    })?;
    // A delayed or failed browser may have released its Snap lease. Start
    // afresh with the actual desktop's environment in that case.
    let prepared = prepared.filter(|_| background.original_desktop_ready());
    let dock =
        Dock::start(executable, false, rehearsal, attempt, prepared).inspect_err(|_| {
            if let (Some(session), Some(token)) = (session.as_mut(), attempt.take())
                && let Err(e) = session.failed_startup(token)
            {
                record_message("update.rollback_failure", &e.to_string());
            }
        })?;
    Ok((background, session, dock))
}

fn startup_attempt(
    executable: &Path,
    rehearsal: bool,
) -> Option<lotus_windows::update::StartupAttempt> {
    if rehearsal {
        return None;
    }
    lotus_windows::update::StartupAttempt::begin(executable).unwrap_or_else(|e| {
        record_error("update.rollback_begin", &e);
        None
    })
}

type Check = std::sync::mpsc::Receiver<LiveTrial>;

fn begin_trial(pid: u32, dock: &Dock, session: Option<&Session>) -> Option<Check> {
    if pid != dock.id() || !dock.ready() || !session.is_some_and(Session::update_ready) {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("lotus-verify-update".into())
        .spawn(move || match LiveTrial::claim(pid) {
            Ok(candidate) => {
                let _ = tx.send(candidate);
            }
            Err(e) => record_error("update.trial_declined", &e),
        })
        .inspect_err(|e| record_error("update.verify_worker", e))
        .ok()?;
    Some(rx)
}

fn checked_trial(
    check: &mut Option<Check>,
    dock: &Dock,
    session: Option<&Session>,
) -> Option<LiveTrial> {
    use std::sync::mpsc::TryRecvError;
    let candidate = match check.as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => return None,
        result => {
            *check = None;
            result.ok()?
        }
    };
    if !dock.ready() || !session.is_some_and(Session::update_ready) {
        return None;
    }
    candidate
        .accept(dock.id())
        .inspect_err(|e| record_error("update.trial_declined", e))
        .ok()?;
    Some(candidate)
}

// Keep the session's recovery budget and grants independent of an uncommitted dock.
fn finish_trial(dock: &mut Dock, trial: &mut Option<LiveTrial>) -> Result<Option<bool>> {
    let status = dock.poll()?;
    if matches!(status, Poll::Waiting) {
        return Ok(None);
    }
    let candidate = trial.take().ok_or("Missing live update transaction")?;
    if matches!(status, Poll::Responsive { .. }) && dock.ready() {
        match candidate.commit(dock.id()) {
            Ok(()) => return Ok(Some(true)),
            Err(e) => record_error("update.live_commit", &e),
        }
    }
    dock.terminate()?;
    record_message("update.rollback_live", "Restoring the previous dock");
    Ok(Some(false))
}

// A replacement is requested only after the old process has exited.
fn tick(
    dock: &mut Dock,
    mut session: Option<&mut Session>,
    failures: &mut u8,
    desktop: &mut DesktopHost,
    attempt: &mut Option<lotus_windows::update::StartupAttempt>,
) -> Result<Option<Next>> {
    let mut competing = host::another_desktop(dock.id());
    if !dock.quitting() && !competing {
        let change = desktop.maintain_desktop(dock.id());
        if !matches!(change, host::DesktopChange::Unchanged) {
            competing = host::another_desktop(dock.id());
            if !competing && let Some(session) = &mut session {
                session.desktop_changed(change);
            }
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
            let retry = *failures <= 2;
            dock.failure(*failures, retry);
            if !retry {
                if let (Some(session), Some(startup)) = (session, attempt.take())
                    && let Err(error) = session.failed_startup(startup)
                {
                    record_message("update.rollback_failure", &error.to_string());
                }
                return Err("Stopped after three consecutive dock failures".into());
            }
            record_message("shell.recovery", "Retrying dock after failure");
            Ok(Some(Next::Restart { settings: false }))
        }
        Poll::Waiting => Ok(None),
        Poll::Responsive { stable } => {
            *attempt = None;
            if let Some(session) = session {
                session.first_frame(dock.id())?;
                session.confirm_native(desktop);
                dock.update_ready(session.update_ready());
            }
            if stable {
                *failures = 0;
            }
            Ok(None)
        }
    }
}
