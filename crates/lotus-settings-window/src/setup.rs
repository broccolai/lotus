use iced::widget::{Space, column, container, row, text};
use iced::{Center, Element, Fill, Theme};
use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button};
use lotus_framework_ui::status::{self, Kind};
use lotus_framework_ui::{settings, theme, wizard};
use lotus_settings_protocol::{
    DockZone, Setup, SetupAction, SetupMode, SetupOptions, SetupOutcome,
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Step {
    #[default]
    Welcome,
    Features,
    Layout,
    Windows,
    Ready,
}

impl Step {
    const ALL: [Self; 5] = [
        Self::Welcome,
        Self::Features,
        Self::Layout,
        Self::Windows,
        Self::Ready,
    ];

    fn adjacent(self, forward: bool) -> Self {
        let index = usize::from(self.number() - 1);
        let next = if forward {
            (index + 1).min(Self::ALL.len() - 1)
        } else {
            index.saturating_sub(1)
        };
        Self::ALL[next]
    }

    const fn number(self) -> u16 {
        match self {
            Self::Welcome => 1,
            Self::Features => 2,
            Self::Layout => 3,
            Self::Windows => 4,
            Self::Ready => 5,
        }
    }

    const fn heading(self, required: bool) -> wizard::Step<'static> {
        let (title, detail) = match self {
            Self::Welcome => (
                "Set up Lotus",
                "Choose the Lotus features and Windows integrations you want to use.",
            ),
            Self::Features => (
                "Choose your features",
                "You can turn these on or off later in Settings.",
            ),
            Self::Layout => (
                "Arrange the dock",
                "Choose a position for each part of the dock.",
            ),
            Self::Windows => (
                "Windows integration",
                "Choose how Lotus works with the Windows desktop.",
            ),
            Self::Ready if required => (
                "Ready to use Lotus",
                "Finish setup to save your choices and restart Lotus.",
            ),
            Self::Ready => (
                "Save your choices",
                "You can change these choices any time in Settings.",
            ),
        };
        wizard::Step {
            title,
            detail,
            position: Some((self.number(), 5)),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Event {
    Back,
    Next,
    Finish,
    Cancel,
    Restart,
    Edit(Edit),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Edit {
    Dock(bool),
    Search(bool),
    Status(bool),
    Media(bool),
    AltTab(bool),
    DockZone(DockZone),
    MediaZone(DockZone),
    StatusZone(DockZone),
    Startup(bool),
    Fullscreen(bool),
    WindowsKey(bool),
    ReplaceTaskbar(bool),
    AllMonitors(bool),
}

pub(super) struct Wizard {
    mode: SetupMode,
    step: Step,
    baseline: SetupOptions,
    value: SetupOptions,
    restart_required: bool,
    notice: Option<&'static str>,
}

impl Wizard {
    pub(super) fn new(setup: Setup) -> Self {
        Self {
            mode: setup.mode,
            step: Step::Welcome,
            baseline: setup.options,
            value: setup.options,
            restart_required: false,
            notice: None,
        }
    }

    pub(super) fn required(&self) -> bool {
        self.mode == SetupMode::Required
    }

    pub(super) fn update(&mut self, event: Event) -> Option<SetupAction> {
        if self.restart_required {
            return matches!(event, Event::Restart).then_some(SetupAction::Restart);
        }
        match event {
            Event::Next => self.step = self.step.adjacent(true),
            Event::Back => self.step = self.step.adjacent(false),
            Event::Edit(edit) => self.edit(edit),
            Event::Finish if self.step == Step::Ready => {
                self.notice = None;
                return Some(SetupAction::Finish {
                    baseline: self.baseline,
                    next: self.value,
                });
            }
            Event::Cancel if !self.required() => return Some(SetupAction::Cancel),
            _ => {}
        }
        None
    }

    fn edit(&mut self, edit: Edit) {
        match edit {
            Edit::Dock(value) => self.value.show_app_dock = value,
            Edit::Search(value) => self.value.search_enabled = value,
            Edit::Status(value) => self.value.show_system_status = value,
            Edit::Media(value) => self.value.show_media_controls = value,
            Edit::AltTab(value) => self.value.alt_tab_enabled = value,
            Edit::DockZone(value) => self.value.dock_zone = value,
            Edit::MediaZone(value) => self.value.media_zone = value,
            Edit::StatusZone(value) => self.value.system_status_zone = value,
            Edit::Startup(value) => self.value.start_with_windows = value,
            Edit::Fullscreen(value) => self.value.hide_when_fullscreen = value,
            Edit::WindowsKey(value) => self.value.search_open_with_windows_key = value,
            Edit::ReplaceTaskbar(value) => self.value.set_replacement(value),
            Edit::AllMonitors(value) => self.value.show_on_all_monitors = value,
        }
    }

    pub(super) fn receive(&mut self, outcome: &SetupOutcome) {
        self.notice = match outcome {
            SetupOutcome::Conflict(current) => {
                self.value = self.value.rebase(self.baseline, *current);
                self.baseline = *current;
                Some("Saved settings changed. Review your choices before finishing.")
            }
            SetupOutcome::Busy => {
                Some("Lotus is saving another change. Try again shortly.")
            }
            SetupOutcome::Failed => Some("Lotus could not save these choices. Try again."),
            SetupOutcome::RestartRequired => {
                self.restart_required = true;
                None
            }
            _ => None,
        };
    }

    pub(super) fn view(&self, pending: bool) -> Element<'_, Event> {
        let (step, action, label, body) = if self.restart_required {
            (
                wizard::Step {
                    title: "Restart Lotus",
                    detail: "Your choices are saved. Restart Lotus to finish setup.",
                    position: None,
                },
                Event::Restart,
                "Restart Lotus",
                Space::new().into(),
            )
        } else {
            let (action, label) = if self.step == Step::Ready {
                (Event::Finish, "Finish setup")
            } else {
                (Event::Next, "Continue")
            };
            (
                self.step.heading(self.required()),
                action,
                label,
                self.content(pending),
            )
        };
        let navigation = wizard::Navigation {
            primary_label: label,
            primary: (!pending).then_some(action),
            back: (!pending && self.step != Step::Welcome && !self.restart_required)
                .then_some(Event::Back),
            cancel: (!pending && !self.required()).then_some(Event::Cancel),
        };
        let feedback = if pending {
            Some(status::Notice::new(Kind::Waiting, "Finishing setup…").view())
        } else {
            self.notice
                .map(|notice| status::Notice::new(Kind::Attention, notice).view())
        };
        if self.step == Step::Welcome || self.step == Step::Ready || self.restart_required {
            return bookend(step, &navigation, feedback, self.step == Step::Welcome);
        }
        choices(step, body, &navigation, feedback)
    }

    fn content(&self, pending: bool) -> Element<'static, Event> {
        if pending {
            return Space::new().into();
        }
        match self.step {
            Step::Welcome | Step::Ready => Space::new().into(),
            Step::Features => features(self.value),
            Step::Layout => positions(self.value),
            Step::Windows => windows(self.value),
        }
    }
}

fn features(value: SetupOptions) -> Element<'static, Event> {
    use iced::widget::button;
    use lotus_framework_ui::icons::Icon;

    let module = |name: &str, detail: &str, enabled: bool, edit: fn(bool) -> Edit| {
        let label = column![theme::body(name), theme::caption(detail)]
            .spacing(4)
            .width(Fill);
        let check = if enabled {
            Icon::Check.glyph()
        } else {
            Space::new().width(16).into()
        };
        let content = row![label, check].spacing(8).align_y(Center);
        button(container(content).center_y(68))
            .padding([0, 16])
            .width(Fill)
            .on_press(Event::Edit(edit(!enabled)))
            .style(move |theme: &Theme, state| {
                let palette = theme.palette();
                let base = if enabled {
                    palette.primary
                } else {
                    palette.text
                };
                let alpha = if enabled {
                    0.14
                } else {
                    0.055
                };
                let adjustment = match state {
                    button::Status::Hovered => 0.04,
                    button::Status::Pressed => -0.02,
                    _ => 0.0,
                };
                button::Style {
                    background: Some(base.scale_alpha(alpha + adjustment).into()),
                    text_color: palette.text,
                    border: iced::border::rounded(10),
                    ..Default::default()
                }
            })
    };
    column![
        row![
            module(
                "Application dock",
                "Launch apps and switch windows",
                value.show_app_dock,
                Edit::Dock
            ),
            module(
                "Search",
                "Find apps and run commands",
                value.search_enabled,
                Edit::Search
            )
        ]
        .spacing(16),
        row![
            module(
                "System status",
                "Sound, network and clock",
                value.show_system_status,
                Edit::Status
            ),
            module(
                "Media controls",
                "See and control playback",
                value.show_media_controls,
                Edit::Media
            )
        ]
        .spacing(16),
        container(module(
            "Lotus Alt+Tab",
            "Use the Lotus window switcher",
            value.alt_tab_enabled,
            Edit::AltTab
        ))
        .max_width(336)
        .width(Fill),
    ]
    .align_x(Center)
    .spacing(16)
    .into()
}

fn positions(value: SetupOptions) -> Element<'static, Event> {
    let position = |label, zone, edit: fn(DockZone) -> Edit| {
        super::workspace::line(
            label,
            settings::segmented_choice(
                [
                    (DockZone::Left, "Left"),
                    (DockZone::Center, "Center"),
                    (DockZone::Right, "Right"),
                ],
                zone,
                |zone| Event::Edit(edit(zone)),
            ),
        )
    };
    let modules = [
        ("Dock", value.dock_zone, value.show_app_dock),
        ("Media", value.media_zone, value.show_media_controls),
        ("Status", value.system_status_zone, value.show_system_status),
    ];
    let preview = row(DockZone::ALL.map(|zone| {
        let labels = modules
            .iter()
            .filter(|(_, position, enabled)| *enabled && *position == zone)
            .map(|(name, _, _)| *name)
            .collect::<Vec<_>>()
            .join("  \u{b7}  ");
        let alignment = match zone {
            DockZone::Left => iced::Left,
            DockZone::Center => iced::alignment::Horizontal::Center,
            DockZone::Right => iced::Right,
        };
        container(theme::body(labels))
            .width(Fill)
            .align_x(alignment)
            .into()
    }));
    let controls = super::workspace::rows([
        position("Application dock", value.dock_zone, Edit::DockZone),
        position("Media controls", value.media_zone, Edit::MediaZone),
        position("System status", value.system_status_zone, Edit::StatusZone),
    ]);
    if !modules.iter().any(|(_, _, enabled)| *enabled) {
        return controls;
    }
    let dock = container(preview)
        .padding([0, 20])
        .center_y(52)
        .style(|theme: &Theme| {
            container::Style::default()
                .background(theme.palette().text.scale_alpha(0.08))
                .border(iced::border::rounded(12))
        });
    column![dock, controls].spacing(16).into()
}

