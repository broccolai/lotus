//! The split, tinted window and wordmark shared by Lotus settings and setup.
use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Center, Element, Fill, Font, Theme, font};
use lotus_framework_ui::controls::IconButton;
use lotus_framework_ui::icons::Icon;
use lotus_framework_ui::{layout, popup, settings, surfaces, theme};
use lotus_settings_protocol::DesktopMode;

use super::{ACTIVE_SETTINGS_PAGE, Message, Page, Settings};

pub(super) fn wordmark(size: f32) -> iced::widget::Text<'static> {
    text("lotus").size(size).font(Font {
        weight: font::Weight::Bold,
        ..Font::with_name("Georgia")
    })
}

pub(super) fn sidebar(app: &Settings) -> lotus_framework_ui::desktop::Window<'_, Message> {
    let navigation = navigation(app);
    let accent = app.session.as_ref().map_or_else(
        || theme::Preset::Lotus.palette().accent,
        |session| session.draft.accent(),
    );
    lotus_framework_ui::desktop::Window::sidebar(navigation, 192.0, accent)
}

pub(super) fn page(body: Element<'_, Message>) -> Element<'_, Message> {
    const INSET: f32 = 24.0;
    let drag = mouse_area(Space::new().height(16).width(Fill)).on_press(Message::Drag);
    container(column![drag, body])
        // Let the scroll area spend part of the page inset on its track.
        .padding(
            iced::Padding::ZERO
                .left(INSET)
                .right(INSET - layout::SCROLLBAR_GUTTER)
                .bottom(16),
        )
        .width(Fill)
        .height(Fill)
        .into()
}

fn navigation(app: &Settings) -> Element<'static, Message> {
    let header = mouse_area(
        container(wordmark(20.0))
            .center_y(32)
            .padding([0, 8])
            .width(Fill),
    )
    .on_press(Message::Drag);
    let close = IconButton::new(Icon::Close, Message::Close)
        .hint("Close")
        .view();
    let enabled = !app.support.restart_required();
    let entry = |page: Page, icon: Icon| {
        // Recovery is part of About. The discard dialog returns to the active row.
        let selected =
            page == app.page || (page == Page::About && app.page == Page::Support);
        let update = page == Page::About
            && app
                .updates
                .as_ref()
                .is_some_and(super::updates::Updates::available);
        settings::Destination {
            id: Some(if selected {
                ACTIVE_SETTINGS_PAGE
            } else {
                page.title()
            }),
            label: if update {
                "Update available"
            } else {
                page.title()
            },
            selected,
            on_select: enabled.then_some(Message::Page(page)),
        }
        .rail_control(if update {
            Icon::Import
        } else {
            icon
        })
    };
    column![
        row![header, close].align_y(Center),
        Space::new().height(12),
        entry(Page::General, Icon::Settings),
        entry(Page::Appearance, Icon::Palette),
        entry(Page::Apps, crate::icons::TRAY),
        container(layout::separator()).padding(8),
        entry(Page::Taskbar, Icon::Monitor),
        entry(Page::Status, Icon::Bell),
        entry(Page::Search, Icon::Search),
        entry(Page::About, Icon::Info),
        mouse_area(Space::new().height(Fill).width(Fill)).on_press(Message::Drag),
    ]
    .spacing(4)
    .padding(iced::Padding::from(16).top(24))
    .height(Fill)
    .into()
}

pub(super) fn footer_action(
    action: Element<'static, Message>,
) -> Element<'static, Message> {
    container(action)
        .style(|theme: &Theme| {
            let ink = theme.palette().text;
            container::Style::default()
                .background(ink.scale_alpha(0.045))
                .border(
                    iced::border::rounded(6)
                        .width(1)
                        .color(ink.scale_alpha(0.10)),
                )
        })
        .into()
}

/// Match the centered content and side insets of `settings::preferences`
/// for controls that stay outside the scrolling viewport.
pub(super) fn fixed_strip<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(
        container(content)
            .width(Fill)
            .max_width(864)
            .padding([0, 8]),
    )
    .center_x(Fill)
    .padding(iced::Padding::ZERO.right(layout::SCROLLBAR_GUTTER))
    .into()
}

pub(super) fn section<'a, M: 'a>(
    title: &str,
    items: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column![
        lotus_framework_ui::workspace::heading(title, None, None),
        settings::preference_group(items)
    ]
    .spacing(8)
    .into()
}

pub(super) fn switch<M: Clone + 'static>(
    icon: Icon,
    label: &str,
    value: bool,
    on_toggle: fn(bool) -> M,
) -> Element<'static, M> {
    lotus_framework_ui::ui::switch(label, value, on_toggle(!value))
        .preference(icon)
        .view()
}

pub(super) fn mark<'a, M: 'a>(size: f32) -> Element<'a, M> {
    use iced::widget::image;

    static MARK: std::sync::OnceLock<Option<image::Handle>> = std::sync::OnceLock::new();
    let mark = MARK.get_or_init(|| {
        let pixels = super::logo()?;
        Some(image::Handle::from_rgba(
            pixels.width(),
            pixels.height(),
            pixels.into_raw(),
        ))
    });
    match mark {
        Some(handle) => image(handle.clone())
            .filter_method(image::FilterMethod::Nearest)
            .width(size)
            .height(size)
            .into(),
        None => Space::new().into(),
    }
}

// Opened identifies the dock. The supervisor stamps its own version on the
// child environment, and Settings can be reopened from a third release.
fn running_versions(dock: &str, mode: DesktopMode) -> Element<'static, Message> {
    let settings = env!("CARGO_PKG_VERSION");
    let details = match mode {
        DesktopMode::Shell => {
            let shell = std::env::var("LOTUS_SUPERVISOR_VERSION")
                .ok()
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| "unknown".into());
            format!("shell {shell}\ndock {dock}\nsettings {settings}")
        }
        DesktopMode::Preview => format!("dock {dock}\nsettings {settings}"),
    };
    surfaces::help(
        theme::caption(format!("dock {dock}")),
        details,
        iced::widget::tooltip::Position::Top,
    )
}

pub(super) fn identity(
    dock: &str,
    mode: DesktopMode,
    update: Option<Element<'static, Message>>,
) -> Element<'static, Message> {
    let brand = column![mark(68.0), wordmark(44.0), running_versions(dock, mode)]
        .align_x(Center)
        .spacing(8);
    let tools = button(
        row![
            Icon::Wrench.glyph_with(
                lotus_framework_ui::icons::GlyphSize::Small,
                lotus_framework_ui::icons::GlyphTone::Muted,
            ),
            theme::caption("tools and recovery")
        ]
        .align_y(Center)
        .spacing(6),
    )
    .padding([8, 12])
    .style(button::text)
    .on_press(Message::Page(Page::Support));
    let tools = popup::trigger_control("lotus-tools", tools, Message::Page(Page::Support));
    // The update slot stays the same height through checking, download and handoff.
    let gap = |weight| Space::new().height(iced::FillPortion(weight));
    column![
        gap(5),
        brand,
        gap(3),
        container(update.unwrap_or_else(|| Space::new().into()))
            .height(88)
            .center_x(Fill),
        gap(6),
        tools,
    ]
    .padding(iced::Padding::ZERO.right(layout::SCROLLBAR_GUTTER))
    .align_x(Center)
    .width(Fill)
    .height(Fill)
    .into()
}
