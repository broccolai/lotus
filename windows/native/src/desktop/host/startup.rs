//! Sign-in runs once after the supervised desktop becomes responsive.
//! Only Windows registrations supply launch requests. Never synthesize an
//! interactive launch when the packaged startup contract is unavailable.
mod classic;
mod logon;
mod once;
mod packaged;

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use self::classic::Command;
use crate::applications::activation::launch_startup;
use crate::applications::activation::packaged::alias_directory;
use crate::diagnostics::record_diagnostic;

const LOG: &str = "desktop.startup";

pub fn launch_startup_apps(daily: bool) {
    if thread::Builder::new()
        .name("lotus-startup".into())
        .spawn(move || run_batch(daily))
        .is_err()
    {
        record_diagnostic(LOG, "worker unavailable");
    }
}

fn active() -> bool {
    !super::ending_session() && !super::competing_desktop() && super::running()
}

fn run_batch(daily: bool) {
    if !active() || logon::safe_mode() {
        return;
    }
    let policy = logon::RunPolicy::read();
    // Snapshot before dispatch. A program can schedule its own next-logon
    // work while this batch is still running.
    let once = if daily {
        once::collect()
    } else {
        Vec::new()
    };
    let items = classic::collect(&policy);
    // Do not consume this logon while inspecting registrations. A replacement
    // supervisor can still take over if discovery is interrupted.
    if !active() || !logon::claim_startup() {
        return;
    }

    let (saved, deferred): (Vec<_>, _) =
        once.into_iter().partition(once::Entry::is_restart);
    once::deliver(saved, "restart");

    // Only a bare, family-specific alias can collide. Do not infer the owner
    // of a global WindowsApps alias from its filename, or discard arguments.
    let root = policy.user.then(alias_directory).flatten();
    let (aliases, ordinary): (Vec<_>, Vec<_>) = items
        .into_iter()
        .partition(|item| root.as_deref().is_some_and(|dir| item.is_bare_alias(dir)));
    let (send, receive) = mpsc::sync_channel(0);
    let claims = (!aliases.is_empty()).then(|| AliasCheck {
        candidates: aliases.iter().map(Command::path_key).collect(),
        reply: send,
    });
    // Never join the MTA from either classic worker. A synchronous Activate
    // can stall indefinitely, even after other tasks have been accepted.
    if policy.user
        && thread::Builder::new()
            .name("lotus-packaged-startup".into())
            .spawn(move || packaged::run(claims))
            .is_err()
    {
        record_diagnostic(packaged::LOG, "worker unavailable");
    }

    dispatch(&ordinary, aliases, receive, active, |command| {
        launch_startup(&command.target, command.arguments.as_deref()).is_ok()
    });
    once::deliver(deferred, "once");
}

type Claims = HashSet<String>;

struct AliasCheck {
    candidates: Claims,
    reply: mpsc::SyncSender<Claims>,
}

fn dispatch(
    ordinary: &[Command],
    aliases: Vec<Command>,
    receive: mpsc::Receiver<Claims>,
    active: impl Fn() -> bool + Sync,
    launch: impl Fn(&Command) -> bool + Sync,
) {
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let accepted = AtomicUsize::new(0);
    let failed = AtomicUsize::new(0);
    let deliver = |command: &Command| {
        if !active() {
            return false;
        }
        let counter = if launch(command) {
            &accepted
        } else {
            &failed
        };
        counter.fetch_add(1, Ordering::Relaxed);
        true
    };
    let drain = || {
        while let Some(item) = ordinary.get(next.fetch_add(1, Ordering::Relaxed)) {
            if !deliver(item) {
                break;
            }
        }
    };

    let selected = ordinary.len() + aliases.len();
    let mut superseded = 0;
    thread::scope(|scope| {
        if selected > 1 && !ordinary.is_empty() {
            let _ = thread::Builder::new()
                .name("lotus-startup".into())
                .spawn_scoped(scope, drain);
        }
        if !aliases.is_empty() {
            let claims = match receive.recv_timeout(Duration::from_secs(5)) {
                Ok(claims) => claims,
                Err(error) => {
                    if error == RecvTimeoutError::Timeout {
                        record_diagnostic(packaged::LOG, "alias comparison timed out");
                    }
                    Claims::new()
                }
            };
            drop(receive);
            for item in aliases {
                if claims.contains(&item.path_key()) {
                    superseded += 1;
                } else if !deliver(&item) {
                    break;
                }
            }
        }
        drain();
    });

    let accepted = accepted.into_inner();
    let failed = failed.into_inner();
    let skipped = selected - accepted - failed;
    record_diagnostic(
        LOG,
        &format!(
            "selected={selected} accepted={accepted} failed={failed} skipped={skipped} superseded={superseded} dispatch_ms={}",
            started.elapsed().as_millis()
        ),
    );
}
