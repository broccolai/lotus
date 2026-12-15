#![windows_subsystem = "windows"]
#![forbid(unsafe_code)]

mod apps;
mod connection;
mod dock_appearance;
mod general;
mod setup;
mod shell_settings;
mod support;
mod updates;
mod view;
mod workspace;

use iced::{Subscription, Task, Theme, window};
use lotus_framework_ui::{about, desktop, theme};
use lotus_settings_protocol::{
    self as preview, AppRequest, GeneralOptions, MascotPick, MascotSelection, Reply,
    Request, SearchOptions, SettingsChange, SettingsSnapshot, SetupOutcome, StatusOptions,
    SupportAction, SupportOutcome, TaskbarOptions, UpdateAction, UpdateOutcome,
};

use crate::dock_appearance::{Draft, Edit};
use crate::shell_settings::{SearchEdit, StatusEdit, TaskbarEdit};

const ACTIVE_SETTINGS_PAGE: &str = "lotus-active-settings-page";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Page {
    #[default]
    General,
    Appearance,
    Taskbar,
    Status,
    Search,
    Apps,
    About,
    Support,
}

impl Page {
    const fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Taskbar => "Taskbar",
            Self::Status => "Status",
            Self::Search => "Search",
            Self::Apps => "Apps",
            Self::About => "About",
            Self::Support => "Support",
        }
    }
}

#[derive(Clone, Debug)]
enum Message {
    Page(Page),
    Edit(Edit),
    General(general::Edit),
    Taskbar(TaskbarEdit),
    Status(StatusEdit),
    Search(SearchEdit),
    Apps(apps::Event),
    Update(about::Event),
    FromDock(Option<Reply>),
    Apply,
    Revert,
    Support(support::Event),
    Setup(setup::Event),
    Opened(window::Id),
    Backdrop(bool),
    Drag,
    Close,
    CheckUpdates,
    CloseWindow(window::Id),
    CancelClose,
    DiscardAndClose,
    SendFailed,
    Sent,
}

struct Session {
    saved: SettingsSnapshot,
    draft: Draft,
    general: GeneralOptions,
    mascot: MascotSelection,
    taskbar: TaskbarOptions,
    status: StatusOptions,
    search: SearchOptions,
    apps: apps::State,
    pending: Option<Pending>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Pending {
    Save,
    PickMascot,
    Apps,
    Update(UpdateAction),
    Support(SupportAction),
    Setup,
}

impl Session {
    fn new(saved: SettingsSnapshot) -> Self {
        Self {
            draft: Draft::new(saved.appearance.clone()),
            general: saved.general,
            mascot: saved.mascot,
            taskbar: saved.taskbar,
            status: saved.status,
            search: saved.search,
            apps: apps::State::default(),
            saved,
            pending: None,
        }
    }

    fn proposed(&self) -> SettingsSnapshot {
        SettingsSnapshot {
            general: self.general,
            mascot: self.mascot,
            appearance: self.draft.value.clone(),
            taskbar: self.taskbar,
            status: self.status,
            search: self.search,
        }
    }

    fn replace_draft(&mut self, proposed: SettingsSnapshot) {
        self.draft = Draft::new(proposed.appearance);
        self.general = proposed.general;
        self.mascot = proposed.mascot;
        self.taskbar = proposed.taskbar;
        self.status = proposed.status;
        self.search = proposed.search;
    }

    fn has_changes(&self) -> bool {
        self.draft.value != self.saved.appearance
            || self.general != self.saved.general
            || self.mascot != self.saved.mascot
            || self.taskbar != self.saved.taskbar
            || self.status != self.saved.status
            || self.search != self.saved.search
            || self.apps.is_dirty()
    }

    fn requires_restart(&self) -> bool {
        self.saved.general.requires_restart_to(self.general)
            || self.saved.taskbar.requires_restart_to(self.taskbar)
    }

    fn can_apply(&self) -> bool {
        self.pending.is_none() && !self.draft.editing_color() && self.has_changes()
    }

    fn can_revert(&self) -> bool {
        self.pending.is_none() && (self.draft.editing_color() || self.has_changes())
    }

    fn edit_general(&mut self, edit: general::Edit) -> Option<Request> {
        use general::Edit;

        match edit {
            Edit::StartWithWindows(value) => self.general.start_with_windows = value,
            Edit::UnpinnedApps(value) => self.general.show_unpinned_running_apps = value,
            Edit::AltTab(value) => self.general.alt_tab_enabled = value,
            Edit::Badges(value) => self.general.notification_badge_style = value,
            Edit::Channel(value) => self.general.update_channel = value,
            Edit::RestoreImage => self.mascot = MascotSelection::Default,
            Edit::ChooseImage => {
                self.pending = Some(Pending::PickMascot);
                return Some(Request::ChooseMascot);
            }
        }
        None
    }

