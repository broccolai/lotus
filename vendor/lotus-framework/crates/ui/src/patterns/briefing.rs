//! Reusable profile covers, summary sections and aligned readouts.
use iced::advanced::image::Renderer as _;
use iced::widget::{Space, column, container, image, row, stack};
use iced::{Border, ContentFit, Element, Fill, Point, Rectangle};
use lotus_framework_core::theme::metrics::{
    COMPACT_CONTROL, CONTROL, GAP, INSET, PANEL_RADIUS, SECTION_GAP, UNIT,
};

use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::theme::{self, TextRole};
use crate::{layout, rounded_clip, typography, workspace};

/// Shared artwork slot for single-line briefing rows.
pub const ROW_ART: f32 = COMPACT_CONTROL;

pub enum Portrait<'a, M> {
    Image(image::Handle),
    Placeholder(Element<'a, M>),
}

pub struct Backdrop {
    pub image: image::Handle,
    pub opacity: f32,
}

pub struct Hero<'a, M> {
    pub title: String,
    pub portrait: Portrait<'a, M>,
    pub backdrop: Option<Backdrop>,
    pub details: Vec<Element<'a, M>>,
    pub utility: Option<Element<'a, M>>,
}

/// A stable identity mark while portrait artwork is unavailable.
pub fn profile_placeholder<'a, M: 'a>(name: Option<&str>) -> Element<'a, M> {
    let mark = name
        .and_then(|name| name.chars().find(|ch| ch.is_alphanumeric()))
        .map_or_else(
            || Icon::Profile.glyph_with(GlyphSize::Large, GlyphTone::Muted),
            |initial| {
                theme::text(TextRole::DisplayTitle, initial.to_uppercase().to_string())
                    .into()
            },
        );
    container(mark)
        .center(Fill)
        .style(|theme: &iced::Theme| {
            let tint = theme.palette().primary;
            container::Style::default()
                .background(theme::chrome(theme).scale_alpha(0.84))
                .color(tint)
                .border(Border::default().rounded(PANEL_RADIUS))
        })
        .into()
}

/// Character or project identity over a cover that uses the space above the rows.
pub fn cover<'a, M: 'a>(hero: Hero<'a, M>) -> Element<'a, M> {
    const PORTRAIT_SIZE: f32 = 80.0;
    let portrait: Element<'a, M> = match hero.portrait {
        Portrait::Image(handle) => container(cover_image(handle, true, 1.0))
            .center(PORTRAIT_SIZE)
            .into(),
        Portrait::Placeholder(body) => container(body).center(PORTRAIT_SIZE).into(),
    };
    let title = typography::ellipsized_with_font(
        hero.title,
        TextRole::DisplayTitle,
        iced::Font {
            weight: iced::font::Weight::Semibold,
            ..theme::BODY_FONT
        },
    );
    let details = column([title].into_iter().chain(hero.details)).spacing(UNIT);
    let identity = row![portrait, details].align_y(iced::Center).spacing(INSET);
    let foreground = container(identity).padding([32.0, 24.0]).width(Fill);
    let Some(backdrop) = hero.backdrop else {
        return foreground.into();
    };
    let art = cover_image(backdrop.image, false, backdrop.opacity);
    let scrim = container(Space::new().width(Fill).height(Fill)).style(|theme| {
        let tint = theme::chrome(theme);
        container::Style::default()
            .border(Border::default().rounded(iced::border::top(theme::WORKSPACE_RADIUS)))
            .background(tint.scale_alpha(0.32))
    });
    // Iced clips overlay layers against the stack bounds, but draws its first layer directly.
    let mut layers = stack![
        Space::new().width(Fill).height(Fill),
        art,
        scrim,
        foreground.align_y(iced::Bottom).height(Fill),
    ]
    .width(Fill)
    .height(Fill)
    .clip(true);
    if let Some(utility) = hero.utility {
        layers = layers.push(
            container(utility)
                .width(Fill)
                .height(Fill)
                .align_x(iced::Right)
                .align_y(iced::Bottom)
                .padding(INSET),
        );
    }
    container(layers)
        .width(Fill)
        .height(PORTRAIT_SIZE + 64.0)
        .clip(true)
        .into()
}

/// Match headings to the artwork and trailing value in a summary row.
pub fn heading<'a, M: 'a>(
    icon: Icon,
    title: impl Into<String>,
    value: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let label = layout::icon_label(icon, layout::section_heading(title));
    layout::control_row(
        row![container(label).width(Fill)]
            .extend(value)
            .align_y(iced::Center),
    )
}

/// Keep the same clearance on both sides of every briefing divider.
pub fn section<'a, M: 'a>(
    heading: Element<'a, M>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    column![heading, layout::separator(), content.into()]
        .spacing(GAP)
        .width(Fill)
        .into()
}

fn briefing_title<'a, M: 'a>(title: String) -> Element<'a, M> {
    typography::ellipsized_with_font(
        title,
        TextRole::Body,
        iced::Font {
            weight: iced::font::Weight::Semibold,
            ..theme::BODY_FONT
        },
    )
}

