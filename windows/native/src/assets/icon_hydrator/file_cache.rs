use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{CustomImageCache, NativeIconCache, RasterIcon};

const MAX_TRACKED_FILES: usize = 256;

// Both underlying caches key artwork by path. Keep the stamps and cached
// pixels together so a forgotten stamp can never leave behind a stale hit.
#[derive(Default)]
pub(super) struct FileCache<C> {
    cache: C,
    stamps: HashMap<PathBuf, Option<(SystemTime, u64)>>,
}

impl<C: Default> FileCache<C> {
    fn refresh(&mut self, path: &Path) {
        let stamp = path
            .metadata()
            .ok()
            .and_then(|file| Some((file.modified().ok()?, file.len())));
        if let Some(previous) = self.stamps.get(path) {
            if *previous == stamp {
                return;
            }
            *self = Self::default();
        } else if self.stamps.len() == MAX_TRACKED_FILES {
            *self = Self::default();
        }
        self.stamps.insert(path.to_owned(), stamp);
    }
}

impl FileCache<CustomImageCache> {
    pub(super) fn image(&mut self, path: &Path) -> Option<RasterIcon> {
        self.refresh(path);
        self.cache.image(path).ok()
    }
}

impl FileCache<NativeIconCache> {
    pub(super) fn icon(&mut self, path: &Path, size: u32) -> Option<RasterIcon> {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
        {
            self.refresh(path);
        }
        self.cache.icon(path, size).ok().flatten()
    }
}
