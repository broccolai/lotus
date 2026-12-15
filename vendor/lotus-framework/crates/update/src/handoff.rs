//! Shared subprocess transitions for app-owned update journals.

use std::ffi::OsStr;
use std::io;
use std::path::Path;
use std::process::{Child, Command};
use std::task::Poll;
use std::time::{Duration, Instant};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StartError<E> {
    #[error("could not copy the update helper: {0}")]
    Copy(#[source] io::Error),
    #[error("could not start the update helper: {0}")]
    Launch(#[source] io::Error),
    #[error("could not record the update helper identity: {0}")]
    Ownership(E),
}

/// Stage and start the helper while the caller holds its update lease.
///
/// # Errors
/// Reports copy, spawn, and journal ownership failures. Kills and reaps the
/// exact child if publishing its identity fails.
pub fn start_helper<E>(
    source: &Path,
    helper: &Path,
    arguments: impl IntoIterator<Item = impl AsRef<OsStr>>,
    publish_owner: impl FnOnce(u32) -> Result<(), E>,
) -> Result<Child, StartError<E>> {
    std::fs::copy(source, helper).map_err(StartError::Copy)?;
    let mut child = Command::new(helper)
        .args(arguments)
        .spawn()
        .map_err(StartError::Launch)?;
    if let Err(error) = publish_owner(child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(StartError::Ownership(error));
    }
    Ok(child)
}

/// Run an authenticated helper's installation and recovery. The result can
/// carry a relaunch target when the app must release its lease before reopening.
/// An unsuccessful parent wait leaves the original app in control.
///
/// # Errors
/// Returns an error from the parent wait or recovery itself.
pub fn complete<J, T, E>(
    journal: &mut J,
    wait_for_parent: impl FnOnce(&mut J) -> Result<(), E>,
    install: impl FnOnce(&mut J) -> Result<T, E>,
    recover: impl FnOnce(&mut J, E) -> Result<T, E>,
) -> Result<T, E> {
    wait_for_parent(journal)?;
    install(journal).or_else(|error| recover(journal, error))
}

/// Wait for the authenticated helper to acknowledge handoff.
///
/// # Errors
/// Returns the host's error when the helper fails or the deadline expires.
pub fn await_helper<E>(
    timeout: Duration,
    mut status: impl FnMut() -> Poll<Result<(), E>>,
    timed_out: impl FnOnce() -> E,
) -> Result<(), E> {
    let start = Instant::now();
    loop {
        if let Poll::Ready(result) = status() {
            return result;
        }
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Err(timed_out());
        }
        std::thread::sleep(remaining.min(Duration::from_millis(25)));
    }
}

/// Whether a journal can be recovered now. Identity lookup stays with the
/// Windows adapter that owns the process handles.
///
/// # Errors
/// Returns the process-query error instead of treating an unknown owner as gone.
pub fn owners_exited<T, E>(
    owners: impl IntoIterator<Item = Option<T>>,
    mut is_running: impl FnMut(T) -> Result<bool, E>,
) -> Result<bool, E> {
    for owner in owners.into_iter().flatten() {
        if is_running(owner)? {
            return Ok(false);
        }
    }
    Ok(true)
}
