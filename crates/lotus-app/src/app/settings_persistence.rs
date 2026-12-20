use std::cell::Cell;
use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use lotus_core::settings::{DockSettings, PreparedSettings, SettingsReset, SettingsStore};
use lotus_windows::interaction::UiThreadWake;

use crate::app::AppError;
use crate::app::modules::settings::SettingsReplies;

#[derive(Clone, Debug)]
pub(super) enum SettingsSaveReason {
    Apply {
        generation: u64,
        replies: SettingsReplies,
    },
    Setup {
        replies: SettingsReplies,
    },
    Reorder,
    Pin,
}

enum Write {
    Save {
        reason: SettingsSaveReason,
        settings: PreparedSettings,
    },
    Reset(SettingsReplies),
}

pub(super) enum PersistenceCompletion {
    Saved {
        reason: SettingsSaveReason,
        settings: PreparedSettings,
    },
    SaveFailed {
        reason: SettingsSaveReason,
        error: String,
    },
    Reset {
        replies: SettingsReplies,
        result: Result<Box<SettingsReset>, String>,
    },
}

impl Write {
    fn execute(self, store: &SettingsStore) -> PersistenceCompletion {
        match self {
            Self::Save { reason, settings } => match store.save_prepared(&settings) {
                Ok(()) => PersistenceCompletion::Saved { reason, settings },
                Err(error) => PersistenceCompletion::SaveFailed {
                    reason,
                    error: error.to_string(),
                },
            },
            Self::Reset(replies) => PersistenceCompletion::Reset {
                replies,
                result: store
                    .reset()
                    .map(Box::new)
                    .map_err(|error| error.to_string()),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PersistenceRequestError {
    Busy,
    Unavailable,
    RestartRequired,
}

impl PersistenceRequestError {
    pub(super) const fn message(self) -> &'static str {
        match self {
            Self::Busy => {
                "Lotus is still saving another settings change. Try again in a moment."
            }
            Self::Unavailable => {
                "Lotus's settings saver is unavailable. Restart Lotus before trying again."
            }
            Self::RestartRequired => "Restart Lotus to finish resetting its settings.",
        }
    }
}

enum WorkerCommand {
    Write { id: u64, operation: Write },
    Shutdown { acknowledgement: Sender<()> },
}

struct WorkerCompletion {
    id: u64,
    outcome: PersistenceCompletion,
}

#[derive(Clone, Copy)]
enum WriteState {
    Idle,
    Pending(u64),
    RestartRequired,
}

/// Serializes Lotus's durable settings writes without making the UI wait for disk.
pub(super) struct SettingsPersistence {
    store: SettingsStore,
    commands: Sender<WorkerCommand>,
    completions: Receiver<WorkerCompletion>,
    state: Cell<WriteState>,
    next_id: Cell<u64>,
    worker: Option<JoinHandle<()>>,
}

impl SettingsPersistence {
    pub(super) fn new(store: SettingsStore) -> Result<Self, AppError> {
        let worker_store = store.clone();
        let wake = UiThreadWake::settings_persistence();
        let (commands, command_receiver) = mpsc::channel();
        let (completion_sender, completions) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("lotus-settings-persistence".into())
            .spawn(move || {
                run_worker(&worker_store, &command_receiver, &completion_sender, wake);
            })
            .map_err(AppError::SettingsPersistenceWorker)?;

        Ok(Self {
            store,
            commands,
            completions,
            state: Cell::new(WriteState::Idle),
            next_id: Cell::new(0),
            worker: Some(worker),
        })
    }

    pub(super) fn directory(&self) -> &Path {
        self.store.directory()
    }

    pub(super) fn has_pending_operation(&self) -> bool {
        matches!(self.state.get(), WriteState::Pending(_))
    }

    pub(super) fn request_save(
        &self,
        reason: SettingsSaveReason,
        settings: PreparedSettings,
    ) -> Result<(), PersistenceRequestError> {
        self.request(Write::Save { reason, settings })
    }

    pub(super) fn request_reset(
        &self,
        origin: SettingsReplies,
    ) -> Result<(), PersistenceRequestError> {
        self.request(Write::Reset(origin))
    }

    pub(super) fn restart_required(&self) -> bool {
        matches!(self.state.get(), WriteState::RestartRequired)
    }

    pub(super) fn drain_completion(&self) -> Option<PersistenceCompletion> {
        let completion = self.completions.try_recv().ok()?;
        if !matches!(self.state.get(), WriteState::Pending(id) if id == completion.id) {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_completion_mismatch",
                "discarded an out-of-order settings persistence completion",
            );
            return None;
        }
        self.state.set(
            if matches!(
                completion.outcome,
                PersistenceCompletion::Reset { result: Ok(_), .. }
            ) {
                WriteState::RestartRequired
            } else {
                WriteState::Idle
            },
        );
        lotus_windows::diagnostics::record_diagnostic(
            "settings.persistence_completion",
            &format!("operation_id={}", completion.id),
        );
        Some(completion.outcome)
    }

    pub(super) fn export(
        &self,
        settings: &DockSettings,
        destination: &Path,
    ) -> Result<(), AppError> {
        self.store.export(settings, destination)?;
        Ok(())
    }

    pub(super) fn validate_export_destination(
        &self,
        destination: &Path,
    ) -> Result<(), AppError> {
        self.store.validate_export_destination(destination)?;
        Ok(())
    }

    fn request(&self, operation: Write) -> Result<(), PersistenceRequestError> {
        if self.restart_required() {
            return Err(PersistenceRequestError::RestartRequired);
        }
        if self.has_pending_operation() {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_busy",
                "rejected an overlapping durable settings mutation while another write was in flight",
            );
            return Err(PersistenceRequestError::Busy);
        }
        let id = self.next_id.get().wrapping_add(1);
        let command = WorkerCommand::Write { id, operation };
        if self.commands.send(command).is_err() {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_worker_unavailable",
                "settings persistence worker was unavailable before a write could start",
            );
            return Err(PersistenceRequestError::Unavailable);
        }
        self.next_id.set(id);
        self.state.set(WriteState::Pending(id));
        Ok(())
    }
}

