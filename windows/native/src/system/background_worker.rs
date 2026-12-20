use std::thread::JoinHandle;

pub(crate) struct BackgroundWorker {
    handle: Option<JoinHandle<()>>,
    stop: Option<Box<dyn FnOnce()>>,
}

impl BackgroundWorker {
    pub(crate) fn is_running(&self) -> bool {
        self.handle
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    pub(crate) fn new(handle: JoinHandle<()>, stop: impl FnOnce() + 'static) -> Self {
        Self {
            handle: Some(handle),
            stop: Some(Box::new(stop)),
        }
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
        let Some(handle) = self.handle.take() else {
            return;
        };
        if handle.is_finished() {
            let _ = handle.join();
        }
    }
}

impl Drop for BackgroundWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}
