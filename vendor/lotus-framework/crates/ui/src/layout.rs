//! Scroll areas, list rows and shared content alignment.

mod artwork_row;
mod changing_artwork;
mod progress_feedback;
mod progress_row;
mod scroll_hint;

pub use artwork_row::{
    ArtworkActionRow, ArtworkColumns, ArtworkRowSize, ArtworkSelection, RowAction,
    artwork_action_row, artwork_cell, artwork_columns, artwork_detail,
    artwork_detail_action, artwork_detail_with_indicator, artwork_grid, artwork_image,
};
pub use changing_artwork::changing_artwork;
use iced::widget::{Id, Space, button, column, container, row, scrollable, tooltip};
use iced::{Border, Center, Color, Element, Fill, Padding, Theme};
use lotus_framework_core::theme::metrics::{
    COMPACT_CONTROL, CONTROL, CONTROL_RADIUS, EVENT_ICON_SIZE, EVENT_ROW_HEIGHT, GAP,
    PANEL_RADIUS, ROW, UNIT,
};
pub use progress_feedback::{ProgressAnimation, ProgressFeedback, feedback_progress_row};
pub use progress_row::{
    ProgressReadoutColumn, ProgressReadoutFormat, ProgressRow, ProgressRowOptions,
    ProgressValue, progress_row,
};
pub(crate) use scroll_hint::{ScrollSurface, with_scroll_hint};

use crate::controls::{self, ButtonStyle};
use crate::icons::{GlyphSize, GlyphTone, Icon};
use crate::surfaces;
use crate::theme::{self, TextRole};
use crate::typography::{self, ReadoutColor, ReadoutStyle};

const PREVIEW_ROW_HEIGHT: f32 = 52.0;
// Keep the same 20-DIP gutter. The pointer gets more of it than the artwork.
const SCROLLBAR_WIDTH: f32 = GAP + UNIT;
const SCROLLBAR_GAP: f32 = GAP;
/// Width reserved for the scrollbar and gap on all preference pages.
pub const SCROLLBAR_GUTTER: f32 = SCROLLBAR_WIDTH + SCROLLBAR_GAP;

pub(crate) const SELECTION_INSET: f32 = GAP;

/// A trailing command with the same reserved width in every row.
pub fn command_row<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    command: controls::Button<M>,
) -> Element<'a, M> {
    toolbar(
        content.into(),
        command.width(controls::ActionWidth::Row).view(),
    )
}

/// Give the leading action remaining space and fit the optional alternative.
pub fn command_group<'a, M: Clone + 'a>(
    leading: controls::Button<M>,
    alternative: Option<controls::Button<M>>,
) -> Element<'a, M> {
    let first = leading.width(controls::ActionWidth::Fill).view();
    row_content(actions(
        std::iter::once(first).chain(alternative.map(controls::Button::view)),
    ))
}

pub fn actions<'a, M: 'a>(
    items: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    row(items).spacing(GAP).align_y(Center).into()
}

pub fn choices<'a, M: 'a>(
    items: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    row(items).spacing(UNIT).align_y(Center).into()
}

pub fn toolbar<'a, M: 'a>(
    search: impl Into<Element<'a, M>>,
    utilities: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    row![search.into(), utilities.into()]
        .spacing(GAP)
        .align_y(Center)
        .height(CONTROL)
        .into()
}

pub fn text_stack<'a, M: 'a>(
    title: impl Into<Element<'a, M>>,
    detail: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let line = |text, role: TextRole| {
        container(text)
            .width(Fill)
            .height(role.metrics().1)
            .clip(true)
    };
    let content = column![line(title.into(), TextRole::Body)].width(Fill);
    let content = match detail {
        Some(detail) => content.push(line(detail, TextRole::Caption)),
        None => content,
    };
    content.into()
}

/// The standard frame for passive and selectable list content.
pub fn row_content<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    row_frame(content, GAP, ROW)
}

/// Keep labels and two trailing metrics aligned in a header and its rows.
pub fn metric_columns<'a, M: 'a>(
    label: impl Into<Element<'a, M>>,
    detail: impl Into<Element<'a, M>>,
    value: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    row![
        container(label).width(Fill),
        container(detail).width(88).align_x(iced::Right),
        container(value).width(88).align_x(iced::Right),
    ]
    .align_y(Center)
    .spacing(GAP)
    .into()
}

