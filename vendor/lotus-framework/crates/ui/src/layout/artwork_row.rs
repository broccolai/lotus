use iced::widget::{Space, button, column, container, hover, image, row, stack};
use iced::{Center, ContentFit, Element, Fill};
use lotus_framework_core::theme::metrics::{CONTROL, CONTROL_RADIUS, GAP, UNIT};

use super::{actions, row_content, text_stack};
use crate::controls::{self, ActionHeight, ActionWidth};
use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::theme::TextRole;
use crate::typography;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArtworkRowSize {
    /// Compact catalogue rows with 20-DIP artwork and a compact primary action.
    Compact,
    /// Standard list rows with 32-DIP artwork and a regular primary action.
    Standard,
}

pub struct RowAction<'a, M> {
    pub label: &'a str,
    pub message: Option<M>,
}

pub struct ArtworkActionRow<'label, 'a, M> {
    pub title: &'label str,
    pub detail: Option<&'label str>,
    pub artwork: Option<image::Handle>,
    pub subdued: bool,
    pub action: RowAction<'label, M>,
    pub link: Option<RowAction<'label, M>>,
    pub utility: Option<Element<'a, M>>,
}

/// Give an artwork row an aligned primary action and optional independent controls.
pub fn artwork_action_row<'a, M: Clone + 'a>(
    size: ArtworkRowSize,
    entry: ArtworkActionRow<'_, 'a, M>,
) -> Element<'a, M> {
    let (artwork_side, button_height) = match size {
        ArtworkRowSize::Compact => (20.0, ActionHeight::Compact),
        ArtworkRowSize::Standard => (CONTROL, ActionHeight::Regular),
    };
    let tone = if entry.subdued {
        GlyphTone::Muted
    } else {
        GlyphTone::Text
    };
    let title = typography::ellipsized_tone(entry.title, TextRole::Body, tone);
    let label = text_stack(
        title,
        entry
            .detail
            .map(|detail| typography::ellipsized(detail, TextRole::Caption)),
    );
    let mut content = row![artwork_slot(entry.artwork, artwork_side), label]
        .width(Fill)
        .spacing(GAP)
        .align_y(Center);
    if let Some(link) = entry.link {
        content = content.push(controls::link(link.label, link.message));
    }
    let action = controls::Button::<M>::new(entry.action.label, entry.action.message)
        .width(ActionWidth::Row)
        .height(button_height);
    content = content.push(action);
    if let Some(utility) = entry.utility {
        content = content.push(container(utility).center(CONTROL));
    }
    match size {
        ArtworkRowSize::Compact => content.into(),
        ArtworkRowSize::Standard => row_content(content),
    }
}

/// Equal-width artwork cells. A partial last row keeps the same column positions.
pub fn artwork_grid<'a, M: 'a>(
    items: impl IntoIterator<Item = Element<'a, M>>,
    columns: std::num::NonZeroUsize,
) -> Element<'a, M> {
    let mut items = items.into_iter().peekable();
    let mut grid = column![].spacing(GAP);
    while items.peek().is_some() {
        let cells = (0..columns.get()).map(|_| {
            container(items.next().unwrap_or_else(|| Space::new().into()))
                .width(Fill)
                .into()
        });
        grid = grid.push(row(cells).spacing(GAP));
    }
    grid.into()
}

/// Align a named collection and its equal-width artwork slots. Headers sit in
/// a control row, while body rows sit inside the list's scrollbar gutter.
pub fn artwork_columns<'a, M: 'a>(
    name: Element<'a, M>,
    cells: impl IntoIterator<Item = Element<'a, M>>,
    role: ArtworkColumns,
) -> Element<'a, M> {
    let inset = match role {
        ArtworkColumns::Heading => {
            iced::Padding::ZERO.right(super::SCROLLBAR_WIDTH + super::SCROLLBAR_GAP)
        }
        ArtworkColumns::Entry => iced::Padding::from([UNIT, GAP]),
    };
    let slots = row(cells
        .into_iter()
        .map(|cell| container(cell).center_x(Fill).into()))
    .align_y(Center)
    .spacing(GAP)
    .width(Fill);
    container(
        row![container(name).width(208), slots]
            .spacing(GAP)
            .align_y(Center),
    )
    .padding(inset)
    .width(Fill)
    .into()
}

