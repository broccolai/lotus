//! The split, tinted window and wordmark shared by Lotus settings and setup.
use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Center, Element, Fill, Font, Theme, font};
use lotus_framework_ui::controls::{ActionHeight, ActionWidth, Button, IconButton};
use lotus_framework_ui::icons::Icon;
use lotus_framework_ui::{about, layout, theme};

use super::{ACTIVE_SETTINGS_PAGE, Message, Page, Settings};

pub(super) fn wordmark(size: f32) -> iced::widget::Text<'static> {
    text("lotus").size(size).font(Font {
        weight: font::Weight::Bold,
        ..Font::with_name("Georgia")
    })
}

pub(super) fn sidebar(app: &Settings) -> lotus_framework_ui::desktop::Window<'_, Message> {
    let navigation = iced::widget::responsive(move |size| navigation(app, size.height));
    let accent = app.session.as_ref().map_or_else(
        || theme::Preset::Lotus.palette().accent,
        |session| session.draft.accent(),
    );
    lotus_framework_ui::desktop::Window::sidebar(navigation.into(), 208.0, accent)
}

pub(super) fn page(body: Element<'_, Message>) -> Element<'_, Message> {
    let drag = mouse_area(Space::new().height(16).width(Fill)).on_press(Message::Drag);
    container(column![drag, body])
        .padding(iced::Padding::new(0.0).horizontal(24).bottom(14))
        .width(Fill)
        .height(Fill)
        .into()
}

fn navigation(app: &Settings, height: f32) -> Element<'static, Message> {
    let compact = height < 540.0;
    let header = mouse_area(
        container(wordmark(22.0))
            .center_y(if compact {
                44
            } else {
                52
            })
            .padding([0, 20])
            .width(Fill),
    )
    .on_press(Message::Drag);
    let close = IconButton::new(Icon::Close, Message::Close)
        .hint("Close")
        .view();
    let enabled = !app.support.restart_required();
    let entry = |page| destination(page, app.page, enabled, height);
    let phase = app
        .updates
        .as_ref()
        .map(|updates| updates.view(false).phase);
    let (label, action) = match phase {
        Some(about::Phase::Idle | about::Phase::Current) => {
            ("Check for updates", Message::CheckUpdates)
        }
        Some(about::Phase::Checking) => ("Checking...", Message::Page(Page::About)),
        Some(_) => ("View update", Message::Page(Page::About)),
        None => ("Updates unavailable", Message::Page(Page::About)),
    };
    let update = Button::new(
        label,
        (enabled
            && app.updates.is_some()
            && app
                .session
                .as_ref()
                .is_some_and(|session| session.pending.is_none()))
        .then_some(action),
    )
    .width(ActionWidth::Fill)
    .height(ActionHeight::Large)
    .view();
    let update = if app.page == Page::About && !matches!(phase, Some(about::Phase::Idle)) {
        Space::new().height(44).into()
    } else {
        footer_action(update)
    };
    column![
        row![header, close].align_y(Center),
        Space::new().height(if compact {
            0
        } else {
            22
        }),
        entry(Page::General),
        entry(Page::Appearance),
        entry(Page::Apps),
        container(layout::separator()).padding([6, 16]),
        entry(Page::Taskbar),
        entry(Page::Status),
        entry(Page::Search),
        mouse_area(Space::new().height(Fill).width(Fill)).on_press(Message::Drag),
        entry(Page::About),
        update,
    ]
    .spacing(if compact {
        3
    } else {
        6
    })
    .padding(14)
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

pub(super) fn line<'a, M: 'a>(label: &str, value: Element<'a, M>) -> Element<'a, M> {
    // Color swatches and paired actions can wrap. Reserve one control height,
    // but let additional lines enlarge the row before placing its divider.
    container(
        row![
            container(theme::body(label)).center_y(32),
            container(value).width(Fill).align_x(iced::Right),
        ]
        .align_y(Center)
        .spacing(12),
    )
    .padding([0, 8])
    .width(Fill)
    .into()
}

pub(super) fn rows<'a, M: 'a>(
    items: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    layout::divided_rows(
        items
            .into_iter()
            .map(|item| container(item).padding([8.5, 0.0]).width(Fill).into()),
        layout::RowDivider::Text,
    )
}

fn destination(
    page: Page,
    active: Page,
    enabled: bool,
    height: f32,
) -> Element<'static, Message> {
    let selected = page == active || (page == Page::About && active == Page::Support);
    let marker = container(Space::new().width(3).height(20)).style(move |theme: &Theme| {
        if selected {
            container::Style::default()
                .background(theme.palette().text)
                .border(iced::border::rounded(2))
        } else {
            container::Style::default()
        }
    });
    let label = theme::body(page.title().to_lowercase());
    let content = if page == Page::About {
        // Balance the selection bar so the footer label stays on the sidebar axis.
        row![
            marker,
            container(label).center_x(Fill),
            Space::new().width(3)
        ]
    } else {
        row![marker, label].spacing(13)
    };
    let item = button(container(content.align_y(Center)).center_y(Fill))
        .width(Fill)
        .height(if height < 540.0 {
            36
        } else {
            44
        })
        .padding([0, 4])
        .on_press_maybe(enabled.then_some(Message::Page(page)))
        .style(move |theme, state| {
            let opacity = match state {
                button::Status::Pressed => 0.18,
                button::Status::Hovered if selected => 0.16,
                _ if selected => 0.12,
                button::Status::Hovered => 0.07,
                _ => 0.0,
            };
            let ink = theme.palette().text;
            button::Style {
                background: Some(iced::Color::WHITE.scale_alpha(opacity * 2.5).into()),
                text_color: ink.scale_alpha(if state == button::Status::Disabled {
                    0.5
                } else {
                    1.0
                }),
                border: iced::border::rounded(6),
                ..Default::default()
            }
        });
    if selected && enabled {
        lotus_framework_ui::popup::trigger_control(
            ACTIVE_SETTINGS_PAGE,
            item,
            Message::Page(page),
        )
    } else {
        item.into()
    }
}

pub(super) fn section<'a, M: 'a>(
    title: &str,
    items: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column![
        container(layout::section_heading(title)).padding([0, 8]),
        rows(items)
    ]
    .spacing(4)
    .into()
}

pub(super) fn range<'a, M: 'a>(
    label: &str,
    slider: Element<'a, M>,
    readout: String,
) -> Element<'a, M> {
    line(
        label,
        lotus_framework_ui::settings::range_readout(slider, readout),
    )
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

pub(super) fn identity(
    version: &str,
    channel: &str,
    update: Option<about::Update<'_>>,
) -> Element<'static, Message> {
    let brand = column![
        mark(64.0),
        wordmark(44.0),
        theme::caption(format!("{version}  /  {channel}")),
        Button::new("Tools and recovery", Message::Page(Page::Support)).view()
    ]
    .align_x(Center)
    .spacing(8);
    let Some(update) = update.filter(|update| {
        update.error.is_some() || !matches!(update.phase, about::Phase::Idle)
    }) else {
        return container(brand).center(Fill).into();
    };
    let details = lotus_framework_ui::updates::section(update)
        .map(|action| Message::Update(about::Event::Update(action)));
    let content = column![brand, details]
        .align_x(Center)
        .spacing(24)
        .padding(24);
    layout::scroll(container(content).center_x(Fill), None)
}