/// Share column edges between a quantity editor, outstanding count and amount.
/// Use the same layout for headings so the units column stays fixed.
pub fn quantity_columns<'a, M: 'a>(
    name: impl Into<Element<'a, M>>,
    quantity: impl Into<Element<'a, M>>,
    count: impl Into<Element<'a, M>>,
    amount: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    row![
        container(name).width(Fill),
        container(quantity).center_x(crate::fields::QUANTITY_WIDTH),
        container(count)
            .width(64)
            .align_x(iced::Right)
            .padding(Padding::ZERO.right(2.0 * GAP)),
        container(amount).width(112).align_x(iced::Right),
    ]
    .spacing(GAP)
    .align_y(Center)
    .into()
}

/// Trace a row across columns without adding a button or a second focus target.
pub fn data_row<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    crate::motion::row_hover(row_content(content), true, CONTROL_RADIUS, 0.045)
}

/// Use the same symbol position for property labels and section titles.
pub fn icon_label<'a, M: 'a>(
    icon: Icon,
    label: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    row![
        icon.glyph_with(GlyphSize::Standard, GlyphTone::Muted),
        label.into()
    ]
    .align_y(Center)
    .spacing(GAP)
    .into()
}

/// Pair a property with its value on the summary's existing content edges.
pub fn property_row<'a, M: 'a>(
    icon: Icon,
    name: impl Into<String>,
    value: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    row![
        icon_label(icon, theme::body(name)),
        Space::new().width(Fill),
        value.into()
    ]
    .align_y(Center)
    .height(CONTROL)
    .into()
}

/// Align toolbar controls with list artwork without increasing the control height.
pub fn control_row<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    row_frame(content, GAP, CONTROL)
}

/// Expanded facts beneath a selectable row, aligned to its content inset.
pub fn row_details<'a, M: 'a>(
    lines: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    container(column(lines).spacing(GAP))
        .padding([GAP, SELECTION_INSET])
        .width(Fill)
        .into()
}

fn row_frame<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    inset: f32,
    height: f32,
) -> Element<'a, M> {
    container(content)
        .padding([0.0, inset])
        .height(height)
        .width(Fill)
        .align_y(Center)
        .into()
}

/// One hit target around passive content. The default supplies list geometry.
/// Use framed content when an existing layout already owns the insets.
#[must_use]
pub struct ListRow<'a, M> {
    content: Element<'a, M>,
    message: Option<M>,
    frame: RowFrame,
    selected: bool,
}

enum RowFrame {
    List,
    Content,
    Disclosure,
}

impl<'a, M: Clone + 'a> ListRow<'a, M> {
    pub fn with_icon(
        icon: Icon,
        label: impl Into<String>,
        message: impl Into<Option<M>>,
    ) -> Self {
        let (size, height) = TextRole::Body.metrics();
        let label = typography::compact_label(
            label,
            size,
            height,
            iced::alignment::Horizontal::Left,
        );
        Self::new(control_row(icon_label(icon, label)), message).framed()
    }

    pub fn new(content: impl Into<Element<'a, M>>, message: impl Into<Option<M>>) -> Self {
        Self {
            content: content.into(),
            message: message.into(),
            frame: RowFrame::List,
            selected: false,
        }
    }
    pub fn selected(mut self, value: bool) -> Self {
        self.selected = value;
        self
    }
    pub fn framed(mut self) -> Self {
        self.frame = RowFrame::Content;
        self
    }
    pub fn disclosure(mut self, expanded: bool) -> Self {
        self.frame = RowFrame::Disclosure;
        self.selected = expanded;
        self
    }
    pub fn view(self) -> Element<'a, M> {
        let Self {
            content,
            message,
            frame,
            selected,
        } = self;
        let content = match frame {
            RowFrame::List => row_frame(content, SELECTION_INSET, ROW),
            RowFrame::Content => content,
            RowFrame::Disclosure => disclosure_content(content, selected),
        };
        controls::row_action(
            button(content).padding(0).width(Fill),
            message,
            None,
            CONTROL_RADIUS,
            ButtonStyle::RowSelection(selected),
        )
    }
}

impl<'a, M: Clone + 'a> From<ListRow<'a, M>> for Element<'a, M> {
    fn from(value: ListRow<'a, M>) -> Self {
        value.view()
    }
}

