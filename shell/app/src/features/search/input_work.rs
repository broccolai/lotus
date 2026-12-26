use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use lotus_core::application::ApplicationEntry;
use lotus_search::controller::SearchController;
use lotus_windows::applications::file_search;
use lotus_windows::applications::launch::application_file_location;
use lotus_windows::system::clipboard::read_text;
use lotus_windows::window::interaction::UiThreadWake;
use lotus_windows::window::{PointerEvent, SearchEvent, SignedPoint};

pub(super) enum Operation {
    Paste,
    Location {
        anchor: SignedPoint,
        entry: ApplicationEntry,
    },
}

pub(super) struct Request {
    pub(super) operation: Operation,
    query: String,
    started: Instant,
    result: OnceLock<Option<String>>,
}

impl Request {
    fn expired(&self) -> bool {
        // Delayed clipboard rendering must not insert text long after Ctrl+V.
        matches!(self.operation, Operation::Paste)
            && self.started.elapsed() >= Duration::from_secs(1)
    }

    fn resolve(&self) -> Option<String> {
        match &self.operation {
            Operation::Paste => read_text(lotus_search::MAX_QUERY_UTF16).ok(),
            Operation::Location { entry, .. } => {
                application_file_location(&entry.launch_target, &entry.icon_source)
                    .map(|path| path.to_string_lossy().into_owned())
            }
        }
    }

    pub(super) fn value(&self, controller: &SearchController) -> Option<&str> {
        if self.expired() || controller.query() != self.query {
            return None;
        }
        if let Operation::Location { entry, .. } = &self.operation
            && controller.results().nth(controller.selected_index()?) != Some(entry)
        {
            return None;
        }
        self.result.get()?.as_deref()
    }
}

#[derive(Default)]
pub(super) struct InputWork {
    // Each allocation is one generation. Only the UI's current generation
    // can be drained, even if a query is edited back to its original text.
    current: Option<Arc<Request>>,
    clipboard: Arc<Mutex<Worker>>,
    location: Arc<Mutex<Worker>>,
}

impl InputWork {
    pub(super) fn cancel(&mut self) {
        self.current = None;
    }

    pub(super) fn observe(&mut self, event: SearchEvent) {
        if matches!(
            event,
            SearchEvent::TextInput(_)
                | SearchEvent::Edit(_)
                | SearchEvent::MoveSelection(_)
                | SearchEvent::SubmitRequested
                | SearchEvent::ContextMenuRequested(_)
                | SearchEvent::Pointer(PointerEvent::LeftButtonPressed { .. })
        ) {
            self.cancel();
        }
    }

    pub(super) fn request(&mut self, controller: &SearchController, operation: Operation) {
        let worker = match operation {
            Operation::Paste => &self.clipboard,
            Operation::Location { .. } => &self.location,
        };
        let request = Arc::new(Request {
            operation,
            query: controller.query().to_owned(),
            started: Instant::now(),
            result: OnceLock::new(),
        });
        let pending = Arc::downgrade(&request);
        self.current = Worker::submit(worker, move || {
            let Some(request) = pending.upgrade() else {
                return false;
            };
            let value = if request.expired() {
                None
            } else {
                request.resolve()
            };
            request.result.set(value).is_ok() && pending.strong_count() > 1
        })
        .then_some(request);
    }

    pub(super) fn ready(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|request| request.result.get().is_some())
    }

    pub(super) fn take_ready(&mut self) -> Option<Arc<Request>> {
        self.current
            .take_if(|request| request.result.get().is_some())
    }
}

#[derive(Default)]
pub(super) struct FileWork {
    current: Option<Arc<OnceLock<Vec<PathBuf>>>>,
    lookup: Arc<Mutex<Worker>>,
    open: Arc<Mutex<Worker>>,
}

impl FileWork {
    pub(super) fn cancel(&mut self) {
        self.current = None;
    }

    pub(super) fn search(&mut self, controller: &SearchController) {
        self.cancel();
        let Some(query) = controller.file_query() else {
            return;
        };
        let query = query.to_owned();
        let result = Arc::new(OnceLock::new());
        let pending = Arc::downgrade(&result);
        let started = Instant::now();
        if Worker::submit(&self.lookup, move || {
            thread::sleep(Duration::from_millis(140).saturating_sub(started.elapsed()));
            if pending.strong_count() == 0 {
                return false;
            }
            let files = file_search::find(&query, || pending.strong_count() != 0);
            pending
                .upgrade()
                .is_some_and(|slot| slot.set(files).is_ok())
        }) {
            self.current = Some(result);
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|slot| slot.get().is_some())
    }

    pub(super) fn take_ready(&mut self) -> Option<Vec<PathBuf>> {
        let slot = self.current.take_if(|slot| slot.get().is_some())?;
        slot.get().cloned()
    }

    pub(super) fn open(&self, path: PathBuf) {
        Worker::submit(&self.open, move || {
            file_search::open(&path);
            false
        });
    }
}

// Native calls cannot be interrupted. Keep one running call and only the
// newest waiting request per source. Never hold this lock across native I/O.
#[derive(Default)]
struct Worker {
    running: bool,
    next: Option<Box<dyn FnOnce() -> bool + Send>>,
}

impl Worker {
    fn submit(
        worker: &Arc<Mutex<Self>>,
        request: impl FnOnce() -> bool + Send + 'static,
    ) -> bool {
        let Ok(mut state) = worker.lock() else {
            return false;
        };
        if !state.running {
            let wake = UiThreadWake::runtime_continuation();
            let shared = Arc::clone(worker);
            if thread::Builder::new()
                .name("lotus-search-input".into())
                .spawn(move || Self::run(&shared, wake))
                .is_err()
            {
                return false;
            }
            state.running = true;
        }
        state.next = Some(Box::new(request));
        true
    }

    fn run(worker: &Mutex<Self>, wake: UiThreadWake) {
        loop {
            let next = {
                let Ok(mut state) = worker.lock() else {
                    return;
                };
                let Some(next) = state.next.take() else {
                    state.running = false;
                    return;
                };
                next
            };
            if next() {
                let _ = wake.wake();
            }
        }
    }
}