fn windows(value: SetupOptions) -> Element<'static, Event> {
    let toggle = |label: &str, enabled: bool, edit: fn(bool) -> Edit| {
        lotus_framework_ui::ui::switch(label, enabled, Event::Edit(edit(!enabled))).view()
    };
    super::workspace::rows([
        toggle(
            "Start lotus when you sign in",
            value.start_with_windows,
            Edit::Startup,
        ),
        toggle(
            "Hide the dock in fullscreen apps",
            value.hide_when_fullscreen,
            Edit::Fullscreen,
        ),
        toggle(
            "Open Lotus Search with the Windows key",
            value.search_open_with_windows_key,
            Edit::WindowsKey,
        ),
        toggle(
            "Replace the Windows taskbar",
            value.replace_windows_taskbar,
            Edit::ReplaceTaskbar,
        ),
        toggle(
            "Show the dock on all monitors",
            value.show_on_all_monitors,
            Edit::AllMonitors,
        ),
    ])
}

fn bookend<'a>(
    step: wizard::Step<'_>,
    navigation: &wizard::Navigation<'_, Event>,
    feedback: Option<Element<'a, Event>>,
    welcome: bool,
) -> Element<'a, Event> {
    let mut hero = column![super::workspace::mark()].align_x(Center).spacing(8);
    if welcome {
        hero = hero.push(super::workspace::wordmark(88.0).style(|theme: &Theme| {
            text::Style {
                color: Some(theme.palette().primary),
            }
        }));
    } else {
        hero = hero
            .push(text(step.title.to_owned()).size(32))
            .push(theme::body(step.detail).align_x(Center));
    }
    let actions = navigation_row(navigation, welcome);
    let mut page = column![hero, Space::new().height(40), actions]
        .align_x(Center)
        .spacing(12);

    if let Some(feedback) = feedback {
        page = page.push(feedback);
    }
    container(page).center(Fill).padding(16).into()
}