fn disclosure_content<'a, M: 'a>(
    content: Element<'a, M>,
    expanded: bool,
) -> Element<'a, M> {
    let icon = if expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let chevron = icon.tinted(12.0, move |theme| {
        if expanded {
            theme.palette().primary
        } else {
            theme::MUTED_TEXT
        }
    });
    let line = row![content, container(chevron).center(CONTROL)]
        .align_y(Center)
        .spacing(UNIT);
    line.into()
}

const SQUARE_SIDE: f32 = 64.0;
const TILE_WIDTH: f32 = SQUARE_SIDE + 2.0 * GAP;
const TILE_HEIGHT: f32 = SQUARE_SIDE + TextRole::Caption.metrics().1 + 2.0 * GAP;

/// Frame the entire artwork choice, including its padding, as one target.
pub fn artwork_tile<'a, M: Clone + 'a>(
    content: Element<'a, M>,
    caption: impl Into<String>,
    selected: bool,
    message: M,
    id: Id,
) -> Element<'a, M> {
    let caption = theme::caption(caption)
        .color(theme::MUTED_TEXT)
        .width(Fill)
        .align_x(Center)
        .wrapping(iced::widget::text::Wrapping::None);
    let tile = column![
        container(content).center(SQUARE_SIDE).clip(true),
        container(caption)
            .center_y(TextRole::Caption.metrics().1)
            .clip(true),
    ]
    .width(SQUARE_SIDE)
    .align_x(Center);
    let button = button(tile)
        .padding(GAP)
        .width(TILE_WIDTH)
        .height(TILE_HEIGHT);
    controls::framed_action(
        button,
        Some(message),
        Some(id),
        PANEL_RADIUS,
        move |theme, status| {
            let mut style = controls::selection_style(false, theme, status);
            if selected {
                let accent = theme.palette().primary;
                if status == button::Status::Active {
                    style.background = Some(accent.scale_alpha(0.085).into());
                }
                style.border = style.border.width(1.0).color(accent.scale_alpha(0.25));
            }
            style
        },
    )
}

/// Keep vacant slots in place. Only scroll when equal-width cells cannot fit.
pub fn artwork_strip<'a, M: 'a>(
    slots: impl ExactSizeIterator<Item = Option<Element<'a, M>>>,
    width: f32,
    id: Id,
) -> Element<'a, M> {
    let fits = u16::try_from(slots.len())
        .is_ok_and(|count| f32::from(count) * TILE_WIDTH <= width);
    let tiles = row(slots.map(|tile| {
        let tile = tile
            .unwrap_or_else(|| Space::new().width(TILE_WIDTH).height(TILE_HEIGHT).into());
        container(tile)
            .center_x(if fits {
                Fill
            } else {
                iced::Length::Shrink
            })
            .into()
    }));
    let strip: Element<_> = if fits {
        tiles.width(Fill).into()
    } else {
        scrollable(tiles)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new(),
            ))
            .id(id)
            .width(Fill)
            .into()
    };
    container(strip)
        .padding([lotus_framework_core::theme::metrics::INSET, 0.0])
        .width(Fill)
        .into()
}

pub fn counted_row<'a, M: Clone + 'a>(
    title: impl Into<Element<'a, M>>,
    count: impl Into<String>,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    let count = count.into();
    let count = container(typography::tabular_number(&count))
        .width(64)
        .align_x(iced::Right)
        .padding(Padding::ZERO.bottom(2));
    ListRow::new(actions([text_stack(title, None), count.into()]), message)
        .selected(selected)
        .view()
}

#[derive(Clone, Copy, Debug)]
pub struct RowMetric<'a> {
    pub value: &'a str,
    pub color: ReadoutColor,
    pub hint: Option<&'a str>,
}

/// Label content for a list row with a compact metric and an optional accessory.
pub fn metric_label<'a, M: 'a>(
    title: impl Into<String>,
    selected: bool,
    accessory: Option<Element<'a, M>>,
    metric: RowMetric<'_>,
) -> Element<'a, M> {
    const METRIC_WIDTH: f32 = 48.0;

    let title = text_stack(typography::row_title(title, selected), None);
    let value = row_readout(metric.value, metric.color, METRIC_WIDTH);
    let value = match metric.hint {
        Some(hint) => surfaces::help(value, hint, tooltip::Position::Left),
        None => value,
    };
    actions([Some(title), accessory, Some(value)].into_iter().flatten())
}