impl Drop for SettingsPersistence {
    fn drop(&mut self) {
        const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

        if self.has_pending_operation() {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_shutdown_pending",
                "waiting briefly for an accepted settings write before Lotus exits",
            );
        }

        let (acknowledgement, acknowledged) = mpsc::channel();
        if self
            .commands
            .send(WorkerCommand::Shutdown { acknowledgement })
            .is_err()
        {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_shutdown_worker_unavailable",
                "settings persistence worker was unavailable during shutdown",
            );
            join_worker(&mut self.worker);
            return;
        }
        if acknowledged.recv_timeout(SHUTDOWN_WAIT).is_err() {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_shutdown_timeout",
                "Lotus exited before the settings persistence worker confirmed shutdown",
            );
            return;
        }
        join_worker(&mut self.worker);
    }
}

fn join_worker(worker: &mut Option<JoinHandle<()>>) {
    if let Some(worker) = worker.take()
        && worker.join().is_err()
    {
        lotus_windows::diagnostics::record_message(
            "settings.persistence_shutdown_panicked",
            "settings persistence worker panicked during shutdown",
        );
    }
}

fn run_worker(
    store: &SettingsStore,
    commands: &Receiver<WorkerCommand>,
    completions: &Sender<WorkerCompletion>,
    wake: UiThreadWake,
) {
    while let Ok(command) = commands.recv() {
        let (id, outcome) = match command {
            WorkerCommand::Write { id, operation } => (id, operation.execute(store)),
            WorkerCommand::Shutdown { acknowledgement } => {
                let _sent = acknowledgement.send(());
                return;
            }
        };
        if completions.send(WorkerCompletion { id, outcome }).is_err() {
            return;
        }
        if !wake.wake() {
            lotus_windows::diagnostics::record_message(
                "settings.persistence_wake_failed",
                "settings persistence completed without a UI wake",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use super::*;

    fn completion(worker: &SettingsPersistence) -> PersistenceCompletion {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = worker.drain_completion() {
                return result;
            }
            assert!(Instant::now() < deadline, "settings worker timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn writes_serialize_until_acknowledged_and_reset_blocks_until_restart() {
        let directory = std::env::temp_dir().join(format!(
            "lotus-persistence-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = SettingsStore::new(&directory);
        let worker = SettingsPersistence::new(store.clone()).unwrap();
        let (replies, _receiver) = mpsc::sync_channel(1);

        // A file in place of the profile directory forces a real write failure.
        std::fs::write(&directory, b"occupied").unwrap();
        worker
            .request_save(
                SettingsSaveReason::Reorder,
                PreparedSettings::new(DockSettings::default()),
            )
            .unwrap();
        assert!(matches!(
            completion(&worker),
            PersistenceCompletion::SaveFailed {
                reason: SettingsSaveReason::Reorder,
                ..
            }
        ));
        std::fs::remove_file(&directory).unwrap();

        // A failed reset must release the slot without requiring a restart.
        worker.request_reset(replies.clone()).unwrap();
        assert!(matches!(
            completion(&worker),
            PersistenceCompletion::Reset { result: Err(_), .. }
        ));

        let candidate = PreparedSettings::new(DockSettings {
            icon_size: u32::MAX,
            ..DockSettings::default()
        });
        worker
            .request_save(SettingsSaveReason::Pin, candidate)
            .unwrap();
        assert_eq!(
            worker.request_reset(replies.clone()),
            Err(PersistenceRequestError::Busy)
        );
        let PersistenceCompletion::Saved { settings, .. } = completion(&worker) else {
            panic!("save failed");
        };
        assert_eq!(
            settings.settings().icon_size,
            lotus_core::settings::TaskbarOptions::ICON_SIZE.1
        );
        assert_eq!(&store.load().unwrap().settings, settings.settings());
        let before = std::fs::read(store.settings_path()).unwrap();
        worker.request_reset(replies.clone()).unwrap();
        let PersistenceCompletion::Reset {
            result: Ok(reset), ..
        } = completion(&worker)
        else {
            panic!("reset failed");
        };
        assert_eq!(std::fs::read(reset.backup_path).unwrap(), before);
        assert_eq!(
            worker.request_save(SettingsSaveReason::Reorder, settings),
            Err(PersistenceRequestError::RestartRequired)
        );
        drop(worker);

        let restarted = SettingsPersistence::new(store.clone()).unwrap();
        assert!(!restarted.restart_required());
        assert_eq!(
            store.load().unwrap().settings,
            DockSettings::default().normalized()
        );
        drop(restarted);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
