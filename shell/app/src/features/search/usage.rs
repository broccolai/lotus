use std::io;
use std::path::Path;

use lotus_search::usage::{SearchUsage, SearchUsageStore, SearchUsageWriter};

pub(crate) struct UsageHistory {
    store: SearchUsageStore,
    writer: Option<SearchUsageWriter>,
}

impl UsageHistory {
    pub(crate) fn new(directory: &Path) -> Self {
        let store = SearchUsageStore::new(directory);
        let writer = SearchUsageWriter::start(store.clone(), |error| {
            lotus_windows::diagnostics::record_error("search.usage_save", &error);
        })
        .inspect_err(|error| {
            lotus_windows::diagnostics::record_error("search.usage_worker_start", error);
        })
        .ok();
        Self { store, writer }
    }

    pub(crate) fn load(&self) -> io::Result<SearchUsage> {
        self.store.load().inspect_err(|error| {
            lotus_windows::diagnostics::record_error("search.usage_load", error);
        })
    }

    pub(crate) fn save(&self, usage: &SearchUsage) {
        if let Some(writer) = &self.writer
            && let Err(error) = writer.save(usage)
        {
            lotus_windows::diagnostics::record_error("search.usage_queue", &error);
        }
    }
}