pub(crate) fn row_readout<'a, M: 'a>(
    value: &str,
    color: impl Into<ReadoutColor>,
    width: f32,
) -> Element<'a, M> {
    container(typography::readout(value, ReadoutStyle::Row, color))
        .width(width)
        .align_x(iced::Right)
        // Centre the visible ink of the larger numerals.
        .padding(Padding::ZERO.bottom(2))
        .into()
}

pub fn nested_row<'a, M: Clone + 'a>(
    content: impl Into<Element<'a, M>>,
    selected: bool,
    message: Option<M>,
) -> Element<'a, M> {
    // Group labels sit one gap in from the list. Their children sit one gap farther in.
    ListRow::new(content, message).selected(selected).view()
}

/// One full-width selectable row with a passive value and completion feedback.
pub struct ActivityRow<'a, M> {
    pub artwork: Element<'a, M>,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub value: Element<'a, M>,
    pub completed: bool,
    pub selected: bool,
    pub message: M,
}

pub struct PreviewRow<'a, M> {
    pub ordinal: usize,
    pub title: &'a str,
    pub detail: Option<&'a str>,
    pub selected: bool,
    pub preview: M,
    pub confirm: Option<PreviewAction<'a, M>>,
}

pub struct PreviewAction<'a, M> {
    pub label: &'a str,
    pub message: Option<M>,
}

/// The preview and its selected row's confirmation have separate hit and focus targets.
pub fn preview_row<'a, M: Clone + 'a>(entry: PreviewRow<'_, M>) -> Element<'a, M> {
    let detail = entry
        .detail
        .map(|detail| typography::ellipsized(detail, TextRole::Caption));
    let title = typography::ellipsized(entry.title, TextRole::Body);
    let content = row![
        container(theme::caption(entry.ordinal.to_string())).center_x(24),
        text_stack(title, detail),
    ]
    .align_y(Center)
    .spacing(GAP);
    let confirm = entry.confirm.filter(|_| entry.selected).map(|action| {
        controls::IconButton::new(Icon::Return, action.message)
            .hint(action.label)
            .view()
    });
    // Reserve the same action slot on every row. Nested actions consume their
    // event before the surrounding preview target can activate.
    ListRow::new(
        row_frame(
            trailing_action(content.into(), confirm),
            GAP,
            PREVIEW_ROW_HEIGHT,
        ),
        Some(entry.preview),
    )
    .framed()
    .selected(entry.selected)
    .view()
}

pub(crate) fn trailing_action<'a, M: 'a>(
    content: Element<'a, M>,
    action: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let action = action.unwrap_or_else(|| Space::new().into());
    row![content, container(action).center(CONTROL),]
        .align_y(Center)
        .spacing(GAP)
        .width(Fill)
        .into()
}

pub fn event_row<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    has_previous: bool,
) -> Element<'a, M> {
    let row = container(content)
        .height(EVENT_ROW_HEIGHT)
        .width(Fill)
        .padding([UNIT, GAP])
        .align_y(Center);
    divided_row(row, RowDivider::Agenda, has_previous)
}

/// Align an inline event editor with the title after the artwork slot.
pub fn event_editor<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .padding(Padding::from(GAP).left(GAP * 2.0 + EVENT_ICON_SIZE))
        .into()
}

/// A menu command uses a highlight or a reserved check column, never both.
#[must_use]
pub struct MenuItem<M> {
    label: String,
    message: Option<M>,
    mark: MenuMark,
}

enum MenuMark {
    Highlight(bool),
    Check(bool),
}

impl<M: Clone> MenuItem<M> {
    pub fn new(label: impl Into<String>, message: impl Into<Option<M>>) -> Self {
        Self {
            label: label.into(),
            message: message.into(),
            mark: MenuMark::Highlight(false),
        }
    }
    pub fn selected(mut self, value: bool) -> Self {
        self.mark = MenuMark::Highlight(value);
        self
    }
    /// Reserve the marker even when the item is unchecked.
    pub fn checked(mut self, value: bool) -> Self {
        self.mark = MenuMark::Check(value);
        self
    }

