#![windows_subsystem = "windows"]
#![forbid(unsafe_code)]

mod apps;
mod connection;
mod dock_appearance;
mod general;
mod icons;
mod install;
mod setup;
mod shell_settings;
mod support;
mod updates;
mod view;
mod workspace;

use iced::{Subscription, Task, Theme, window};
use lotus_framework_ui::{desktop, theme};
use lotus_settings_protocol::{
    self as preview, AppRequest, GeneralOptions, MascotPick, MascotSelection, Reply,
    Request, SearchOptions, SettingsChange, SettingsSnapshot, SetupOutcome, StatusOptions,
    SupportAction, SupportOutcome, TaskbarOptions, UpdateAction, UpdateState,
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
    Update(UpdateAction),
    FromDock(Option<Reply>),
    Apply,
    Revert,
    Support(support::Event),
    Setup(setup::Event),
    Wallpaper(Option<setup::Wallpaper>),
    Opened(window::Id),
    Backdrop(bool),
    Drag,
    Close,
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
    Apps { mutating: bool },
    Update,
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

    fn can_apply(&self) -> bool {
        self.pending.is_none() && !self.draft.editing_color() && self.has_changes()
    }

    fn can_revert(&self) -> bool {
        self.pending.is_none() && (self.draft.editing_color() || self.has_changes())
    }

    fn edit_general(&mut self, edit: general::Edit) -> Option<Request> {
        use general::Edit;

        match edit {
            Edit::UnpinnedApps(value) => self.general.show_unpinned_running_apps = value,
            Edit::Prerelease(value) => {
                use lotus_settings_protocol::UpdateChannel;
                self.general.update_channel = if value {
                    UpdateChannel::Alpha
                } else {
                    UpdateChannel::Stable
                };
            }
            Edit::AltTab(value) => self.general.alt_tab_enabled = value,
            Edit::Tiling(value) => self.general.tiling_enabled = value,
            Edit::Gap(value) => self.general.tile_gap = value,
            Edit::Margin(value) => self.general.tile_margin = value,
            Edit::RestoreImage => self.mascot = MascotSelection::Default,
            Edit::ChooseImage => {
                self.pending = Some(Pending::PickMascot);
                return Some(Request::ChooseMascot);
            }
        }
        None
    }

    fn send_apps(&mut self, request: AppRequest) -> Task<Message> {
        self.pending = Some(Pending::Apps {
            mutating: matches!(
                request,
                AppRequest::ChooseIcon(_) | AppRequest::RestoreIcon(_) | AppRequest::Revert
            ),
        });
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
    setup: Option<setup::FirstRun>,
    confirm_close: Option<window::Id>,
    deferred_close: Option<window::Id>,
}

impl Settings {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Wallpaper(wallpaper) => {
                if let Some(setup) = &mut self.setup {
                    setup.wallpaper(wallpaper);
                }
            }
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
            Message::CancelClose => {
                self.confirm_close = None;
                return self.search_apps();
            }
            Message::DiscardAndClose => {
                return self
                    .confirm_close
                    .take()
                    .map_or_else(Task::none, window::close);
            }
            _ if self.confirm_close.is_some() => return Task::none(),
            Message::Setup(event) => return self.setup_action(event),
            _ if self.setup.is_some() => return Task::none(),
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
                        let has_changes =
                            session.has_changes() || session.draft.editing_color();
                        if let Some(action) = self
                            .updates
                            .as_mut()
                            .and_then(|updates| updates.action(event, has_changes))
                        {
                            if action == UpdateAction::Install {
                                session.pending = Some(Pending::Update);
                            }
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
        if self.confirm_close.is_some() {
            return Task::none();
        }
        if let Some(session) = &self.session {
            if matches!(
                session.pending,
                Some(Pending::PickMascot | Pending::Apps { mutating: true })
            ) {
                self.deferred_close = Some(id);
                return Task::none();
            }
            if matches!(session.pending, Some(Pending::Save | Pending::Setup)) {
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
            Some(Reply::Activate) => return raise_window(),
            Some(Reply::Opened {
                settings,
                version,
                updates,
                desktop_mode,
                welcome_repair,
                setup,
            }) => {
                self.confirm_close = None;
                self.deferred_close = None;
                if connection::acknowledge_open().is_err() {
                    return self.receive(None);
                }
                self.version = version;
                let mut session = Session::new(settings);
                if matches!(updates, UpdateState::Preparing { .. }) {
                    session.pending = Some(Pending::Update);
                }
                self.session = Some(session);
                self.updates = updates::Updates::new(updates);
                self.desktop_mode = desktop_mode;
                self.support = support::State::new(desktop_mode, welcome_repair);
                self.setup = setup.map(setup::FirstRun::new);
                self.notice = None;
                if self.setup.is_some() {
                    return Task::perform(
                        async { setup::Wallpaper::load() },
                        Message::Wallpaper,
                    );
                }
                if updates == UpdateState::Enabled {
                    return self.update(Message::Update(UpdateAction::Check));
                }
                // Opening during installation must retain Pending::Update.
                // A following OpenApp will wait for the terminal update reply.
                return self.search_apps();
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
                    && matches!(session.pending, Some(Pending::Apps { .. }))
                {
                    session.apps.receive(page);
                    session.pending = None;
                }
                return self.finish_request();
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
            Some(Reply::UpdateProgress(value)) => {
                if let Some(updates) = &mut self.updates {
                    updates.progress(value);
                }
                return Task::none();
            }
            Some(Reply::Update(result)) => {
                return self.receive_update(result);
            }
            Some(Reply::Support(outcome)) => return self.receive_support(outcome),
            Some(Reply::DockPreview(sample)) => {
                if let Some(setup) = &mut self.setup {
                    setup.preview(&sample);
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
        self.finish_request()
    }

    fn finish_request(&mut self) -> Task<Message> {
        if let Some(id) = self.deferred_close.take() {
            return self.request_close(id);
        }
        self.search_apps()
    }

    fn receive_update(
        &mut self,
        result: Result<
            lotus_settings_protocol::UpdateOutcome,
            lotus_settings_protocol::UpdateIssue,
        >,
    ) -> Task<Message> {
        let Some(updates) = &mut self.updates else {
            return Task::none();
        };
        // Checks run alongside edits. Only installation owns the pending slot.
        if matches!(updates, updates::Updates::Checking) {
            updates.receive(result);
            return Task::none();
        }
        if let Some(session) = &mut self.session
            && session.pending == Some(Pending::Update)
        {
            updates.receive(result);
            session.pending = None;
            return self.search_apps();
        }
        Task::none()
    }

    fn receive_setup(&mut self, outcome: SetupOutcome) -> Task<Message> {
        if let Some(session) = &mut self.session
            && session.pending == Some(Pending::Setup)
            && let Some(setup) = &mut self.setup
        {
            match outcome {
                SetupOutcome::Saved => return iced::exit(),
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
            updates.reset_offer();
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
        if self.setup.is_some() || (self.session.is_none() && first_run_window()) {
            return install::onboarding_theme(self.backdrop);
        }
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
            |session| session.draft.theme(material),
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

fn first_run_window() -> bool {
    std::env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new(preview::FIRST_RUN))
}

fn main() -> iced::Result {
    lotus_framework_ui::icons::set_icon_source(icons::source);
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--installer")) {
        return install::run();
    }
    if std::env::args_os().nth(1).as_deref()
        != Some(std::ffi::OsStr::new(preview::ARGUMENT))
    {
        return Ok(());
    }
    let first_run = first_run_window();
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
        size: if first_run {
            iced::Size::new(704.0, 460.0)
        } else {
            iced::Size::new(900.0, 730.0)
        },
        min_size: (!first_run).then_some(desktop::WindowRole::Settings.minimum_size()),
        resizable: !first_run,
        icon: window_icon(),
        exit_on_close_request: false,
        ..desktop::WindowRole::Settings.settings()
    })
    .run()
}

fn logo() -> Option<image::RgbaImage> {
    let icon = image::load_from_memory_with_format(
        include_bytes!("../../../presentation/assets/lotus.ico"),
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