fn cover_image<'a, M: 'a>(
    handle: iced::widget::image::Handle,
    rounded_bottom: bool,
    opacity: f32,
) -> Element<'a, M> {
    rounded_clip::image_layer_with_radius(
        move |renderer, size| {
            let dimensions = renderer.measure_image(&handle)?;
            let fit =
                ContentFit::Cover.fit((dimensions.width, dimensions.height).into(), size);
            let origin = Point::new(
                (size.width - fit.width) * 0.5,
                (size.height - fit.height) * 0.5,
            );
            Some((handle.clone(), Rectangle::new(origin, fit)))
        },
        rounded_bottom,
        opacity,
        if rounded_bottom {
            PANEL_RADIUS
        } else {
            theme::WORKSPACE_RADIUS
        },
    )
}

/// A metric with leading artwork and a trailing numeric readout.
pub fn metric<'a, M: 'a>(
    artwork: iced::widget::image::Handle,
    label: impl Into<String>,
    value: Element<'a, M>,
) -> Element<'a, M> {
    row![
        layout::artwork_image(artwork, ROW_ART),
        typography::ellipsized(label, TextRole::Body),
        container(value).clip(true),
    ]
    .spacing(GAP)
    .align_y(iced::Center)
    .into()
}

/// Measure the secondary column once for the group, including rows without a bonus.
pub struct MetricColumn {
    extra_width: f32,
}

impl MetricColumn {
    pub fn new<'a>(extras: impl IntoIterator<Item = &'a str>) -> Self {
        let role = TextRole::Number;
        let extra_width = extras
            .into_iter()
            .map(|value| {
                typography::measure(value, role.metrics().0, theme::font(role)).ceil()
            })
            .fold(0.0, f32::max);
        Self { extra_width }
    }

    pub fn value<'a, M: 'a>(
        &self,
        primary: String,
        extra: Option<String>,
    ) -> Element<'a, M> {
        use typography::ReadoutStyle::Row;
        use typography::live_readout;
        let primary = live_readout(primary, Row, GlyphTone::Text);
        if self.extra_width == 0.0 {
            return primary;
        }
        let extra = live_readout(extra.unwrap_or_default(), Row, GlyphTone::Muted);
        row![
            primary,
            container(extra)
                .width(self.extra_width)
                .align_x(iced::Right)
        ]
        .spacing(GAP)
        .into()
    }
}

/// Separate groups with whitespace. Preserve room for the last row at compact heights.
pub fn following_section<'a, M: 'a>(
    window_height: f32,
    heading: Element<'a, M>,
    content: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    let minimum = crate::desktop::WindowRole::Workspace.minimum_size().height;
    let extra = (window_height - minimum).clamp(0.0, INSET);
    container(section(heading, content))
        .padding(iced::Padding::ZERO.top(SECTION_GAP + extra))
        .into()
}

/// Keep the optional summary action visible while the sections scroll.
pub fn split<'a, M: 'a>(
    header: Element<'a, M>,
    summary: impl IntoIterator<Item = Element<'a, M>>,
    footer: Option<Element<'a, M>>,
    detail: Element<'a, M>,
) -> Element<'a, M> {
    let body =
        workspace::briefing_panes(column(summary).spacing(GAP).into(), footer, detail);
    workspace::reading_pane(column![header, body].into())
}

/// One compact summary with optional leading media and an independent action.
pub fn shortcut<'a, M: 'a>(
    preview: Option<Element<'a, M>>,
    title: String,
    detail: String,
    action: Element<'a, M>,
) -> Element<'a, M> {
    let place = column![
        briefing_title(title),
        typography::ellipsized_tone(detail, TextRole::Caption, GlyphTone::Muted)
    ]
    .spacing(UNIT)
    .width(Fill);
    let line = row(preview.map(|image| container(image).center(40).into()))
        .push(place)
        .push(action)
        .spacing(GAP)
        .align_y(iced::Center)
        .height(40);
    container(line)
        .padding(iced::Padding::ZERO.left(GAP))
        .into()
}

/// Keep the header action available when the list is empty.
pub fn scrolling_section<'a, M: 'a>(
    icon: Icon,
    title: impl Into<String>,
    rows: impl IntoIterator<Item = Element<'a, M>>,
    empty: impl Into<String>,
    action: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let label = layout::icon_label(icon, layout::section_heading(title));
    let header = row![container(label).width(Fill)]
        .extend(action)
        .align_y(iced::Center)
        .height(CONTROL);
    let mut rows = rows.into_iter().peekable();
    let body: Element<'a, M> = if rows.peek().is_none() {
        container(layout::empty_state(empty, None))
            .height(Fill)
            .into()
    } else {
        layout::edge_scrollable_area(column(rows))
            .height(Fill)
            .into()
    };
    section(header.into(), body)
}