    fn send_apps(&mut self, request: AppRequest) -> Task<Message> {
        self.pending = Some(Pending::Apps);
        send(Request::Apps(request))
    }
}

#[derive(Default)]
struct Settings {
    desktop_mode: lotus_settings_protocol::DesktopMode,
    backdrop: bool,
    page: Page,
    version: String,
    session: Option<Session>,
    updates: Option<updates::Updates>,
    notice: Option<&'static str>,
    support: support::State,
    setup: Option<setup::Wizard>,
    confirm_close: Option<window::Id>,
}

impl Settings {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::FromDock(reply) => return self.receive(reply),
            Message::SendFailed => return self.receive(None),
            Message::Opened(id) => {
                return window::run(id, |window| {
                    Message::Backdrop(lotus_window_material::attach(window))
                });
            }
            Message::Backdrop(available) => self.backdrop = available,
            Message::Drag => return window::oldest().and_then(window::drag),
            Message::Close => {
                return window::oldest()
                    .and_then(|id| Task::done(Message::CloseWindow(id)));
            }
            Message::CloseWindow(id) => return self.request_close(id),
            Message::CancelClose => self.confirm_close = None,
            Message::DiscardAndClose => {
                return self
                    .confirm_close
                    .take()
                    .map_or_else(Task::none, window::close);
            }
            _ if self.confirm_close.is_some() => return Task::none(),
            Message::Setup(event) => return self.setup_action(event),
            _ if self.setup.is_some() => return Task::none(),
            Message::CheckUpdates if !self.support.restart_required() => {
                let navigate = self.select_page(Page::About);
                let check = self.update(Message::Update(about::Event::Update(
                    lotus_framework_ui::updates::Action::Check,
                )));
                return Task::batch([navigate, check]);
            }
            Message::Page(page) => return self.select_page(page),
            Message::Apps(apps::Event::Query(query)) => {
                if let Some(session) = &mut self.session {
                    session.apps.set_query(query);
                }
                return self.search_apps();
            }
            Message::Support(event) => return self.support_action(event),
            Message::Sent => {}
            message => {
                let Some(session) = self.session.as_mut().filter(|session| {
                    session.pending.is_none() && !self.support.restart_required()
                }) else {
                    return Task::none();
                };
                match message {
                    Message::Edit(event) => {
                        return session.draft.edit(event).map(Message::Edit);
                    }
                    Message::General(edit) => {
                        if let Some(request) = session.edit_general(edit) {
                            self.notice = None;
                            return send(request);
                        }
                    }
                    Message::Taskbar(edit) => edit.apply(&mut session.taskbar),
                    Message::Status(edit) => edit.apply(&mut session.status),
                    Message::Search(edit) => edit.apply(&mut session.search),
                    Message::Apps(event) => {
                        if let Some(request) = session.apps.action(&event) {
                            return session.send_apps(request);
                        }
                    }
                    Message::Update(event) => {
                        let has_changes = session.has_changes();
                        if let Some(action) = self
                            .updates
                            .as_mut()
                            .and_then(|updates| updates.action(event, has_changes))
                        {
                            session.pending = Some(Pending::Update(action));
                            return send(Request::Update(action));
                        }
                    }
                    Message::Apply if session.can_apply() => {
                        session.pending = Some(Pending::Save);
                        self.notice = None;
                        return send(Request::Apply(Box::new(SettingsChange {
                            baseline: session.saved.clone(),
                            next: session.proposed(),
                        })));
                    }
                    Message::Revert => {
                        session.replace_draft(session.saved.clone());
                        self.notice = None;
                        if session.apps.is_dirty() {
                            return session.send_apps(AppRequest::Revert);
                        }
                    }
                    _ => {}
                }
            }
        }
        Task::none()
    }

    fn request_close(&mut self, id: window::Id) -> Task<Message> {
        if self.confirm_close.is_some()
            || self.setup.as_ref().is_some_and(setup::Wizard::required)
        {
            return Task::none();
        }
        if let Some(session) = &self.session {
            if session.pending == Some(Pending::Save) {
                return Task::none();
            }
            if self.setup.is_none()
                && (session.has_changes() || session.draft.editing_color())
            {
                self.confirm_close = Some(id);
                return Task::none();
            }
        }
        window::close(id)
    }

    fn select_page(&mut self, page: Page) -> Task<Message> {
        if self.support.restart_required() && page != Page::Support {
            return Task::none();
        }
        if page != Page::Support {
            self.support.cancel();
        }
        let changed = self.page != page;
        self.page = page;
        if let Some(session) = &mut self.session {
            if page != Page::Appearance {
                session.draft.close_editors();
            }
            if changed && page == Page::Apps {
                session.apps.refresh();
            }
        }
        self.search_apps()
    }

    fn support_action(&mut self, event: support::Event) -> Task<Message> {
        if self.page == Page::Support
            && let Some(session) = &mut self.session
            && session.pending.is_none()
            && let Some(action) = self.support.action(event, session.can_revert())
        {
            session.pending = Some(Pending::Support(action));
            return send(Request::Support(action));
        }
        Task::none()
    }

    fn setup_action(&mut self, event: setup::Event) -> Task<Message> {
        if let Some(session) = &mut self.session
            && session.pending.is_none()
            && let Some(setup) = &mut self.setup
            && let Some(action) = setup.update(event)
        {
            session.pending = Some(Pending::Setup);
            return send(Request::Setup(action));
        }
        Task::none()
    }

    fn search_apps(&mut self) -> Task<Message> {
        if self.setup.is_none()
            && self.page == Page::Apps
            && let Some(session) = &mut self.session
            && session.pending.is_none()
            && let Some(request) = session.apps.next_request()
        {
            return session.send_apps(request);
        }
        Task::none()
    }

    fn receive(&mut self, reply: Option<Reply>) -> Task<Message> {
        match reply {
            Some(Reply::Activate) => {
                return raise_window();
            }
            Some(Reply::Opened {
                settings,
                version,
                updates_allowed,
                desktop_mode,
                setup,
            }) => {
                self.confirm_close = None;
                self.version = version;
                self.session = Some(Session::new(settings));
                self.updates = updates_allowed.then(updates::Updates::default);
                self.desktop_mode = desktop_mode;
                self.support = support::State::new(desktop_mode);
                self.setup = setup.map(setup::Wizard::new);
                self.notice = None;
            }
            Some(Reply::Applied(settings)) => {
                self.refresh_update_channel(&settings);
                if let Some(session) = &mut self.session {
                    session.replace_draft(settings.clone());
                    session.saved = settings;
                    session.apps.saved();
                }
                self.notice = None;
            }
            Some(Reply::Conflict(settings)) => {
                self.refresh_update_channel(&settings);
                if let Some(session) = &mut self.session {
                    let selected =
                        session.proposed().rebase(&session.saved, settings.clone());
                    session.saved = settings;
                    session.replace_draft(selected);
                }
                self.notice = Some(
                    "Lotus changed the saved settings. Review your edits before applying.",
                );
            }
            Some(Reply::Busy) => {
                self.notice = Some("Lotus is saving another change. Try again.");
            }
            Some(Reply::SaveFailed) => {
                self.notice = Some("Lotus could not save the settings. Try again.");
            }
            Some(Reply::MascotPicked(result)) => self.receive_mascot(result),
            Some(Reply::MascotExpired) => {
                self.notice = Some("Choose the dock image again before applying.");
            }
            Some(Reply::Apps(page)) => {
                if let Some(session) = &mut self.session
                    && session.pending == Some(Pending::Apps)
                {
                    session.apps.receive(page);
                    session.pending = None;
                }
                return self.search_apps();
            }
            Some(Reply::OpenApp(key)) => {
                if self.confirm_close.is_some() {
                    return raise_window();
                }
                if self.setup.is_some() {
                    return raise_window();
                }
                if let Some(session) = &mut self.session {
                    session.apps.focus(key);
                    return Task::batch([self.select_page(Page::Apps), raise_window()]);
                }
                return Task::none();
            }
            Some(Reply::AppThumbnails(thumbnails)) => {
                if let Some(session) = &mut self.session {
                    session.apps.receive_thumbnails(thumbnails);
                }
                return Task::none();
            }
            Some(Reply::Update(result)) => {
                if let Some(session) = &mut self.session
                    && let Some(Pending::Update(action)) = session.pending
                    && let Some(updates) = &mut self.updates
                {
                    let installing = matches!(result, Ok(UpdateOutcome::Installing));
                    if updates.receive(action, result) && !installing {
                        session.pending = None;
                    }
                }
                return self.search_apps();
            }
            Some(Reply::Support(outcome)) => return self.receive_support(outcome),
            Some(Reply::SetupStarted(setup)) => {
                if let Some(session) = &mut self.session
                    && session.pending == Some(Pending::Support(SupportAction::OpenSetup))
                {
                    *session = Session::new(session.saved.clone());
                    self.confirm_close = None;
                    self.setup = Some(setup::Wizard::new(setup));
                    self.notice = None;
                }
                return Task::none();
            }
            Some(Reply::Setup(outcome)) => return self.receive_setup(outcome),
            // Each companion belongs to a single dock session over inherited pipes.
            None => return iced::exit(),
        }
        if let Some(session) = &mut self.session {
            session.pending = None;
        }
        self.search_apps()
    }

    fn receive_setup(&mut self, outcome: SetupOutcome) -> Task<Message> {
        if let Some(session) = &mut self.session
            && session.pending == Some(Pending::Setup)
            && let Some(setup) = &mut self.setup
        {
            match outcome {
                SetupOutcome::Saved(settings) | SetupOutcome::Canceled(settings) => {
                    *session = Session::new(settings);
                    self.setup = None;
                    self.page = Page::Support;
                }
                SetupOutcome::Restarting => {}
                outcome => {
                    session.pending = None;
                    setup.receive(&outcome);
                }
            }
        }
        Task::none()
    }

    fn receive_support(&mut self, outcome: SupportOutcome) -> Task<Message> {
        let Some(session) = &mut self.session else {
            return Task::none();
        };
        let action = match session.pending {
            Some(Pending::Support(action)) => Some(action),
            Some(Pending::Save) if outcome == SupportOutcome::RestartRequired => None,
            _ => return Task::none(),
        };
        self.support.receive(action, outcome);
        if outcome != SupportOutcome::Restarting {
            session.pending = None;
        }
        if self.support.restart_required() {
            self.support.cancel();
            self.page = Page::Support;
        }
        self.search_apps()
    }

    fn refresh_update_channel(&mut self, settings: &SettingsSnapshot) {
        if let Some(session) = &self.session
            && session.saved.general.update_channel != settings.general.update_channel
            && let Some(updates) = &mut self.updates
        {
            *updates = updates::Updates::default();
        }
    }

    fn receive_mascot(&mut self, result: MascotPick) {
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.pending == Some(Pending::PickMascot))
        else {
            return;
        };
        self.notice = match result {
            MascotPick::Selected(selection) => {
                session.mascot = selection;
                None
            }
            MascotPick::Canceled => None,
            MascotPick::Unavailable => {
                Some("Bring Lotus Settings to the front and choose the image again.")
            }
            MascotPick::Failed => {
                Some("Lotus could not use that image. Choose a different image.")
            }
        };
    }

    fn theme(&self) -> Theme {
        let material = match &self.session {
            Some(session) if self.backdrop && session.draft.value.acrylic => {
                #[allow(clippy::cast_possible_truncation, reason = "bounded unit opacity")]
                let opacity = session.draft.value.opacity.clamp(0.08, 0.95) as f32;
                theme::WindowMaterial::Translucent(opacity)
            }
            _ => theme::WindowMaterial::Opaque,
        };
        self.session.as_ref().map_or_else(
            || theme::preset(theme::Preset::Lotus),
            |session| session.draft.theme(material, self.setup.is_some()),
        )
    }
}

