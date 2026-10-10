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
