//! Standard About page with optional updater and credit information.

use iced::widget::{column, container, row, svg};
use iced::{Center, Element, Fill};

use crate::icons::Icon;
use crate::theme::{self, TextRole};
pub use crate::updates::{Phase, View as Update};
use crate::{controls, layout, settings, updates};

#[derive(Clone, Copy)]
pub struct Info<'a> {
    pub app_name: &'a str,
    pub version: &'a str,
    pub channel: Option<&'a str>,
    pub update: Option<Update<'a>>,
    pub credits: Option<Credits<'a>>,
}

#[derive(Clone, Copy)]
pub struct Credits<'a> {
    pub text: &'a str,
    pub expanded: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Update(updates::Action),
    ToggleCredits,
}

pub fn view(info: Info<'_>) -> Element<'static, Event> {
    with_content(info, None, std::convert::identity)
}

/// App-owned tools inside the shared About page, before its credits disclosure.
pub fn with_content<'a, M: Clone + 'a>(
    info: Info<'_>,
    content: Option<Element<'a, M>>,
    on_event: fn(Event) -> M,
) -> Element<'a, M> {
    let version = info.channel.map_or_else(
        || info.version.to_owned(),
        |channel| format!("{} · {channel}", info.version),
    );
    let identity = row![]
        .push(theme::text(TextRole::Wordmark, info.app_name))
        .push(theme::caption(version))
        .spacing(theme::GAP)
        .align_y(Center);
    let mut body = vec![identity.into()];
    if let Some(update) = info.update {
        body.push(
            updates::section(update).map(move |action| on_event(Event::Update(action))),
        );
    }
    if let Some(content) = content {
        body.push(content);
    }
    if let Some(credits) = info.credits {
        let disclosure = layout::ListRow::new(
            layout::control_row(layout::icon_label(
                Icon::BookOpen,
                theme::body("Credits & licenses").width(Fill),
            )),
            Some(on_event(Event::ToggleCredits)),
        )
        .disclosure(credits.expanded)
        .view();
        let details = credits
            .expanded
            .then(|| theme::caption(credits.text).into());
        body.push(settings::preference_group([settings::preference_details(
            disclosure, details,
        )]));
    }
    settings::preferences(body)
}

/// A standalone About pane with a separate scrollable license reader.
pub fn branded<'a, M: Clone + 'a>(
    name: &str,
    version: &str,
    mark: svg::Handle,
    accent: theme::Rgb,
    credits: Credits<'_>,
    toggle: M,
) -> Element<'a, M> {
    let action = |label| controls::Button::new(label, toggle).view();
    if credits.expanded {
        let header = row![
            theme::heading("Credits & licenses").width(Fill),
            action("Done")
        ]
        .align_y(Center);
        let reader = column![
            header,
            layout::scroll(theme::caption(credits.text).width(Fill), None),
        ]
        .spacing(theme::INSET)
        .height(Fill);
        return container(container(reader).max_width(608))
            .center_x(Fill)
            .into();
    }

    let disclosure = action("Credits & licenses");
    let logo = svg(mark)
        .width(80)
        .height(80)
        .style(move |_, _| svg::Style {
            color: Some(theme::color(accent)),
        });
    let identity = column![
        logo,
        theme::text(TextRole::Wordmark, name),
        theme::caption(format!("Version {version}")),
    ]
    .align_x(Center)
    .spacing(theme::GAP);
    container(
        column![identity, disclosure]
            .align_x(Center)
            .spacing(theme::INSET),
    )
    .center(Fill)
    .into()
}