fn send(request: Request) -> Task<Message> {
    Task::perform(async move { connection::send(&request) }, |result| {
        if result.is_ok() {
            Message::Sent
        } else {
            Message::SendFailed
        }
    })
}

fn raise_window() -> Task<Message> {
    window::oldest()
        .and_then(|id| Task::batch([window::minimize(id, false), window::gain_focus(id)]))
}

fn main() -> iced::Result {
    if std::env::args_os().nth(1).as_deref()
        != Some(std::ffi::OsStr::new(preview::ARGUMENT))
    {
        return Ok(());
    }
    desktop::application(
        desktop::WindowRole::Settings,
        Settings::default,
        Settings::update,
        Settings::view,
    )
    .title(|app: &Settings| {
        if app.setup.is_some() {
            "Lotus Setup"
        } else {
            "Lotus Settings"
        }
        .to_owned()
    })
    .theme(Settings::theme)
    .style(|_, theme| iced::theme::Style {
        background_color: iced::Color::TRANSPARENT,
        text_color: theme.palette().text,
    })
    .subscription(|_| {
        Subscription::batch([
            Subscription::run(connection::replies).map(Message::FromDock),
            window::open_events().map(Message::Opened),
            window::close_requests().map(Message::CloseWindow),
        ])
    })
    .window(window::Settings {
        decorations: false,
        transparent: true,
        size: iced::Size::new(900.0, 730.0),
        icon: window_icon(),
        exit_on_close_request: false,
        ..desktop::WindowRole::Settings.settings()
    })
    .run()
}

fn logo() -> Option<image::RgbaImage> {
    let icon = image::load_from_memory_with_format(
        include_bytes!("../../lotus-app/assets/lotus.ico"),
        image::ImageFormat::Ico,
    )
    .ok()?
    .into_rgba8();
    Some(icon)
}

fn window_icon() -> Option<window::Icon> {
    let icon = logo()?;
    let (width, height) = icon.dimensions();
    window::icon::from_rgba(icon.into_raw(), width, height).ok()
}
