use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use atomic_write_file::AtomicWriteFile;

use super::SearchUsage;

#[derive(Clone)]
pub struct SearchUsageStore {
    path: PathBuf,
}

impl SearchUsageStore {
    pub fn new(directory: &Path) -> Self {
        Self {
            path: directory.join("search-usage.json"),
        }
    }

    pub fn load(&self) -> io::Result<SearchUsage> {
        match fs::read_to_string(&self.path) {
            Ok(source) => SearchUsage::from_json(&source).map_err(io::Error::other),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(SearchUsage::default())
            }
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, usage: &SearchUsage) -> io::Result<()> {
        let Some(directory) = self.path.parent() else {
            return Err(io::Error::other(
                "search usage path has no parent directory",
            ));
        };
        fs::create_dir_all(directory)?;
        let mut source = usage.to_json().map_err(io::Error::other)?;
        source.push('\n');

        let mut file = AtomicWriteFile::open(&self.path)?;
        file.write_all(source.as_bytes())?;
        file.commit()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::search::{ApplicationEntry, SearchCatalog};

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "lotus-usage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed),
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_history_loads_as_empty_without_creating_a_file() {
        let directory = Directory::new();
        let store = SearchUsageStore::new(&directory.0);
        assert_eq!(
            store.load().unwrap().to_json().unwrap(),
            SearchUsage::default().to_json().unwrap()
        );
        assert!(!store.path.exists());
    }

    #[test]
    fn atomic_saves_preserve_profile_ranking_and_replace_prior_history() {
        let directory = Directory::new();
        let store = SearchUsageStore::new(&directory.0.join("nested"));
        let work = ApplicationEntry::new("Work", "browser.exe", None)
            .with_arguments(Some("--profile Work"));
        let personal = ApplicationEntry::new("Personal", "browser.exe", None)
            .with_arguments(Some("--profile personal"));
        let mut usage = SearchUsage::default();
        usage.record_launch(&personal);
        store.save(&usage).unwrap();
        usage.record_launch(&work);
        usage.record_launch(&work);
        store.save(&usage).unwrap();
        let loaded = store.load().unwrap();
        let catalog = SearchCatalog::new([personal, work]);
        assert_eq!(catalog.search_with_usage("", 2, &loaded)[0].name, "Work");
        assert_eq!(
            fs::read_to_string(&store.path).unwrap(),
            usage.to_json().unwrap() + "\n"
        );
    }

    #[test]
    fn invalid_history_returns_an_error_and_preserves_the_source() {
        let directory = Directory::new();
        let store = SearchUsageStore::new(&directory.0);
        fs::write(&store.path, "broken JSON").unwrap();
        assert!(store.load().is_err());
        assert_eq!(fs::read_to_string(&store.path).unwrap(), "broken JSON");
    }

    #[test]
    fn an_obstructed_destination_reports_failure_without_removing_it() {
        let directory = Directory::new();
        let store = SearchUsageStore::new(&directory.0);
        fs::create_dir(&store.path).unwrap();
        assert!(store.save(&SearchUsage::default()).is_err());
        assert!(store.path.is_dir());
    }
}
