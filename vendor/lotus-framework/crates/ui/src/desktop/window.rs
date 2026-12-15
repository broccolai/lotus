//! Standard window and application defaults for desktop apps.

use std::borrow::Cow;

use iced::application::{Application, BootFn, UpdateFn, ViewFn};
use iced::{Pixels, Program, Renderer, Size, Theme, window};

use crate::{theme, typography};

/// Start a single-window app with the framework typography, default theme and
/// window role. Set the title and attach any application-specific subscriptions.
pub fn application<State: 'static, Message: Send + 'static>(
    role: WindowRole,
    boot: impl BootFn<State, Message>,
    update: impl UpdateFn<State, Message>,
    view: impl for<'a> ViewFn<'a, State, Message, Theme, Renderer>,
) -> Application<impl Program<State = State, Message = Message, Theme = Theme>> {
    iced::application(boot, update, view)
        .settings(application_settings())
        .window(role.settings())
        .theme(|_: &State| theme::graphite_rose())
}

/// Match the body font, text size, and About wordmark throughout an application.
pub fn application_settings() -> iced::Settings {
    iced::Settings {
        fonts: typography::font_faces()
            .iter()
            .copied()
            .map(Cow::Borrowed)
            .collect(),
        default_font: theme::BODY_FONT,
        default_text_size: Pixels(theme::TextRole::Body.metrics().0),
        ..iced::Settings::default()
    }
}

/// The size and chrome of a desktop workspace or standalone Settings window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowRole {
    Workspace,
    Settings,
}

impl WindowRole {
    pub const fn initial_size(self) -> Size {
        match self {
            Self::Workspace => Size::new(1120.0, 740.0),
            Self::Settings => Size::new(900.0, 680.0),
        }
    }

    pub const fn minimum_size(self) -> Size {
        match self {
            Self::Workspace => Size::new(1040.0, 640.0),
            Self::Settings => Size::new(680.0, 480.0),
        }
    }

    pub fn settings(self) -> window::Settings {
        let defaults = window::Settings::default();
        window::Settings {
            size: self.initial_size(),
            min_size: Some(self.minimum_size()),
            decorations: self == Self::Settings,
            position: match self {
                Self::Workspace => defaults.position,
                Self::Settings => window::Position::Centered,
            },
            ..defaults
        }
    }
}