    pub fn view<'a>(self) -> Element<'a, M>
    where
        M: 'a,
    {
        let (content, height, inset, selected, radius) = match self.mark {
            MenuMark::Highlight(selected) => {
                let label = typography::compact_label(
                    self.label,
                    TextRole::Body.metrics().0,
                    TextRole::Body.metrics().1,
                    iced::alignment::Horizontal::Left,
                );
                (label, CONTROL, 6.0, selected, surfaces::MENU_ITEM_RADIUS)
            }
            MenuMark::Check(checked) => {
                let marker = if checked {
                    Icon::Check.glyph_with(GlyphSize::Large, GlyphTone::Accent)
                } else {
                    Space::new()
                        .width(GlyphSize::Large.dips())
                        .height(GlyphSize::Large.dips())
                        .into()
                };
                (
                    actions([marker, typography::ellipsized(self.label, TextRole::Body)]),
                    COMPACT_CONTROL,
                    UNIT,
                    false,
                    CONTROL_RADIUS,
                )
            }
        };
        let target = button(container(content).center_y(height))
            .width(Fill)
            .height(height)
            .padding([0.0, inset]);
        controls::row_action(
            target,
            self.message,
            None,
            radius,
            ButtonStyle::Selection(selected),
        )
    }
}

impl<'a, M: Clone + 'a> From<MenuItem<M>> for Element<'a, M> {
    fn from(value: MenuItem<M>) -> Self {
        value.view()
    }
}

pub fn menu_heading<'a, M: 'a>(label: impl Into<String>) -> Element<'a, M> {
    container(theme::body(label)).padding([UNIT, GAP]).into()
}

pub fn menu_caption<'a, M: 'a>(label: impl Into<String>) -> Element<'a, M> {
    container(theme::caption(label)).padding([UNIT, GAP]).into()
}

/// A contiguous set of selectable rows in a menu.
pub fn menu_rows<'a, M: 'a>(
    rows: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column(rows).width(Fill).into()
}

/// Separate related groups of menu rows, labels and actions.
pub fn menu_groups<'a, M: 'a>(
    groups: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column(groups).spacing(GAP).width(Fill).into()
}

/// Separate a whole-list choice from the individual rows it controls.
pub fn menu_filters<'a, M: 'a>(
    all: Element<'a, M>,
    filters: impl IntoIterator<Item = Element<'a, M>>,
) -> Element<'a, M> {
    column![all, menu_rows(filters)]
        .spacing(UNIT)
        .width(Fill)
        .into()
}

/// Label a compact set of segmented choices inside a menu.
pub fn menu_segments<'a, M: 'a>(
    label: impl Into<String>,
    segments: Element<'a, M>,
) -> Element<'a, M> {
    row![menu_caption(label), Space::new().width(Fill), segments]
        .align_y(Center)
        .into()
}

/// Keep related utility toggles together above a separate action.
pub fn utility_group<'a, M: 'a>(
    choices: impl IntoIterator<Item = Element<'a, M>>,
    action: Element<'a, M>,
) -> Element<'a, M> {
    column![
        column(choices).spacing(UNIT),
        container(separator()).padding([0.0, GAP]),
        action
    ]
    .spacing(UNIT)
    .width(Fill)
    .into()
}

pub fn section_heading<'a, M: 'a>(label: impl Into<String>) -> Element<'a, M> {
    theme::body(label)
        .font(iced::Font {
            weight: iced::font::Weight::Semibold,
            ..theme::BODY_FONT
        })
        .into()
}

/// Secondary labels on the same baseline as a section heading.
pub fn column_heading<'a, M: 'a>(label: impl Into<String>) -> Element<'a, M> {
    theme::body(label).color(theme::MUTED_TEXT).into()
}

/// Keep the count on the heading baseline, using tint for secondary emphasis.
pub fn counted_heading<'a, M: 'a>(
    icon: Icon,
    label: impl Into<String>,
    count: usize,
) -> Element<'a, M> {
    let digits = typography::grouped_digits(&count.to_string());
    actions([
        icon_label(icon, section_heading(label)),
        theme::quantity(digits).color(theme::MUTED_TEXT).into(),
    ])
}

pub fn empty_state<'a, M: 'a>(
    label: impl Into<String>,
    action: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let content = column![theme::caption(label)].spacing(GAP);
    let content = match action {
        Some(action) => content.push(action),
        None => content,
    };
    container(content).padding(GAP).width(Fill).into()
}

pub fn separator<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new().height(1).width(Fill))
        .style(|_| container::Style::default().background(Color::WHITE.scale_alpha(0.05)))
        .into()
}

/// The same title baseline and trailing action slot for all grouped lists.
pub fn group_bar<'a, M: 'a>(
    label: impl Into<String>,
    detail: Option<Element<'a, M>>,
    action: Option<Element<'a, M>>,
) -> Element<'a, M> {
    control_row(section_line(label, detail, action))
}

