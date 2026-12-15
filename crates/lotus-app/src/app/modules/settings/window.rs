//! Owns the Iced Settings process and its private inherited pipes.

use std::io::{self, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;

use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_settings_protocol::{
    self as protocol, AppPage, AppRequest, MascotPick, Reply, Request, SettingsSnapshot,
    Setup, SetupMode,
};
use lotus_windows::icon_hydrator::{
    HydratedSettingsIcon, SettingsIconRequest, SettingsIconTarget,
};
use lotus_windows::interaction::UiThreadWake;
use lotus_windows::search_catalog::ApplicationCatalogSnapshot;

use super::applications::SettingsApplicationRecord;
use super::apps::AppDraft;
use super::draft::{mascot_selection, settings_snapshot};

pub(in crate::app) type SettingsReplies = SyncSender<Reply>;
type Inbox = Arc<Mutex<Option<Request>>>;

#[derive(Clone, Copy)]
pub(super) enum SetupStage {
    Editing(SetupMode),
    AwaitingRestart,
}

impl SetupStage {
    pub(super) const fn required(self) -> bool {
        matches!(
            self,
            Self::Editing(SetupMode::Required) | Self::AwaitingRestart
        )
    }
}

#[derive(Default)]
pub(super) struct SettingsWindow {
    generation: u64,
    session: Option<Session>,
}

impl SettingsWindow {
    pub(super) fn open(
        &mut self,
        settings: &DockSettings,
        updates_allowed: bool,
        desktop_mode: lotus_settings_protocol::DesktopMode,
        focus: Option<&SettingsApplicationRecord>,
        setup: Option<Setup>,
    ) -> io::Result<bool> {
        if let Some(session) = &mut self.session
            && session.child.try_wait()?.is_none()
            && (setup.is_none() || session.setup.is_some())
            && session.activate(focus)
        {
            return Ok(true);
        }
        self.close();
        let mut session = Session::start(
            settings_snapshot(settings),
            updates_allowed,
            desktop_mode,
            setup,
        )?;
        if focus.is_some() && !session.activate(focus) {
            return Ok(false);
        }
        self.session = Some(session);
        self.generation += 1;
        Ok(true)
    }

    pub(super) fn close(&mut self) {
        self.session = None;
    }

    pub(super) fn foreground_owner(&self) -> Option<lotus_windows::WindowHandle> {
        lotus_windows::activation::foreground_owner(self.session.as_ref()?.child.id())
    }

    pub(super) fn pending(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            session
                .inbox
                .lock()
                .expect("Settings inbox poisoned")
                .is_some()
        })
    }

    pub(super) fn disconnected(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.disconnected.load(Ordering::Acquire))
    }

    pub(super) fn setup_stage(&self) -> Option<SetupStage> {
        self.session.as_ref()?.setup
    }

    pub(super) fn begin_setup_replay(&mut self, applied: &DockSettings) -> bool {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.setup.is_none())
        else {
            return false;
        };
        let started = session.replies.try_send(Reply::SetupStarted(Setup {
            mode: SetupMode::Replay,
            options: applied.setup_options(),
        }));
        if started.is_err() {
            return false;
        }
        session.setup = Some(SetupStage::Editing(SetupMode::Replay));
        session.apps.saved(&applied.application_icon_overrides);
        session.imported_mascot = None;
        true
    }

    pub(super) fn set_setup_stage(&mut self, generation: u64, stage: Option<SetupStage>) {
        if self.generation == generation
            && let Some(session) = &mut self.session
        {
            session.setup = stage;
        }
    }

    pub(super) fn next(&self) -> Option<(u64, Request, SettingsReplies)> {
        let session = self.session.as_ref()?;
        let request = session
            .inbox
            .lock()
            .expect("Settings inbox poisoned")
            .take()?;
        Some((self.generation, request, session.replies.clone()))
    }

    pub(super) fn update_target(&self) -> Option<(u64, &SettingsReplies)> {
        Some((self.generation, &self.session.as_ref()?.replies))
    }

    pub(super) fn pick_mascot(&mut self, directory: &Path) -> MascotPick {
        let Some(session) = &mut self.session else {
            return MascotPick::Unavailable;
        };
        let Some(owner) = lotus_windows::activation::foreground_owner(session.child.id())
        else {
            return MascotPick::Unavailable;
        };
        match super::pickers::pick_mascot_image(owner, directory) {
            Ok(Some(path)) => {
                let selection = mascot_selection(&path);
                session.imported_mascot = Some(path);
                MascotPick::Selected(selection)
            }
            Ok(None) => MascotPick::Canceled,
            Err(error) => {
                lotus_windows::diagnostics::record_message("settings.mascot", &error);
                MascotPick::Failed
            }
        }
    }

    pub(super) fn imported_mascot(&self) -> Option<&str> {
        self.session.as_ref()?.imported_mascot.as_deref()
    }

    pub(super) fn app_request(
        &mut self,
        request: AppRequest,
        settings: &DockSettings,
        catalog: &ApplicationCatalogSnapshot,
        items: &[DockItem],
        directory: &Path,
    ) -> (AppPage, Vec<SettingsIconRequest>) {
        let Some(session) = &mut self.session else {
            return (AppPage::default(), Vec::new());
        };
        let issue = session.apps.request(
            request,
            settings,
            catalog,
            items,
            directory,
            session.child.id(),
        );
        let requests = session
            .apps
            .request_thumbnails(self.generation, catalog, items);
        (session.apps.page(issue), requests)
    }

    pub(super) fn thumbnail(&mut self, result: HydratedSettingsIcon) {
        let SettingsIconTarget { session, row } = result.target;
        if self.generation == session
            && let Some(session) = &mut self.session
        {
            session.apps.thumbnail(row, result);
        }
    }

    pub(super) fn flush_thumbnails(&mut self) {
        if let Some(session) = &mut self.session
            && let Some(thumbnails) = session.apps.drain_thumbnails()
        {
            let _ = session.replies.try_send(Reply::AppThumbnails(thumbnails));
        }
    }

    pub(super) fn merge_app_icons(&self, candidate: &mut DockSettings) {
        if let Some(session) = &self.session {
            candidate.application_icon_overrides =
                session.apps.merged(&candidate.application_icon_overrides);
        }
    }

    pub(super) fn app_icons_saved(&mut self, generation: u64, applied: &DockSettings) {
        if generation == self.generation
            && let Some(session) = &mut self.session
        {
            session.apps.saved(&applied.application_icon_overrides);
        }
    }
}