fn navigation_row(
    navigation: &wizard::Navigation<'_, Event>,
    welcome: bool,
) -> Element<'static, Event> {
    let side = |label: &str, message: Option<Event>| {
        let item = message
            .map(|event| Button::new(label, event).height(ActionHeight::Large).view());
        container(row(item)).width(92).align_x(Center)
    };
    let primary = Button::new(
        if welcome {
            "Get started"
        } else {
            navigation.primary_label
        },
        navigation.primary,
    )
    .primary()
    .width(ActionWidth::Dialog)
    .height(ActionHeight::Large)
    .view();
    row![
        side("Back", navigation.back),
        primary,
        side("Cancel", navigation.cancel)
    ]
    .align_y(Center)
    .spacing(8)
    .into()
}

fn choices<'a>(
    step: wizard::Step<'_>,
    body: Element<'a, Event>,
    navigation: &wizard::Navigation<'_, Event>,
    feedback: Option<Element<'a, Event>>,
) -> Element<'a, Event> {
    let (current, total) = step.position.expect("choice steps have a position");
    let progress = container(status::progress(
        0.0..=f32::from(total - 1),
        f32::from(current - 1),
    ))
    .width(120);
    let heading = column![
        progress,
        text(step.title.to_owned()).size(28),
        theme::body(step.detail)
    ]
    .align_x(Center)
    .spacing(10);
    let content = container(column![heading, body].align_x(Center).spacing(28))
        .max_width(688)
        .width(Fill);
    let navigation = navigation_row(navigation, false);
    if let Some(notice) = feedback {
        return column![
            lotus_framework_ui::layout::scroll(container(content).center_x(Fill), None),
            notice,
            navigation
        ]
        .padding([0, 24])
        .align_x(Center)
        .spacing(12)
        .into();
    }
    let page = column![content, navigation].spacing(24).align_x(Center);
    container(page).center(Fill).padding([0, 24]).into()
}
