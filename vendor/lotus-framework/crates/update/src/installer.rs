//! Run a verified Inno Setup installer and wait for it before attempting recovery.

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::{Child, Command};

use thiserror::Error;

/// Settings supplied by the product's installer integration.
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    pub arguments: &'a [&'a str],
    pub directory: Option<&'a Path>,
    pub log: Option<&'a Path>,
}

#[derive(Debug, Error)]
pub enum RunError<E> {
    #[error("could not launch the installer: {0}")]
    Launch(#[source] io::Error),
    #[error("could not wait for the installer: {0}")]
    Wait(#[source] io::Error),
    #[error("could not record installer ownership: {0}")]
    Ownership(E),
    #[error("installer exited unsuccessfully ({0:?})")]
    Exit(Option<i32>),
}

/// Start verified interactive Setup. The caller owns app shutdown and the
/// staged files until Setup takes ownership.
///
/// # Errors
/// Returns the Windows process launch error.
pub fn launch_interactive(installer: &Path) -> io::Result<Child> {
    Command::new(installer).spawn()
}

/// Run an already verified installer. Hold the update lease and record the
/// installer identity in `on_start` so recovery can detect a surviving process.
///
/// # Errors
/// Reports launch, wait, ownership and nonzero exit errors. If ownership
/// recording fails, this still waits for the installer before returning.
pub fn run<E>(
    installer: &Path,
    options: Options<'_>,
    on_start: impl FnOnce(u32) -> Result<(), E>,
) -> Result<(), RunError<E>> {
    let mut command = Command::new(installer);
    command
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"])
        .args(options.arguments);
    for (prefix, path) in [("/DIR=", options.directory), ("/LOG=", options.log)] {
        if let Some(path) = path {
            let mut argument = OsString::from(prefix);
            argument.push(path);
            command.arg(argument);
        }
    }

    let mut child = command.spawn().map_err(RunError::Launch)?;
    let ownership = on_start(child.id());
    let status = child.wait().map_err(RunError::Wait)?;
    ownership.map_err(RunError::Ownership)?;
    if status.success() {
        Ok(())
    } else {
        Err(RunError::Exit(status.code()))
    }
}
