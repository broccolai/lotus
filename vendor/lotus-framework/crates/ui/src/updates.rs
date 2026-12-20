//! Standard update status and actions for About pages and popovers.

use iced::widget::{column, container, row};
use iced::{Center, Element, Fill};
use lotus_framework_core::updates::Phase as WorkflowPhase;
pub use lotus_framework_core::updates::{
    Action, Completion, Operation, Request, Retry, Work, Workflow,
};

use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::status::{self, Kind};
use crate::{controls, layout, theme};

/// A determinate fill with one fixed foreground across the entire label.
pub fn progress<M: 'static>(label: &'static str, percent: u8) -> Element<'static, M> {
    use iced::widget::{progress_bar, stack, text};
    use lotus_framework_core::theme::metrics::{CONTROL_RADIUS, LARGE_CONTROL};

    let meter = progress_bar(0.0..=100.0, f32::from(percent))
        .girth(LARGE_CONTROL)
        .style(|theme: &iced::Theme| {
            let primary = theme.palette().primary;
            let ink = theme.extended_palette().primary.base.text;
            let mix = |a: f32, b: f32| a * 0.45 + (1.0 - b) * 0.55 * 0.6;
            progress_bar::Style {
                background: iced::Color::from_rgb(
                    mix(primary.r, ink.r),
                    mix(primary.g, ink.g),
                    mix(primary.b, ink.b),
                )
                .into(),
                bar: primary.into(),
                border: iced::border::rounded(CONTROL_RADIUS),
            }
        });
    let caption = theme::body(label).style(|theme: &iced::Theme| text::Style {
        color: Some(theme.extended_palette().primary.base.text),
    });
    stack![meter, container(caption).center(Fill)].into()
}

const POPOVER_NOTES_HEIGHT: f32 = 128.0;

/// A quiet update utility, placed immediately before Settings by the application.
/// Current and routine checking states do not occupy space in the rail.
pub fn rail_item<M>(
    id: &'static str,
    update: View<'_>,
    on_update: M,
    on_details: M,
) -> Option<crate::desktop::RailItem<M>> {
    let (icon, label, message) = if update.error.is_some()
        || matches!(
            (update.phase, update.install),
            (Phase::Ready { .. }, InstallNotice::Blocked(_))
        ) {
        (Icon::Warning, "Update needs attention", on_details)
    } else {
        match update.phase {
            Phase::Available { .. } | Phase::Ready { .. } => {
                (Icon::Update, "Update and restart", on_update)
            }
            Phase::Downloading => (Icon::Clock, "Downloading update…", on_details),
            Phase::Installing => (Icon::Clock, "Installing update…", on_details),
            Phase::Idle | Phase::Checking | Phase::Current => return None,
        }
    };
    let item = crate::desktop::RailItem::new(id, icon, label, false, message);
    Some(if icon == Icon::Update {
        item.accent()
    } else {
        item
    })
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub phase: Phase<'a>,
    pub error: Option<&'a str>,
    install: InstallNotice<'a>,
}

