use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use lotus_settings_protocol::{AppIssue, MascotPick, MascotSelection};
use lotus_windows::WindowHandle;
use lotus_windows::assets::image_picker::choose_image;
use lotus_windows::diagnostics::record_error;
use lotus_windows::window::interaction::UiThreadWake;

use super::apps::AppDraft;

#[derive(Default)]
pub(super) struct ImageDraft {
    pub(super) apps: AppDraft,
    pub(super) imported_mascot: Option<String>,
    pending: Option<Import>,
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Mascot,
    Icon(u64),
}

struct Import {
    generation: u64,
    target: Target,
    result: Receiver<Result<String, ()>>,
}

#[derive(Clone, Copy)]
pub(super) enum Response {
    Mascot(MascotPick),
    Apps(Option<AppIssue>),
}

impl ImageDraft {
    pub(super) fn apps_for_request(&mut self) -> &mut AppDraft {
        // A later Apps request supersedes the outstanding page reply, including
        // Restore and Revert, which can leave the same row key visible.
        self.pending
            .take_if(|job| matches!(job.target, Target::Icon(_)));
        &mut self.apps
    }

    // Only the native dialog needs the foreground owner and its apartment.
    // The receiver belongs to this Settings session, never to the worker.
    pub(super) fn pick(
        &mut self,
        generation: u64,
        target: Target,
        owner: Option<WindowHandle>,
        directory: &Path,
    ) -> Option<Response> {
        let Some(owner) = owner.filter(|_| self.pending.is_none()) else {
            return Some(match target {
                Target::Mascot => Response::Mascot(MascotPick::Unavailable),
                Target::Icon(_) => Response::Apps(Some(AppIssue::PickerUnavailable)),
            });
        };
        let source = match choose_image(owner) {
            Ok(Some(source)) => source,
            Ok(None) => {
                return Some(match target {
                    Target::Mascot => Response::Mascot(MascotPick::Canceled),
                    Target::Icon(_) => Response::Apps(None),
                });
            }
            Err(error) => {
                record_error("settings.image_picker", &error);
                return Some(target.failed());
            }
        };

        let directory = directory.to_owned();
        let wake = UiThreadWake::settings_persistence();
        let (sender, result) = mpsc::channel();
        if let Err(error) = thread::Builder::new()
            .name("lotus-settings-image".into())
            .spawn(move || {
                let stored = match target {
                    Target::Mascot => {
                        lotus_assets::import_custom_image(&source, &directory)
                    }
                    Target::Icon(_) => {
                        lotus_assets::import_application_icon(&source, &directory)
                    }
                }
                .map(|path| path.to_string_lossy().into_owned())
                .map_err(|error| record_error("settings.image_import", &error));
                if sender.send(stored).is_ok() {
                    let _ = wake.wake();
                }
            })
        {
            record_error("settings.image_worker", &error);
            return Some(target.failed());
        }
        self.pending = Some(Import {
            generation,
            target,
            result,
        });
        None
    }

    pub(super) fn drain(&mut self, generation: u64) -> Option<Response> {
        let pending = self.pending.as_ref()?;
        if pending.generation != generation {
            self.pending = None;
            return None;
        }
        let target = pending.target;
        let result = match pending.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(()),
        };
        self.pending = None;
        let Ok(path) = result else {
            return Some(target.failed());
        };
        Some(match target {
            Target::Mascot => {
                let selection = MascotSelection::custom(&path);
                self.imported_mascot = Some(path);
                Response::Mascot(MascotPick::Selected(selection))
            }
            Target::Icon(key) => Response::Apps(self.apps.import_icon(key, path).err()),
        })
    }
}

impl Target {
    fn failed(self) -> Response {
        match self {
            Self::Mascot => Response::Mascot(MascotPick::Failed),
            Self::Icon(_) => Response::Apps(Some(AppIssue::ImportFailed)),
        }
    }
}
