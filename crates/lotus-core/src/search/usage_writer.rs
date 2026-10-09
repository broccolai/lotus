use std::io;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use super::{SearchUsage, SearchUsageStore};

/// Saves ranking history off the caller's thread, keeping only the latest pending snapshot.
///
/// Dropping the writer closes requests and lets queued work finish without waiting
/// for disk I/O. History is best effort when the process exits before that write.
pub struct SearchUsageWriter {
    pending: Arc<Mutex<Option<SearchUsage>>>,
    wake: Option<SyncSender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl SearchUsageWriter {
    pub fn start(
        store: SearchUsageStore,
        report_failure: impl FnMut(io::Error) + Send + 'static,
    ) -> io::Result<Self> {
        Self::spawn(move |usage| store.save(usage), report_failure)
    }

    pub fn save(&self, usage: &SearchUsage) -> io::Result<()> {
        let snapshot = usage.clone();
        *self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(snapshot);
        match self
            .wake
            .as_ref()
            .expect("a live writer owns its sender")
            .try_send(())
        {
            Ok(()) | Err(TrySendError::Full(())) => Ok(()),
            Err(TrySendError::Disconnected(())) => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "search usage worker stopped",
            )),
        }
    }

    fn spawn(
        mut write: impl FnMut(&SearchUsage) -> io::Result<()> + Send + 'static,
        mut report_failure: impl FnMut(io::Error) + Send + 'static,
    ) -> io::Result<Self> {
        let pending = Arc::new(Mutex::new(None));
        let worker_pending = Arc::clone(&pending);
        let (wake, requests) = sync_channel(1);
        let worker = thread::Builder::new()
            .name("lotus-search-usage".into())
            .spawn(move || {
                while requests.recv().is_ok() {
                    let usage = worker_pending
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take();
                    if let Some(usage) = usage
                        && let Err(error) = write(&usage)
                    {
                        report_failure(error);
                    }
                }
            })?;
        Ok(Self {
            pending,
            wake: Some(wake),
            worker: Some(worker),
        })
    }
}

impl Drop for SearchUsageWriter {
    fn drop(&mut self) {
        self.wake.take();
        if let Some(worker) = self.worker.take()
            && worker.is_finished()
        {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;
    use crate::search::ApplicationEntry;

    const WAIT: Duration = Duration::from_secs(3);

    fn usage(launches: usize) -> SearchUsage {
        let mut usage = SearchUsage::default();
        let entry = ApplicationEntry::new("Browser", "browser.exe", None);
        for _ in 0..launches {
            usage.record_launch(&entry);
        }
        usage
    }

    #[test]
    fn a_blocked_write_coalesces_requests_and_does_not_block_shutdown() {
        let (written, snapshots) = channel();
        let (release, blocked) = channel();
        let mut first = true;
        let writer = SearchUsageWriter::spawn(
            move |usage| {
                written.send(usage.to_json().unwrap()).unwrap();
                if first {
                    first = false;
                    blocked.recv().unwrap();
                }
                Ok(())
            },
            |_| panic!("write should succeed"),
        )
        .unwrap();
        writer.save(&usage(1)).unwrap();
        assert_eq!(
            snapshots.recv_timeout(WAIT).unwrap(),
            usage(1).to_json().unwrap()
        );

        let (finished, shutdown) = channel();
        let caller = thread::spawn(move || {
            for launches in 2..=100 {
                writer.save(&usage(launches)).unwrap();
            }
            drop(writer);
            finished.send(()).unwrap();
        });
        let stopped = shutdown.recv_timeout(WAIT);
        // Release even if the regression check failed, so the test cannot hang.
        release.send(()).unwrap();
        stopped.unwrap();
        caller.join().unwrap();
        assert_eq!(
            snapshots.recv_timeout(WAIT).unwrap(),
            usage(100).to_json().unwrap()
        );
        assert!(snapshots.recv_timeout(WAIT).is_err());
    }

    #[test]
    fn a_failed_write_is_reported_and_later_requests_still_save() {
        let (errors, failures) = channel();
        let (written, snapshots) = channel();
        let mut fail = true;
        let writer = SearchUsageWriter::spawn(
            move |usage| {
                if fail {
                    fail = false;
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "read-only directory",
                    ))
                } else {
                    written.send(usage.to_json().unwrap()).unwrap();
                    Ok(())
                }
            },
            move |error| errors.send(error.kind()).unwrap(),
        )
        .unwrap();
        writer.save(&usage(1)).unwrap();
        assert_eq!(
            failures.recv_timeout(WAIT).unwrap(),
            io::ErrorKind::PermissionDenied
        );
        writer.save(&usage(2)).unwrap();
        assert_eq!(
            snapshots.recv_timeout(WAIT).unwrap(),
            usage(2).to_json().unwrap()
        );
    }

    #[test]
    fn a_terminated_worker_rejects_new_saves() {
        let mut writer =
            SearchUsageWriter::spawn(|_| panic!("simulated worker failure"), |_| {})
                .unwrap();
        writer.save(&usage(1)).unwrap();
        assert!(writer.worker.take().unwrap().join().is_err());
        assert_eq!(
            writer.save(&usage(2)).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }
}