struct Session {
    child: Child,
    inbox: Inbox,
    replies: SettingsReplies,
    imported_mascot: Option<String>,
    apps: AppDraft,
    setup: Option<SetupStage>,
    disconnected: Arc<AtomicBool>,
}

impl Session {
    fn activate(&mut self, focus: Option<&SettingsApplicationRecord>) -> bool {
        match focus.filter(|_| self.setup.is_none()) {
            Some(record) => self.apps.reveal(record, &self.replies),
            None => !matches!(
                self.replies.try_send(Reply::Activate),
                Err(TrySendError::Disconnected(_))
            ),
        }
    }

    fn start(
        settings: SettingsSnapshot,
        updates_allowed: bool,
        desktop_mode: lotus_settings_protocol::DesktopMode,
        setup: Option<Setup>,
    ) -> io::Result<Self> {
        let executable = std::env::current_exe()?.with_file_name(protocol::EXECUTABLE);
        let child = Command::new(executable)
            .arg(protocol::ARGUMENT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        // A visible app page has at most eight thumbnail updates alongside command replies.
        let (replies, outbound) = mpsc::sync_channel(16);
        let mut session = Self {
            child,
            inbox: Inbox::default(),
            replies,
            imported_mascot: None,
            apps: AppDraft::default(),
            setup: setup.map(|setup| SetupStage::Editing(setup.mode)),
            disconnected: Arc::new(AtomicBool::new(false)),
        };
        let reader = session
            .child
            .stdout
            .take()
            .expect("Settings stdout was piped");
        let mut writer = session
            .child
            .stdin
            .take()
            .expect("Settings stdin was piped");

        thread::Builder::new()
            .name("lotus-settings-writer".into())
            .spawn(move || {
                let opened = Reply::Opened {
                    settings,
                    version: env!("CARGO_PKG_VERSION").into(),
                    updates_allowed,
                    desktop_mode,
                    setup,
                };
                if protocol::write(&mut writer, &opened).is_err() {
                    return;
                }
                for reply in outbound {
                    if protocol::write(&mut writer, &reply).is_err() {
                        break;
                    }
                }
            })?;
        let inbox = Arc::clone(&session.inbox);
        let disconnected = Arc::clone(&session.disconnected);
        let wake = UiThreadWake::settings_persistence();
        thread::Builder::new()
            .name("lotus-settings-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(reader);
                while let Ok(Some(request)) = protocol::read(&mut reader) {
                    let mut pending = inbox.lock().expect("Settings inbox poisoned");
                    if pending.is_some() {
                        break;
                    }
                    *pending = Some(request);
                    drop(pending);
                    let _ = wake.wake();
                }
                disconnected.store(true, Ordering::Release);
                let _ = wake.wake();
            })?;
        Ok(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