/// Group already framed rows under a heading, without adding another outer inset.
pub fn detail_section<'a, M: 'a>(
    title: impl Into<String>,
    rows: Element<'a, M>,
) -> Element<'a, M> {
    column![control_row(section_heading(title)), rows].into()
}

/// An unframed pair for use inside a row. Reserve the value first, then
/// ellipsize the label and expose its full text using the standard tooltip.
pub fn value_line<'a, M: 'a>(
    name: impl Into<String>,
    value: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    trailing_value(typography::ellipsized(name, TextRole::Body), value.into())
}

/// A standalone name and value with the same inset as a detail heading.
pub fn value_row<'a, M: 'a>(
    name: impl Into<String>,
    value: impl Into<Element<'a, M>>,
) -> Element<'a, M> {
    control_row(value_line(name, value))
}

fn trailing_value<'a, M: 'a>(
    label: Element<'a, M>,
    value: Element<'a, M>,
) -> Element<'a, M> {
    actions([container(label).width(Fill).into(), value])
}

/// A comparison with room for a two-line label. The passive highlight
/// identifies related entries without introducing a second input target.
pub fn comparison_entry<'a, M: 'a>(
    label: impl Into<Element<'a, M>>,
    value: impl Into<Element<'a, M>>,
    highlighted: bool,
) -> Element<'a, M> {
    container(trailing_value(label.into(), value.into()))
        .width(Fill)
        .center_y(CONTROL + 2.0 * GAP)
        .padding([UNIT, GAP])
        .style(move |theme: &Theme| {
            let fill = theme.palette().primary.scale_alpha(if highlighted {
                0.065
            } else {
                0.0
            });
            container::Style::default()
                .background(fill)
                .border(Border::default().rounded(PANEL_RADIUS))
        })
        .into()
}

/// A section within an already inset form or detail column.
pub fn section_line<'a, M: 'a>(
    label: impl Into<String>,
    detail: Option<Element<'a, M>>,
    action: Option<Element<'a, M>>,
) -> Element<'a, M> {
    actions(
        std::iter::once(section_heading(label))
            .chain(detail)
            .chain([separator()])
            .chain(action),
    )
}

/// Align separators with the text of the matching shared row composition.
#[derive(Clone, Copy)]
pub enum RowDivider {
    Text,
    Artwork,
    Agenda,
}

/// Add a leading divider only when another row precedes this one.
pub fn divided_row<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    divider: RowDivider,
    has_previous: bool,
) -> Element<'a, M> {
    if !has_previous {
        return content.into();
    }
    let inset = match divider {
        RowDivider::Text => SELECTION_INSET,
        RowDivider::Artwork => GAP * 2.0 + CONTROL,
        RowDivider::Agenda => GAP * 2.0 + EVENT_ICON_SIZE,
    };
    let line = container(separator())
        .padding(Padding::ZERO.left(inset).right(GAP))
        .width(Fill);
    column![line, content.into()].width(Fill).into()
}

/// Separate adjacent rows without adding a trailing rule after the final entry.
pub fn divided_rows<'a, M: 'a>(
    rows: impl IntoIterator<Item = Element<'a, M>>,
    divider: RowDivider,
) -> Element<'a, M> {
    column(
        rows.into_iter()
            .enumerate()
            .map(|(index, content)| divided_row(content, divider, index > 0)),
    )
    .width(Fill)
    .into()
}

pub fn scroll<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    id: Option<Id>,
) -> Element<'a, M> {
    let scrollable = scrollable_area(content).height(Fill);
    match id {
        Some(id) => scrollable.id(id).into(),
        None => scrollable.into(),
    }
}

pub(crate) fn scrollable_area<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
) -> scroll_hint::Area<'a, M> {
    scroll_hint::Area::new(content, SCROLLBAR_WIDTH).spacing(SCROLLBAR_GAP)
}

/// Keep the content aligned with fixed controls whether or not it overflows.
pub(crate) fn preference_scroll<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    let body = container(content)
        .width(Fill)
        .padding(Padding::ZERO.right(SCROLLBAR_GUTTER));
    scroll_hint::Area::new(body, SCROLLBAR_WIDTH)
        .height(Fill)
        .into()
}

pub(crate) fn edge_scrollable_area<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
) -> scroll_hint::Area<'a, M> {
    scroll_hint::Area::new(content, SCROLLBAR_GAP)
}
