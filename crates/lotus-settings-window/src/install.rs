//! The interactive installer asks for consent before copying the per-user payload.
use iced::widget::{Space, column, container, mouse_area, row};
use iced::{Center, Element, Fill, Task, Theme, window};
use lotus_framework_ui::controls::{ActionWidth, Button, IconButton};
use lotus_framework_ui::icons::Icon;
use lotus_framework_ui::{desktop, theme};

use super::workspace::{mark, wordmark};

#[derive(Clone, Copy, Debug)]
enum Event {
    Open(window::Id),
    Material(bool),
    Drag,
    Cancel,
    Install,
}

pub(super) fn title_bar<'a, M: Clone + 'a>(drag: M, close: Option<M>) -> Element<'a, M> {
    row![
        mouse_area(Space::new().width(Fill).height(36)).on_press(drag),
        IconButton::new(Icon::Close, close).view()
    ]
    .align_y(Center)
    .padding(iced::Padding::ZERO.right(8))
    .into()
}

#[derive(Default)]
struct Prompt {
    backdrop: bool,
    update: Option<&'static str>,
}

impl Prompt {
    fn update(&mut self, event: Event) -> Task<Event> {
        match event {
            Event::Open(id) => window::run(id, |window| {
                Event::Material(lotus_window_material::attach(window))
            }),
            Event::Material(available) => {
                self.backdrop = available;
                Task::none()
            }
            Event::Drag => window::oldest().and_then(window::drag),
            Event::Cancel => iced::exit(),
            // Inno requires this exact result. Close, failure and ordinary exit cancel.
            Event::Install => std::process::exit(73),
        }
    }

    fn theme(&self) -> Theme {
        theme::window_appearance(
            theme::Preferences {
                preset: theme::Preset::Lotus,
                custom_accent: None,
            },
            if self.backdrop {
                theme::WindowMaterial::Translucent(0.52)
            } else {
                theme::WindowMaterial::Opaque
            },
        )
    }

    #[allow(clippy::unused_self, reason = "Iced view callback")]
    fn view(&self) -> Element<'_, Event> {
        let body = column![
            mark(128.0),
            wordmark(46.0),
            theme::caption(self.update.unwrap_or("windows shell replacement")),
            Space::new().height(24),
            Button::new(
                if self.update.is_some() {
                    "update"
                } else {
                    "install"
                },
                Event::Install
            )
            .primary()
            .width(ActionWidth::Dialog)
            .view(),
        ]
        .align_x(Center);
        desktop::Window::standalone().view(
            column![
                title_bar(Event::Drag, Some(Event::Cancel)),
                container(body)
                    .center(Fill)
                    .padding(iced::Padding::ZERO.bottom(36)),
            ]
            .into(),
            None,
            |_| Event::Cancel,
        )
    }
}

pub(super) fn run() -> iced::Result {
    desktop::application(
        desktop::WindowRole::Settings,
        || Prompt {
            update: match std::env::args_os()
                .nth(2)
                .as_deref()
                .and_then(std::ffi::OsStr::to_str)
            {
                Some("--update") => Some("ready at next sign-in - keep your apps open"),
                Some("--migrate") => Some("windows takes over until your next sign-in"),
                _ => None,
            },
            ..Prompt::default()
        },
        Prompt::update,
        Prompt::view,
    )
    .title("lotus")
    .theme(Prompt::theme)
    .style(|_, theme| iced::theme::Style {
        background_color: iced::Color::TRANSPARENT,
        text_color: theme.palette().text,
    })
    .subscription(|_| window::open_events().map(Event::Open))
    .window(window::Settings {
        decorations: false,
        transparent: true,
        resizable: false,
        size: iced::Size::new(444.0, 320.0),
        min_size: None,
        icon: super::window_icon(),
        ..desktop::WindowRole::Settings.settings()
    })
    .run()
}