#[derive(Clone, Copy)]
pub enum ArtworkColumns {
    Heading,
    Entry,
}

/// When the whole row is marked, repeat its heart only under the pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ArtworkSelection {
    Off,
    Individual,
    WholeRow,
}

pub fn artwork_cell<'a, M: Clone + 'a>(
    artwork: Option<image::Handle>,
    selection: ArtworkSelection,
    message: M,
    id: iced::widget::Id,
) -> Element<'a, M> {
    let selected = selection != ArtworkSelection::Off;
    let image =
        marked_artwork(artwork, selected, selection == ArtworkSelection::Individual);
    let choice = button(image)
        .padding(GAP)
        .width(Fill)
        .on_press(message.clone())
        .style(move |theme, status| controls::selection_style(selected, theme, status));
    crate::focus::named_action(choice.into(), message, Some(id))
}

fn marked_artwork<'a, M: 'a>(
    artwork: Option<image::Handle>,
    selected: bool,
    persistent: bool,
) -> Element<'a, M> {
    let indicator = if selected {
        Icon::HeartFilled
    } else {
        Icon::Heart
    };
    let tone = if selected {
        GlyphTone::Accent
    } else {
        GlyphTone::Muted
    };
    let art = container(artwork_slot(artwork, 56.0)).center_x(Fill);
    let mark = container(indicator.glyph_with(GlyphSize::Small, tone))
        .width(Fill)
        .align_x(iced::Right);
    if persistent {
        stack![art, mark].into()
    } else {
        hover(art, mark)
    }
}

/// A single focus target for the entire entry. The trailing glyph indicates
/// the action and can carry its state without tinting the whole row.
pub fn artwork_detail_action<'a, M: Clone + 'a>(
    title: impl Into<String>,
    detail: impl Into<String>,
    artwork: Option<image::Handle>,
    icon: Icon,
    highlighted: bool,
    message: M,
    id: iced::widget::Id,
) -> Element<'a, M> {
    let tone = if highlighted {
        GlyphTone::Accent
    } else {
        GlyphTone::Muted
    };
    let indicator = icon.glyph_with(GlyphSize::Standard, tone);
    artwork_detail_with_indicator(title, detail, artwork, indicator, message, id)
}

/// A single focusable artwork action with a passive trailing indicator.
pub fn artwork_detail_with_indicator<'a, M: Clone + 'a>(
    title: impl Into<String>,
    detail: impl Into<String>,
    artwork: Option<image::Handle>,
    indicator: Element<'a, M>,
    message: M,
    id: iced::widget::Id,
) -> Element<'a, M> {
    let content = artwork_detail(title, detail, artwork, indicator);
    controls::row_action(
        button(content).width(Fill).padding(0),
        Some(message),
        Some(id),
        super::CONTROL_RADIUS,
        controls::ButtonStyle::RowSelection(false),
    )
}

/// A two-line catalogue entry with large artwork and one independent action.
pub fn artwork_detail<'a, M: 'a>(
    title: impl Into<String>,
    detail: impl Into<String>,
    artwork: Option<image::Handle>,
    action: Element<'a, M>,
) -> Element<'a, M> {
    container(actions([
        artwork_slot(artwork, 56.0),
        text_stack(
            typography::ellipsized(title, TextRole::Body),
            Some(typography::ellipsized_tone(
                detail,
                TextRole::Caption,
                GlyphTone::Muted,
            )),
        ),
        container(action).center(CONTROL).into(),
    ]))
    .width(Fill)
    .padding(GAP)
    .into()
}

/// Untinted game artwork, fitted without distortion and clipped to shared corners.
pub fn artwork_image<'a, M: 'a>(handle: image::Handle, side: f32) -> Element<'a, M> {
    image(handle)
        .width(side)
        .height(side)
        .content_fit(ContentFit::Contain)
        .border_radius(CONTROL_RADIUS)
        .into()
}

fn artwork_slot<'a, M: 'a>(artwork: Option<image::Handle>, side: f32) -> Element<'a, M> {
    match artwork {
        Some(handle) => artwork_image(handle, side),
        None => Space::new().width(side).height(side).into(),
    }
}
