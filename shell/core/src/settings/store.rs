use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lotus_framework_storage::{JsonError, JsonFile, JsonFormat, WriteMode, write_atomic};
use thiserror::Error;

use super::codec::{
    SettingsDecodeError, apply_settings_migrations, decode_settings_document,
};
use super::model::DockSettings;

/// The worker writes this exact value. Only a successful write may be published.
#[derive(Debug)]
pub struct PreparedSettings(Box<DockSettings>);

impl PreparedSettings {
    pub fn new(settings: DockSettings) -> Self {
        Self(Box::new(settings.normalized()))
    }

    pub fn settings(&self) -> &DockSettings {
        &self.0
    }

    pub fn into_settings(self) -> DockSettings {
        *self.0
    }
}

#[derive(Debug, Error)]
pub enum SettingsStoreError {
    #[error("could not {operation} `{path}`: {source}")]
    Io {
        operation: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not encode Lotus settings: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("the export destination `{path}` is the active Lotus settings file")]
    ExportAliasesLiveSettings { path: PathBuf },
    #[error("could not resolve settings path `{path}`")]
    InvalidPath { path: PathBuf },
    #[error("the system clock could not create a settings backup timestamp: {0}")]
    Clock(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsLoadSource {
    CreatedDefaults,
    Existing,
    Migrated {
        backup_path: PathBuf,
        from_version: u32,
        to_version: u32,
    },
    RecoveredInvalid {
        backup_path: PathBuf,
        error: SettingsDecodeError,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsLoad {
    pub settings: DockSettings,
    pub source: SettingsLoadSource,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsReset {
    pub settings: DockSettings,
    pub backup_path: PathBuf,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsStore {
    directory: PathBuf,
}

impl SettingsStore {
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    #[must_use]
    pub fn settings_path(&self) -> PathBuf {
        self.directory.join("settings.json")
    }

    pub fn load(&self) -> Result<SettingsLoad, SettingsStoreError> {
        self.ensure_directory()?;
        let path = self.settings_path();

        if !path.exists() {
            return self.create_defaults();
        }

        let source_bytes = fs::read(&path)
            .map_err(|error| store_io("read settings from", &path, error))?;
        let source = std::str::from_utf8(&source_bytes).map_err(SettingsDecodeError::from);

        match source.and_then(decode_settings_document) {
            Ok(decoded) => self.finish_valid_load(&source_bytes, decoded),
            Err(error) => self.recover_invalid(&source_bytes, error),
        }
    }

    pub fn save(&self, settings: &DockSettings) -> Result<(), SettingsStoreError> {
        self.save_prepared(&PreparedSettings::new(settings.clone()))
    }

    pub fn save_prepared(
        &self,
        prepared: &PreparedSettings,
    ) -> Result<(), SettingsStoreError> {
        self.ensure_directory()?;
        Self::write_settings(&self.settings_path(), prepared.settings(), "settings")
    }

    pub fn export(
        &self,
        settings: &DockSettings,
        destination: &Path,
    ) -> Result<(), SettingsStoreError> {
        self.validate_export_destination(destination)?;

        Self::write_settings(
            destination,
            &settings.clone().normalized(),
            "exported settings",
        )
    }

    pub fn validate_export_destination(
        &self,
        destination: &Path,
    ) -> Result<(), SettingsStoreError> {
        if paths_alias(destination, &self.settings_path())? {
            return Err(SettingsStoreError::ExportAliasesLiveSettings {
                path: destination.to_owned(),
            });
        }
        Ok(())
    }

    pub fn reset(&self) -> Result<SettingsReset, SettingsStoreError> {
        self.ensure_directory()?;
        let settings_path = self.settings_path();
        let source = fs::read(&settings_path)
            .map_err(|error| store_io("read settings from", &settings_path, error))?;
        let backup_path = self.backup("reset", &source)?;

        let settings = DockSettings::default().normalized();
        Self::write_settings(&settings_path, &settings, "reset settings")?;

        Ok(SettingsReset {
            settings,
            backup_path,
        })
    }

    fn create_defaults(&self) -> Result<SettingsLoad, SettingsStoreError> {
        let settings = DockSettings::default().normalized();
        Self::write_settings(&self.settings_path(), &settings, "settings")?;

        Ok(SettingsLoad {
            settings,
            source: SettingsLoadSource::CreatedDefaults,
        })
    }

    fn finish_valid_load(
        &self,
        source: &[u8],
        mut decoded: super::codec::DecodedSettings,
    ) -> Result<SettingsLoad, SettingsStoreError> {
        let from_version = decoded.source_schema_version;
        let migrated = apply_settings_migrations(&mut decoded);
        if migrated {
            let to_version = decoded.settings.schema_version;
            let backup_path = self.backup(
                &format!("pre-migration-v{from_version}-to-v{to_version}"),
                source,
            )?;
            Self::write_settings(&self.settings_path(), &decoded.settings, "settings")?;

            return Ok(SettingsLoad {
                settings: decoded.settings,
                source: SettingsLoadSource::Migrated {
                    backup_path,
                    from_version,
                    to_version,
                },
            });
        }

        Ok(SettingsLoad {
            settings: decoded.settings,
            source: SettingsLoadSource::Existing,
        })
    }

    fn recover_invalid(
        &self,
        source: &[u8],
        error: SettingsDecodeError,
    ) -> Result<SettingsLoad, SettingsStoreError> {
        let backup_path = self.backup("invalid", source)?;

        let settings = DockSettings::default().normalized();
        Self::write_settings(&self.settings_path(), &settings, "settings")?;

        Ok(SettingsLoad {
            settings,
            source: SettingsLoadSource::RecoveredInvalid { backup_path, error },
        })
    }

    fn ensure_directory(&self) -> Result<(), SettingsStoreError> {
        fs::create_dir_all(&self.directory).map_err(|error| {
            store_io("create settings directory at", &self.directory, error)
        })
    }

    fn write_settings(
        path: &Path,
        settings: &DockSettings,
        description: &'static str,
    ) -> Result<(), SettingsStoreError> {
        JsonFile::new(path)
            .write(settings, JsonFormat::PrettyLine, WriteMode::Replace)
            .map_err(|error| match error {
                JsonError::Io(error) => store_io(description, path, error),
                JsonError::Json(error) => SettingsStoreError::Encode(error),
            })
    }

    fn backup(&self, kind: &str, source: &[u8]) -> Result<PathBuf, SettingsStoreError> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| SettingsStoreError::Clock(error.to_string()))?;
        let stem = format!(
            "settings.json.{kind}-{}-{:09}.bak",
            timestamp.as_secs(),
            timestamp.subsec_nanos()
        );
        let mut candidate = self.directory.join(&stem);
        let mut suffix = 1_u64;
        loop {
            match write_atomic(&candidate, WriteMode::CreateNew, |file| {
                file.write_all(source)
            }) {
                Ok(()) => return Ok(candidate),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    candidate = self.directory.join(format!("{stem}.{suffix}"));
                    suffix += 1;
                }
                Err(error) => {
                    return Err(store_io("back up settings to", &candidate, error));
                }
            }
        }
    }
}

fn paths_alias(left: &Path, right: &Path) -> Result<bool, SettingsStoreError> {
    let left = canonical_path(left)?;
    let right = canonical_path(right)?;
    Ok(left
        .to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy()))
}

fn canonical_path(path: &Path) -> Result<PathBuf, SettingsStoreError> {
    let absolute = std::path::absolute(path)
        .map_err(|error| store_io("resolve settings path", path, error))?;
    if absolute.exists() {
        return absolute
            .canonicalize()
            .map_err(|error| store_io("resolve settings path", &absolute, error));
    }

    let parent = absolute
        .parent()
        .ok_or_else(|| SettingsStoreError::InvalidPath {
            path: absolute.clone(),
        })?;
    let parent = parent
        .canonicalize()
        .map_err(|error| store_io("resolve settings directory", parent, error))?;
    let file_name =
        absolute
            .file_name()
            .ok_or_else(|| SettingsStoreError::InvalidPath {
                path: absolute.clone(),
            })?;
    Ok(parent.join(file_name))
}

fn store_io(operation: &'static str, path: &Path, source: io::Error) -> SettingsStoreError {
    SettingsStoreError::Io {
        operation,
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_and_recovery_back_up_original_bytes_and_reload_cleanly() {
        let directory = std::env::temp_dir().join(format!(
            "lotus-migration-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = SettingsStore::new(&directory);
        fs::create_dir(&directory).unwrap();
        let legacy = br#"{ "IconSize": 12, "myExtension": true, }"#;
        fs::write(store.settings_path(), legacy).unwrap();
        let migrated = store.load().unwrap();
        let SettingsLoadSource::Migrated { backup_path, .. } = migrated.source else {
            panic!("expected legacy migration");
        };
        assert_eq!(fs::read(&backup_path).unwrap(), legacy);
        assert_eq!(migrated.settings.extra_fields["myExtension"], true);
        let loaded = store.load().unwrap();
        assert_eq!(loaded.source, SettingsLoadSource::Existing);
        assert_eq!(loaded.settings, migrated.settings);

        let second = br#"{ "IconSize": 24, "myExtension": false, }"#;
        fs::write(store.settings_path(), second).unwrap();
        let SettingsLoadSource::Migrated {
            backup_path: other, ..
        } = store.load().unwrap().source
        else {
            panic!("expected second legacy migration");
        };
        assert_ne!(backup_path, other);
        assert_eq!(fs::read(backup_path).unwrap(), legacy);
        assert_eq!(fs::read(other).unwrap(), second);

        let invalid = [0xff, 0xfe, 0x00];
        fs::write(store.settings_path(), invalid).unwrap();
        let recovered = store.load().unwrap();
        let SettingsLoadSource::RecoveredInvalid { backup_path, .. } = recovered.source
        else {
            panic!("expected invalid file recovery");
        };
        assert_eq!(fs::read(backup_path).unwrap(), invalid);
        assert_eq!(recovered.settings, DockSettings::default().normalized());
        assert_eq!(store.load().unwrap().settings, recovered.settings);
        fs::remove_dir_all(directory).unwrap();
    }
}
