//! Owns the Iced Settings process and its private inherited pipes.

use std::collections::VecDeque;
use std::io::{self, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread;

use lotus_core::application::ApplicationCatalogSnapshot;
use lotus_core::dock::DockItem;
use lotus_core::settings::DockSettings;
use lotus_settings_protocol::{
    self as protocol, AppPage, AppRequest, MascotPick, Reply, Request, SettingsSnapshot,
    SetupOptions,
};
use lotus_windows::applications::activation::foreground_owner;
use lotus_windows::assets::icon_hydrator::{
    HydratedSettingsIcon, SettingsIconRequest, SettingsIconTarget,
};
use lotus_windows::window::interaction::UiThreadWake;

use super::applications::SettingsApplicationRecord;
use super::apps::AppDraft;

pub(crate) type SettingsReplies = SyncSender<Reply>;

// Both pipes belong to one Settings generation. Losing either direction makes
// activation unusable, even if the process and the other pipe are still alive.
#[derive(Default)]
struct Inbox {
    pending: VecDeque<Request>,
    disconnected: bool,
}

impl Inbox {
    fn enqueue(&mut self, request: Request) -> bool {
        // One background Check can overlap one foreground command, including
        // Focus on launch. Reject excess traffic without losing accepted work.
        if self.disconnected || self.pending.len() >= 2 {
            return false;
        }
        self.pending.push_back(request);
        true
    }

    fn drained(&self) -> bool {
        self.disconnected && self.pending.is_empty()
    }
}

fn disconnect(inbox: &Mutex<Inbox>, wake: UiThreadWake) {
    let mut state = inbox.lock().expect("Settings inbox poisoned");
    if !std::mem::replace(&mut state.disconnected, true) {
        drop(state);
        let _ = wake.wake();
    }
}

#[derive(Default)]
pub(super) struct SettingsWindow {
    generation: u64,
    session: Option<Session>,
    reopen: Option<Reopen>,
}

pub(super) struct Reopen {
    pub focus: Option<SettingsApplicationRecord>,
    pub setup: Option<SetupOptions>,
}

impl SettingsWindow {
    pub(super) fn open(
        &mut self,
        settings: &DockSettings,
        updates: protocol::UpdateState,
        desktop_mode: lotus_settings_protocol::DesktopMode,
        focus: Option<&SettingsApplicationRecord>,
        setup: Option<SetupOptions>,
    ) -> io::Result<bool> {
        if let Some(session) = &mut self.session {
            // An exited child may still have a final Apply in stdout. Let the
            // reader reach EOF and the save finish before taking a new snapshot.
            if session.child.try_wait()?.is_none() {
                let disconnected = session
                    .inbox
                    .lock()
                    .expect("Settings inbox poisoned")
                    .disconnected;
                if !disconnected
                    && (setup.is_none() || session.first_run)
                    && session.activate(focus)
                {
                    return Ok(true);
                }
                disconnect(&session.inbox, UiThreadWake::settings_persistence());
            }
            self.reopen = Some(Reopen {
                focus: focus.cloned(),
                setup,
            });
            return Ok(true);
        }
        let mut session = Session::start(settings.into(), updates, desktop_mode, setup)?;
        if focus.is_some() && !session.activate(focus) {
            return Ok(false);
        }
        if setup.is_some() {
            crate::features::dock::preview::prepare(
                settings.clone(),
                session.replies.clone(),
            );
        }
        self.session = Some(session);
        self.generation += 1;
        Ok(true)
    }

    pub(super) fn close(&mut self) -> Option<Reopen> {
        self.session = None;
        self.reopen.take()
    }

    pub(super) fn foreground_owner(&self) -> Option<lotus_windows::WindowHandle> {
        foreground_owner(self.session.as_ref()?.child.id())
    }

    pub(super) fn pending(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            let inbox = session.inbox.lock().expect("Settings inbox poisoned");
            !inbox.pending.is_empty()
        })
    }

    pub(super) fn disconnected(&self) -> bool {
        self.session.as_ref().is_some_and(|session| {
            let inbox = session.inbox.lock().expect("Settings inbox poisoned");
            // An accepted request can race the event loop's earlier pending check.
            inbox.drained()
        })
    }

    pub(super) fn first_run(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.first_run)
    }

    pub(super) fn next(&self) -> Option<(u64, Request, SettingsReplies)> {
        let session = self.session.as_ref()?;
        let request = session
            .inbox
            .lock()
            .expect("Settings inbox poisoned")
            .pending
            .pop_front()?;
        Some((self.generation, request, session.replies.clone()))
    }

    pub(super) fn update_target(&self) -> Option<(u64, &SettingsReplies)> {
        Some((self.generation, &self.session.as_ref()?.replies))
    }

    pub(super) fn pick_mascot(&mut self, directory: &Path) -> MascotPick {
        let Some(session) = &mut self.session else {
            return MascotPick::Unavailable;
        };
        let Some(owner) = foreground_owner(session.child.id()) else {
            return MascotPick::Unavailable;
        };
        match super::pickers::pick_mascot_image(owner, directory) {
            Ok(Some(path)) => {
                let selection = protocol::MascotSelection::custom(&path);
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

    pub(super) fn icons_dirty(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.apps.dirty())
    }

    pub(super) fn merge_app_icons(&self, candidate: &mut DockSettings) {
        if let Some(session) = &self.session
            && session.apps.dirty()
        {
            candidate.application_icon_overrides =
                session.apps.merged(&candidate.application_icon_overrides);
        }
    }

    pub(super) fn app_icons_saved(&mut self, generation: u64, applied: &DockSettings) {
        if generation == self.generation
            && let Some(session) = &mut self.session
            && session.apps.dirty()
        {
            session.apps.saved(&applied.application_icon_overrides);
        }
    }
}

struct Session {
    child: Child,
    inbox: Arc<Mutex<Inbox>>,
    replies: SettingsReplies,
    imported_mascot: Option<String>,
    apps: AppDraft,
    first_run: bool,
}

impl Session {
    fn activate(&mut self, focus: Option<&SettingsApplicationRecord>) -> bool {
        match focus.filter(|_| !self.first_run) {
            Some(record) => self.apps.reveal(record, &self.replies),
            None => !matches!(
                self.replies.try_send(Reply::Activate),
                Err(TrySendError::Disconnected(_))
            ),
        }
    }

    fn start(
        settings: SettingsSnapshot,
        updates: protocol::UpdateState,
        desktop_mode: lotus_settings_protocol::DesktopMode,
        setup: Option<SetupOptions>,
    ) -> io::Result<Self> {
        let executable = std::env::current_exe()?.with_file_name(protocol::EXECUTABLE);
        let executable = if desktop_mode == protocol::DesktopMode::Shell {
            lotus_windows::update::settings_payload(&executable)
        } else {
            executable
        };
        let child = Command::new(executable)
            .arg(protocol::ARGUMENT)
            .args(setup.is_some().then_some(protocol::FIRST_RUN))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        // A visible app page has at most eight thumbnail updates alongside command replies.
        // Reserve room for the terminal reply even if the writer stalls for the
        // entire download. Each integer percentage is sent at most once.
        let (replies, outbound) = mpsc::sync_channel(16 + 100);
        let mut session = Self {
            child,
            inbox: Arc::default(),
            replies,
            imported_mascot: None,
            apps: AppDraft::default(),
            first_run: setup.is_some(),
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

        let wake = UiThreadWake::settings_persistence();
        let inbox = Arc::clone(&session.inbox);
        thread::Builder::new()
            .name("lotus-settings-writer".into())
            .spawn(move || {
                let opened = Reply::Opened {
                    settings,
                    version: env!("CARGO_PKG_VERSION").to_owned(),
                    updates,
                    desktop_mode,
                    welcome_repair: desktop_mode == protocol::DesktopMode::Shell
                        && lotus_windows::desktop::host::setup::needs_welcome_repair(),
                    setup,
                };
                for reply in std::iter::once(opened).chain(outbound) {
                    if protocol::write(&mut writer, &reply).is_err() {
                        disconnect(&inbox, wake);
                        break;
                    }
                }
            })?;
        let inbox = Arc::clone(&session.inbox);
        thread::Builder::new()
            .name("lotus-settings-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(reader);
                while let Ok(Some(request)) = protocol::read(&mut reader) {
                    let mut state = inbox.lock().expect("Settings inbox poisoned");
                    if !state.enqueue(request) {
                        break;
                    }
                    drop(state);
                    let _ = wake.wake();
                }
                disconnect(&inbox, wake);
            })?;
        Ok(session)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Windows completes termination asynchronously. Never block the dock
        // on outstanding child I/O or wait indefinitely after a failed kill.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
    }
}