/// Additional context shown with a ready installer.
#[derive(Clone, Copy, Default)]
pub enum InstallNotice<'a> {
    #[default]
    None,
    Note(&'a str),
    Blocked(&'a str),
}

impl<'a> View<'a> {
    pub const fn new(phase: Phase<'a>, error: Option<&'a str>) -> Self {
        Self {
            phase,
            error,
            install: InstallNotice::None,
        }
    }

    #[must_use]
    pub const fn install_notice(mut self, notice: InstallNotice<'a>) -> Self {
        self.install = notice;
        self
    }

    pub fn from_workflow<R, S>(
        workflow: &'a Workflow<R, S>,
        release: impl FnOnce(&'a R) -> (&'a str, &'a str),
        staged: impl FnOnce(&'a S) -> (&'a str, bool),
        error: Option<&'a str>,
    ) -> Self {
        let phase = match workflow.phase() {
            WorkflowPhase::Idle => Phase::Idle,
            WorkflowPhase::Checking => Phase::Checking,
            WorkflowPhase::Current => Phase::Current,
            WorkflowPhase::Available(offer) => {
                let (version, notes) = release(offer);
                Phase::Available { version, notes }
            }
            WorkflowPhase::Downloading => Phase::Downloading,
            WorkflowPhase::Ready(offer) => {
                let (version, installed) = staged(offer);
                Phase::Ready { version, installed }
            }
            WorkflowPhase::Installing => Phase::Installing,
        };
        Self::new(phase, error)
    }
}

#[derive(Clone, Copy)]
pub enum Phase<'a> {
    Idle,
    Checking,
    Current,
    Available { version: &'a str, notes: &'a str },
    Downloading,
    Ready { version: &'a str, installed: bool },
    Installing,
}

/// Update controls within a scrolling About page.
pub fn section(update: View<'_>) -> Element<'static, Action> {
    content(update, Placement::Page)
}

/// Content for the shared popup host. Long notes scroll within the popover.
pub fn popover(
    app_name: &str,
    version: &str,
    update: View<'_>,
) -> Element<'static, Action> {
    let title = layout::icon_label(
        Icon::Update,
        layout::section_heading(format!("{app_name} updates")),
    );
    let header =
        row![container(title).width(Fill), theme::caption(version)].align_y(Center);
    container(column![header, content(update, Placement::Popover)].spacing(theme::GAP))
        .padding(theme::GAP)
        .into()
}

#[derive(Clone, Copy)]
enum Placement {
    Page,
    Popover,
}

fn content(update: View<'_>, placement: Placement) -> Element<'static, Action> {
    let (detail, label, action, busy) = presentation(update.phase);
    let mut body = column![].spacing(theme::GAP);
    if let Some(detail) = detail {
        let icon = match update.phase {
            Phase::Current => Some((Icon::Check, GlyphTone::Success)),
            _ => None,
        };
        body = body.push(
            row(icon
                .map(|(icon, tone)| icon.glyph_with(GlyphSize::Standard, tone))
                .into_iter()
                .chain([theme::caption(detail).into()]))
            .align_y(Center)
            .spacing(theme::GAP),
        );
    }
    if let Some(error) = update.error {
        body = body.push(status::Notice::new(Kind::Attention, error).view());
    }
    let install = if action == Action::Install {
        update.install
    } else {
        InstallNotice::None
    };
    let enabled = match install {
        InstallNotice::None => true,
        InstallNotice::Note(note) => {
            body = body.push(theme::caption(note));
            true
        }
        InstallNotice::Blocked(reason) => {
            body = body.push(theme::caption(reason));
            false
        }
    };
    let busy_label = match action {
        Action::Check => "Checking for updates…",
        Action::Download => "Downloading update…",
        Action::Install => "Starting the installer…",
    };
    let command =
        controls::Button::new(label, enabled.then_some(action)).busy(busy_label, busy);
    let command = match action {
        Action::Check => command,
        Action::Download | Action::Install => command.primary(),
    };
    body = body.push(command.view());

    if update.error.is_some() && matches!(update.phase, Phase::Available { .. }) {
        body = body.push(controls::link("Check again", Some(Action::Check)));
    }
    if let Phase::Available { notes, .. } = update.phase
        && !notes.trim().is_empty()
    {
        let notes = theme::caption(notes.trim()).width(Fill);
        let notes: Element<'_, Action> = match placement {
            Placement::Page => notes.into(),
            Placement::Popover => container(layout::scrollable_area(notes))
                .max_height(POPOVER_NOTES_HEIGHT)
                .into(),
        };
        body = body.push(column![theme::body("What’s new"), notes].spacing(theme::GAP));
    }
    body.into()
}

fn presentation(phase: Phase<'_>) -> (Option<String>, &'static str, Action, bool) {
    match phase {
        Phase::Idle => (None, "Check for updates", Action::Check, false),
        Phase::Checking => (None, "Check for updates", Action::Check, true),
        Phase::Current => (
            Some("Up to date".into()),
            "Check again",
            Action::Check,
            false,
        ),
        Phase::Available { version, .. } => (
            Some(format!("Version {version} is available")),
            "Download update",
            Action::Download,
            false,
        ),
        Phase::Downloading => (None, "Download update", Action::Download, true),
        Phase::Ready { version, installed } => (
            Some(format!("Version {version} is ready")),
            if installed {
                "Restart and install"
            } else {
                "Install"
            },
            Action::Install,
            false,
        ),
        Phase::Installing => (None, "Restart and install", Action::Install, true),
    }
}
