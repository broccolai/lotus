use std::io;
use std::path::Path;

use lotus_core::search::{SearchUsage, SearchUsageStore as Store, SearchUsageWriter};

pub(super) struct SearchUsageStore {
    store: Store,
    writer: Option<SearchUsageWriter>,
}

impl SearchUsageStore {
    pub(super) fn new(directory: &Path) -> Self {
        let store = Store::new(directory);
        let writer = SearchUsageWriter::start(store.clone(), |error| {
            lotus_windows::diagnostics::record_error("search.usage_save", &error);
        })
        .inspect_err(|error| {
            lotus_windows::diagnostics::record_error("search.usage_worker_start", error);
        })
        .ok();
        Self { store, writer }
    }

    pub(super) fn load(&self) -> io::Result<SearchUsage> {
        self.store.load().inspect_err(|error| {
            lotus_windows::diagnostics::record_error("search.usage_load", error);
        })
    }

    pub(super) fn save(&self, usage: &SearchUsage) {
        if let Some(writer) = &self.writer
            && let Err(error) = writer.save(usage)
        {
            lotus_windows::diagnostics::record_error("search.usage_queue", &error);
        }
    }
}
