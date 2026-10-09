use std::thread::JoinHandle;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkerJoinPolicy {
    Always,
    WhenFinished,
}

pub(crate) struct BackgroundWorker {
    handle: Option<JoinHandle<()>>,
    stop: Option<Box<dyn FnOnce()>>,
    join_policy: WorkerJoinPolicy,
}

impl BackgroundWorker {
    pub(crate) fn is_running(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    pub(crate) fn new(
        handle: JoinHandle<()>,
        join_policy: WorkerJoinPolicy,
        stop: impl FnOnce() + 'static,
    ) -> Self {
        Self {
            handle: Some(handle),
            stop: Some(Box::new(stop)),
            join_policy,
        }
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        if self.join_policy == WorkerJoinPolicy::Always || handle.is_finished() {
            let _ = handle.join();
        }
    }
}

impl Drop for BackgroundWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use super::*;

    #[test]
    fn shutdown_signals_a_blocked_worker_without_waiting_for_its_foreign_call() {
        let (resume, paused) = mpsc::sync_channel(1);
        let (stopped, stop_received) = mpsc::sync_channel(1);
        let (returned, shutdown_returned) = mpsc::sync_channel(1);
        let (finished, worker_finished) = mpsc::sync_channel(1);
        let owner = thread::spawn(move || {
            let worker = thread::spawn(move || {
                paused.recv().unwrap();
                finished.send(()).unwrap();
            });
            let mut worker =
                BackgroundWorker::new(worker, WorkerJoinPolicy::WhenFinished, move || {
                    stopped.send(()).unwrap();
                });
            assert!(worker.is_running());
            worker.shutdown();
            worker.shutdown();
            assert!(!worker.is_running());
            returned.send(()).unwrap();
        });
        stop_received.recv_timeout(Duration::from_secs(5)).unwrap();
        let shutdown = shutdown_returned.recv_timeout(Duration::from_secs(5));
        // Release even if a regression made shutdown wait for the worker.
        resume.send(()).unwrap();
        shutdown.unwrap();
        owner.join().unwrap();
        worker_finished
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert!(stop_received.try_recv().is_err());
    }
}
