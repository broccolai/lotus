//! Layout for searchable lists and split workspaces.

mod search_line;

use iced::widget::{Id, Space, button, column, container, row, scrollable, stack, tooltip};
use iced::{Border, Center, Color, Element, Fill, Length, Padding, Size};
use lotus_framework_core::theme::metrics::{
    CONTROL, GAP, INSET, RAIL_WIDTH, SECTION_GAP, UNIT, WORKSPACE_FRAME_INSET,
    WORKSPACE_SIDEBAR_WIDTH,
};

use crate::desktop::grain;
use crate::icons::Icon;
use crate::{
    controls, fields, focus, layout, live_list, settings, status, surfaces, theme,
};

pub(crate) const PAGE_INSET: f32 = INSET;
// Reading pages have their own inner margin, independent of the window drag edge.
const READING_INSET: f32 = INSET + GAP;
const SPLIT_CONTENT_INSET: f32 = INSET;
// The desktop workspace starts below the drag strip. Match that visible top
// gap at the rail and pane boundaries while keeping the controls level.
const SIDEBAR_SIDE_INSET: f32 = WORKSPACE_FRAME_INSET + SPLIT_CONTENT_INSET;
const COMPACT_SIDEBAR_WIDTH: f32 = 156.0;
const NAVIGATION_SIDEBAR_WIDTH: f32 = 128.0;

#[derive(Clone, Copy)]
pub(crate) enum SidebarSize {
    Standard,
    Compact,
}

/// Keep optional window-wide feedback below the active page.
pub fn with_notice<'a, M: 'a>(
    content: Element<'a, M>,
    notice: Option<(status::Kind, &str)>,
) -> Element<'a, M> {
    let mut page = column![content].width(Fill).height(Fill);
    if let Some((kind, label)) = notice {
        page = page
            .push(container(status::Notice::new(kind, label).view()).padding([GAP, INSET]));
    }
    page.into()
}

/// Apply the reading-page inset to content that does not own its own frame.
pub fn page_content<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content).padding(READING_INSET).into()
}

/// A section heading and a stable tab stop shared by all pages in the group.
pub fn section_navigation<'a, M: Clone + 'a>(
    title: &'a str,
    tabs: impl ExactSizeIterator<Item = controls::Segment<M>>,
    page: Element<'a, M>,
) -> Element<'a, M> {
    let width = match tabs.len() {
        0..=2 => 224.0,
        3 => 300.0,
        _ => 464.0,
    };
    let heading = layout::section_heading(title.to_owned());
    let tabs = container(controls::page_tabs(tabs)).width(width);
    let line = row![
        container(heading).width(Fill),
        tabs,
        Space::new().width(Fill)
    ]
    .align_y(Center)
    .spacing(INSET);
    column![
        container(line).padding([READING_INSET / 2.0, READING_INSET]),
        layout::separator(),
        page,
    ]
    .width(Fill)
    .height(Fill)
    .into()
}

/// Center the selected item's artwork in a quiet pool of the active theme color.
pub fn featured_artwork<'a, M: 'a>(
    art: Option<iced::widget::image::Handle>,
) -> Element<'a, M> {
    use iced::widget::svg;

    // A shadow excludes its caster on WGPU, leaving a hole behind transparent art.
    const LIGHT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 160">
        <defs><radialGradient id="light">
            <stop offset="0" stop-opacity=".12"/>
            <stop offset=".5" stop-opacity=".06"/>
            <stop offset=".8" stop-opacity=".012"/>
            <stop offset="1" stop-opacity="0"/>
        </radialGradient></defs>
        <rect width="160" height="160" fill="url(#light)"/>
    </svg>"#;
    let light = svg(svg::Handle::from_memory(LIGHT))
        .width(160)
        .height(160)
        .style(|theme: &iced::Theme, _| svg::Style {
            color: Some(theme.palette().primary),
        });
    container(stack![
        light,
        container(layout::changing_artwork(art, 112.0)).center(Fill),
    ])
    .center_x(Fill)
    .into()
}

/// Align a scrolling summary and an inset detail pane below a shared header.
pub(crate) fn briefing_panes<'a, M: 'a>(
    summary: Element<'a, M>,
    footer: Option<Element<'a, M>>,
    detail: Element<'a, M>,
) -> Element<'a, M> {
    // Keep the footer clear of the last progress track at compact heights.
    let bottom = if footer.is_some() {
        READING_INSET - UNIT
    } else {
        READING_INSET
    };
    let summary = column![scrolling(summary)]
        .extend(footer)
        .spacing(SECTION_GAP);
    Split::Trailing.panes(
        alongside_inset(summary.into(), bottom),
        Some(inset_detail(detail)),
        Boundary::Inset,
    )
}

/// One owner for heading height, divider spacing and the scrolling body.
fn headed_rows<'a, M: 'a>(
    heading: Element<'a, M>,
    body: Element<'a, M>,
) -> iced::widget::Column<'a, M> {
    column![layout::control_row(heading), layout::separator(), body].spacing(GAP)
}

/// Only panes on the same material need a hairline between them.
#[derive(Clone, Copy)]
enum Boundary {
    Divider,
    Inset,
}

enum Split {
    Fixed(f32),
    Leading,
    Trailing,
}

impl Split {
    fn widths(&self) -> (Length, Length) {
        let wide = Length::FillPortion(3);
        let narrow = Length::FillPortion(2);
        match self {
            Self::Fixed(width) => (Length::Fixed(*width), Fill),
            Self::Leading => (wide, narrow),
            Self::Trailing => (narrow, wide),
        }
    }

    fn panes<'a, M: 'a>(
        self,
        left: Element<'a, M>,
        right: Option<Element<'a, M>>,
        boundary: Boundary,
    ) -> Element<'a, M> {
        let (leading, trailing) = self.widths();
        let mut panes = row![container(left).width(leading).height(Fill)]
            .width(Fill)
            .height(Fill);
        if let Some(right) = right {
            if let Boundary::Divider = boundary {
                panes = panes.push(pane_divider());
            }
            panes = panes.push(container(right).width(trailing).height(Fill));
        }
        panes.into()
    }
}

fn reading<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    container(content)
        .padding(READING_INSET)
        .width(Fill)
        .height(Fill)
        .into()
}

fn scrolling<'a, M: 'a>(content: Element<'a, M>) -> Element<'a, M> {
    layout::edge_scrollable_area(content).height(Fill).into()
}

fn alongside_inset<'a, M: 'a>(content: Element<'a, M>, bottom: f32) -> Element<'a, M> {
    container(content)
        .padding(Padding::from([READING_INSET, INSET]).bottom(bottom))
        .width(Fill)
        .height(Fill)
        .into()
}

/// The summary stays on the canvas or shares a continuous comparison surface.
#[derive(Clone, Copy, Debug)]
pub enum Summary {
    Canvas,
    Shared,
}

/// Shared inspectors retain an independent scroll position across live list updates.
pub enum Inspector {
    Inset,
    Shared(Id),
}

/// A fixed heading above exactly one scroll owner. Supply ordinary rows to
/// `new`, or an already scrolling live list to `from_scroll`.
#[must_use]
pub struct Table<'a, M> {
    heading: Element<'a, M>,
    scroll: Element<'a, M>,
}

impl<'a, M: 'a> Table<'a, M> {
    pub fn new(
        heading: impl Into<Element<'a, M>>,
        rows: impl Into<Element<'a, M>>,
        id: Id,
    ) -> Self {
        Self::from_scroll(
            heading,
            layout::edge_scrollable_area(rows)
                .id(id)
                .height(Fill)
                .into(),
        )
    }

    pub fn from_scroll(heading: impl Into<Element<'a, M>>, scroll: Element<'a, M>) -> Self {
        Self {
            heading: heading.into(),
            scroll,
        }
    }

    fn body(self) -> Element<'a, M> {
        headed_rows(self.heading, self.scroll).into()
    }

    fn working(self, toolbar: Option<Element<'a, M>>) -> Element<'a, M> {
        let list = self.body();
        let body: Element<_> = match toolbar {
            Some(control) => column![container(control).padding([0.0, GAP]), list]
                .spacing(GAP)
                .into(),
            None => list,
        };
        work_surface(
            container(body)
                .padding(Padding::from(GAP).top(INSET))
                .width(Fill)
                .height(Fill),
        )
    }

    pub fn with_summary(
        self,
        summary: impl Into<Element<'a, M>>,
        placement: Summary,
    ) -> Element<'a, M> {
        let summary = summary.into();
        match placement {
            Summary::Canvas => Split::Fixed(280.0).panes(
                reading(scrolling(summary)),
                Some(inset_backed_pane(self.working(None))),
                Boundary::Inset,
            ),
            Summary::Shared => {
                let content = container(summary).width(Fill).padding([0.0, INSET]);
                let summary = container(scrolling(content.into()))
                    .padding([INSET, 0.0])
                    .height(Fill)
                    .width(Fill);
                let table = headed_list(self.heading, self.scroll, Fill);
                work_surface(Split::Fixed(264.0).panes(
                    summary.into(),
                    Some(table),
                    Boundary::Divider,
                ))
            }
        }
    }

    pub fn with_detail(
        self,
        detail: Option<Element<'a, M>>,
        placement: Inspector,
    ) -> Element<'a, M> {
        match placement {
            Inspector::Inset => {
                let detail = detail.map(|content| inset_detail(scrolling(content)));
                Split::Leading.panes(
                    alongside_inset(self.body(), READING_INSET),
                    detail,
                    Boundary::Inset,
                )
            }
            Inspector::Shared(id) => {
                let detail = detail.map(|content| {
                    let reading = container(content).padding(READING_INSET).width(Fill);
                    layout::edge_scrollable_area(reading)
                        .id(id)
                        .height(Fill)
                        .into()
                });
                work_surface(Split::Leading.panes(
                    headed_list(self.heading, self.scroll, Fill),
                    detail,
                    Boundary::Divider,
                ))
            }
        }
    }

    /// A fixed toolbar above the table. The inspector owns its own scrolling.
    pub fn with_tools(
        self,
        toolbar: Element<'a, M>,
        detail: Element<'a, M>,
    ) -> Element<'a, M> {
        let table = container(self.working(Some(toolbar)))
            .padding(Padding::from(WORKSPACE_FRAME_INSET).right(0.0))
            .width(Fill)
            .height(Fill);
        Split::Leading.panes(table.into(), Some(reading(detail)), Boundary::Inset)
    }
}

fn inset_detail<'a, M: 'a>(detail: Element<'a, M>) -> Element<'a, M> {
    inset_backed_pane(work_surface(
        container(detail).padding(INSET).width(Fill).height(Fill),
    ))
}

/// Keep a horizontal selector above its work area. The work area owns its surface.
pub fn selection_page<'a, M: 'a>(
    selector: impl Into<Element<'a, M>>,
    body: Element<'a, M>,
) -> Element<'a, M> {
    column![
        container(selector).padding([INSET, INSET]),
        container(body)
            .padding(Padding::from(WORKSPACE_FRAME_INSET).top(0))
            .width(Fill)
            .height(Fill)
    ]
    .height(Fill)
    .width(Fill)
    .into()
}

fn headed_list<'a, M: 'a>(
    heading: Element<'a, M>,
    list: Element<'a, M>,
    width: Length,
) -> Element<'a, M> {
    let body = headed_rows(heading, list);
    container(body)
        .padding(GAP)
        .width(width)
        .height(Fill)
        .into()
}

/// Related collections share one surface. Each keeps its heading and scroll
/// position when the other collection has more entries than fit on screen.
pub fn list_columns<'a, M: 'a>(
    lists: impl IntoIterator<Item = List<'a, M>>,
) -> Element<'a, M> {
    let mut panes = row![].width(Fill).height(Fill);
    for (index, list) in lists.into_iter().enumerate() {
        if index > 0 {
            panes = panes.push(pane_divider());
        }
        let pane = match list.header {
            Some(header) => headed_list(header, list.scroll, Fill),
            None => container(list.scroll)
                .padding(GAP)
                .width(Fill)
                .height(Fill)
                .into(),
        };
        panes = panes.push(pane);
    }
    work_surface(panes)
}

/// Center a catalogue's empty result and optional recovery action in its usual pane.
pub fn empty_catalogue<'a, M: Clone + 'a>(
    id: Id,
    icon: Icon,
    label: impl Into<String>,
    action: Option<(&str, M)>,
) -> Element<'a, M> {
    let line = layout::icon_label(icon, theme::body(label).color(theme::MUTED_TEXT));
    let recovery =
        action.map(|(label, message)| controls::link_button(label, Some(message)));
    let content = column![line].extend(recovery).spacing(GAP).align_x(Center);
    comparison_surface(container(content).center_x(Fill), id)
}

/// Center short comparisons between fixed controls. Long comparisons scroll
/// within the same recessed surface without moving the surrounding controls.
pub fn comparison_surface<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    id: Id,
) -> Element<'a, M> {
    let content = container(content)
        .padding([GAP, INSET])
        .width(Fill)
        .max_width(944);
    let scroll = layout::edge_scrollable_area(container(content).center_x(Fill))
        .id(id)
        .height(Length::Shrink);
    work_surface(container(scroll).center(Fill))
}

fn work_surface<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .width(Fill)
        .height(Fill)
        .style(theme::inset_surface)
        .into()
}

/// A list and its detail view share one material and a hairline divider.
pub fn inspector<'a, M: 'a>(
    list: impl Into<Element<'a, M>>,
    detail: impl Into<Element<'a, M>>,
    width: f32,
) -> Element<'a, M> {
    Split::Fixed(width).panes(
        reading(list.into()),
        Some(reading(detail.into())),
        Boundary::Divider,
    )
}

fn pane_divider<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new().height(Fill).width(1))
        .style(|theme: &iced::Theme| {
            container::Style::default().background(theme.palette().text.scale_alpha(0.09))
        })
        .into()
}

/// A fixed header and one scrolling body, with frame and insets chosen by placement.
#[must_use]
pub struct List<'a, M> {
    header: Option<Element<'a, M>>,
    scroll: Element<'a, M>,
}

impl<'a, M: 'a> List<'a, M> {
    pub fn new(rows: impl Into<Element<'a, M>>, id: Id) -> Self {
        Self::from_scroll(layout::scroll(rows, Some(id)))
    }

    /// Mount the same list geometry with live-order observation and scroll anchoring.
    pub fn live<K>(
        rows: impl Into<Element<'a, M>>,
        id: Id,
        presentation: &live_list::State<K>,
        on_input: fn(live_list::Input) -> M,
    ) -> Self {
        Self::from_scroll(live_list::scroll(rows, id, presentation, on_input))
    }

    fn from_scroll(scroll: impl Into<Element<'a, M>>) -> Self {
        Self {
            header: None,
            scroll: scroll.into(),
        }
    }

    pub fn header(mut self, header: impl Into<Element<'a, M>>) -> Self {
        self.header = Some(header.into());
        self
    }

    pub fn in_pane(self) -> Pane<'a, M> {
        Pane::split_page(self.content(layout::ScrollSurface::Pane))
    }

    /// Embed a live list in a pane that already owns the outer insets.
    pub fn embedded(self) -> Element<'a, M> {
        self.content(layout::ScrollSurface::Pane)
    }

    pub fn on_canvas(self) -> Element<'a, M> {
        page_content(self.content(layout::ScrollSurface::Canvas))
    }

    fn content(self, surface: layout::ScrollSurface) -> Element<'a, M> {
        let scroll = layout::with_scroll_hint(self.scroll, surface);
        match self.header {
            Some(header) => list_content(header, scroll).into(),
            None => scroll,
        }
    }
}

/// Content for the sidebar slot. The split supplies its width and outer padding.
pub struct Sidebar<'a, M>(Element<'a, M>);

impl<'a, M: 'a> Sidebar<'a, M> {
    pub(crate) fn navigation(content: impl Into<Element<'a, M>>) -> Self {
        Self(content.into())
    }

    /// Route sidebar messages to the enclosing feature.
    pub fn map<N: 'a>(self, message: impl Fn(M) -> N + 'a) -> Sidebar<'a, N> {
        Sidebar(self.0.map(message))
    }
}

/// A labeled workspace destination with an optional stable focus target.
pub struct Destination<'a, M> {
    pub id: Option<&'static str>,
    pub label: &'a str,
    pub selected: bool,
    pub on_select: Option<M>,
}

#[derive(Clone, Copy)]
enum DestinationSurface {
    Pane,
    Canvas(Option<Color>),
    Rail,
}

impl<'a, M: Clone + 'a> Destination<'a, M> {
    pub(crate) fn control(self, height: f32) -> Element<'a, M> {
        self.button(height, DestinationSurface::Pane, None)
    }

    pub(crate) fn canvas_control(self) -> Element<'a, M> {
        self.button(CONTROL, DestinationSurface::Canvas(None), None)
    }

    pub(crate) fn canvas_control_with_ink(self, ink: Color) -> Element<'a, M> {
        self.button(CONTROL, DestinationSurface::Canvas(Some(ink)), None)
    }

    pub(crate) fn icon_control(self, icon: Icon) -> Element<'a, M> {
        self.button(CONTROL, DestinationSurface::Canvas(None), Some(icon))
    }

    /// A labelled destination on the tinted frame of a standalone sidebar.
    pub fn rail_control(self, icon: Icon) -> Element<'a, M> {
        self.button(CONTROL, DestinationSurface::Rail, Some(icon))
    }

    fn button(
        self,
        height: f32,
        surface: DestinationSurface,
        icon: Option<Icon>,
    ) -> Element<'a, M> {
        let text = theme::body(self.label).width(Fill);
        let content = match icon {
            Some(icon) => layout::icon_label(icon, text),
            None => text.into(),
        };
        let label = container(content).center_y(Fill);
        let button = button(label)
            .width(Fill)
            .height(height)
            .padding([0.0, layout::SELECTION_INSET])
            .style(move |theme, status| match surface {
                DestinationSurface::Pane => {
                    controls::selection_style(self.selected, theme, status)
                }
                DestinationSurface::Rail => {
                    crate::desktop::rail_destination(self.selected, theme, status)
                }
                DestinationSurface::Canvas(canvas_ink) => {
                    let mut style = controls::button_style(
                        controls::ButtonStyle::AccentSelection(self.selected),
                        theme,
                        status,
                    );
                    if let Some(ink) = canvas_ink {
                        if self.selected {
                            style.background = Some(theme::chrome(theme).into());
                            style.text_color = theme.palette().primary;
                        } else {
                            style.text_color = if status == button::Status::Disabled {
                                ink.scale_alpha(0.4)
                            } else {
                                ink
                            };
                        }
                    }
                    style
                }
            });
        match (self.id, self.on_select) {
            (Some(id), Some(message)) => {
                let outline = match surface {
                    DestinationSurface::Canvas(ink) if !self.selected => ink,
                    _ => None,
                };
                focus::popup_trigger(
                    button.on_press(message.clone()).into(),
                    message,
                    Id::new(id),
                    outline,
                )
            }
            (_, message) => controls::action_button(button, message),
        }
    }
}

pub(crate) fn navigation_sidebar<'a, M: 'a>(
    links: impl IntoIterator<Item = Element<'a, M>>,
) -> Sidebar<'a, M> {
    let links = scrollable(column(links).spacing(GAP)).direction(
        scrollable::Direction::Vertical(scrollable::Scrollbar::hidden()),
    );
    Sidebar::navigation(links)
}

pub(crate) fn reading_navigation<'a, M: 'a>(
    navigation: impl IntoIterator<Item = Element<'a, M>>,
    pane: Pane<'a, M>,
) -> Element<'a, M> {
    let sidebar = reading_sidebar(navigation_sidebar(navigation).0, 0.0);
    compose_reading_pane(Some(sidebar), pane)
}

pub(crate) fn backed_reading_navigation<'a, M: 'a>(
    heading: &str,
    navigation: impl IntoIterator<Item = Element<'a, M>>,
    pane: Pane<'a, M>,
    tint: Color,
    ink: Option<Color>,
) -> Element<'a, M> {
    let navigation = column![
        container(layout::section_heading(heading))
            .padding([0.0, INSET])
            .style(move |_| container::Style {
                text_color: ink,
                ..container::Style::default()
            }),
        navigation_sidebar(navigation).0,
    ]
    .spacing(GAP);
    let sidebar = reading_sidebar(navigation, WORKSPACE_FRAME_INSET);

    let body = container(pane.0).width(Fill).height(Fill).clip(true);
    let content = row![sidebar, inset_backed_pane(body)].height(Fill);

    // Both colors sit below one stationary texture, with all content above it.
    let layers = stack![grain::rounded(theme::WORKSPACE_RADIUS), content];
    inset_from_edge(container(layers).width(Fill).height(Fill).style(move |_| {
        container::Style::default()
            .background(tint)
            .border(Border::default().rounded(theme::WORKSPACE_RADIUS))
    }))
}

fn reading_sidebar<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    top_inset: f32,
) -> Element<'a, M> {
    container(content)
        .padding(Padding::from(INSET).left(GAP).top(INSET + top_inset))
        .width(NAVIGATION_SIDEBAR_WIDTH)
        .height(Fill)
        .into()
}

fn inset_backed_pane<'a, M: 'a>(pane: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(pane)
        .padding(Padding::from(WORKSPACE_FRAME_INSET).left(0.0))
        .width(Fill)
        .height(Fill)
        .into()
}

/// Present a single reading pane directly beside the window's primary navigation.
pub fn reading_pane<'a, M: 'a>(page: Element<'a, M>) -> Element<'a, M> {
    compose_reading_pane(None, page.into())
}

/// A docked finder keeps its header fixed while the results scroll.
pub fn field_finder<'a, K, M: 'a>(
    header: impl Into<Element<'a, M>>,
    rows: impl Into<Element<'a, M>>,
    id: Id,
    presentation: &live_list::State<K>,
    on_input: fn(live_list::Input) -> M,
) -> Sidebar<'a, M> {
    let scroll = live_list::scroll_with_height(rows, id, presentation, on_input, Fill);
    let scroll = layout::with_scroll_hint(scroll, layout::ScrollSurface::Canvas);
    Sidebar(list_content(header, scroll).into())
}

fn list_content<'a, M: 'a>(
    header: impl Into<Element<'a, M>>,
    scrolling_list: impl Into<Element<'a, M>>,
) -> iced::widget::Container<'a, M> {
    container(column![header.into(), scrolling_list.into()].spacing(GAP))
        .width(Fill)
        .height(Fill)
}

/// The content of the rounded pane beside the workspace sidebar.
pub struct Pane<'a, M>(Element<'a, M>);

impl<'a, M: 'a> Pane<'a, M> {
    /// Inset a prepared page whose component already controls scrolling.
    pub fn page(content: impl Into<Element<'a, M>>) -> Self {
        Self(container(content).padding(PAGE_INSET).into())
    }

    /// Align the page's first heading with the top of the split sidebar.
    pub(crate) fn split_page(content: impl Into<Element<'a, M>>) -> Self {
        Self(inset_desktop_page(content))
    }
}

impl<'a, M> From<Element<'a, M>> for Pane<'a, M> {
    fn from(content: Element<'a, M>) -> Self {
        Self(content)
    }
}

fn inset_desktop_page<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .padding(Padding::from(PAGE_INSET).top(SPLIT_CONTENT_INSET))
        .into()
}

/// Show a screen in the rounded main pane without reserving a sidebar.
pub fn full_width<'a, M: 'a>(pane: Pane<'a, M>) -> Element<'a, M> {
    columns(None, pane)
}

pub(crate) fn split_with_sidebar<'a, M: 'a>(
    sidebar: Sidebar<'a, M>,
    pane: Pane<'a, M>,
    size: SidebarSize,
) -> Element<'a, M> {
    columns(Some(sidebar_frame(sidebar, size).into()), pane)
}

fn sidebar_frame<'a, M: 'a>(
    sidebar: Sidebar<'a, M>,
    size: SidebarSize,
) -> iced::widget::Container<'a, M> {
    let (width, padding) = match size {
        SidebarSize::Standard => (
            WORKSPACE_SIDEBAR_WIDTH,
            Padding::from(SPLIT_CONTENT_INSET)
                .left(SIDEBAR_SIDE_INSET)
                .right(SIDEBAR_SIDE_INSET),
        ),
        SidebarSize::Compact => (COMPACT_SIDEBAR_WIDTH, Padding::from(INSET)),
    };
    container(sidebar.0)
        .width(width)
        .height(Fill)
        .padding(padding)
}

fn columns<'a, M: 'a>(
    sidebar: Option<Element<'a, M>>,
    pane: Pane<'a, M>,
) -> Element<'a, M> {
    compose_pane(sidebar, pane, |_| theme::workspace_surface())
}

fn compose_reading_pane<'a, M: 'a>(
    sidebar: Option<Element<'a, M>>,
    pane: Pane<'a, M>,
) -> Element<'a, M> {
    let layers = stack![grain::rounded(theme::WORKSPACE_RADIUS), pane.0]
        .width(Fill)
        .height(Fill);
    compose_pane(sidebar, Pane(layers.into()), |_| {
        container::Style::default()
    })
}

fn compose_pane<'a, M: 'a>(
    sidebar: Option<Element<'a, M>>,
    pane: Pane<'a, M>,
    surface: fn(&iced::Theme) -> iced::widget::container::Style,
) -> Element<'a, M> {
    let main = container(pane.0)
        .width(Fill)
        .height(Fill)
        .clip(true)
        .style(surface);
    inset_from_edge(row(sidebar.into_iter().chain([main.into()])).height(Fill))
}

/// A title and optional utilities for a workspace header.
pub fn heading<'a, M: 'a>(
    title: impl Into<String>,
    detail: Option<Element<'a, M>>,
    utilities: Option<Element<'a, M>>,
) -> Element<'a, M> {
    let title = container(layout::section_heading(title))
        .width(Fill)
        .clip(true);
    let content = row([title.into()].into_iter().chain(detail).chain(utilities))
        .spacing(GAP)
        .align_y(Center);
    container(content).height(CONTROL).align_y(Center).into()
}

/// A search field with optional switcher, utilities, and filters.
#[must_use]
pub struct SearchToolbar<'a, M> {
    search: Element<'a, M>,
    switcher: Option<Element<'a, M>>,
    utilities: Vec<Element<'a, M>>,
    filters: Option<Element<'a, M>>,
}

impl<'a, M: 'a> SearchToolbar<'a, M> {
    pub fn view(self) -> Element<'a, M> {
        let search = search_line::compose(self.search, self.utilities);
        column(
            self.switcher
                .into_iter()
                .chain([search])
                .chain(self.filters),
        )
        .spacing(GAP)
        .into()
    }

    pub(crate) fn new(
        placeholder: &str,
        value: &str,
        id: Id,
        on_edit: impl Fn(String) -> M + 'a,
    ) -> Self
    where
        M: Clone,
    {
        Self {
            search: fields::search(placeholder, value, id, on_edit),
            switcher: None,
            utilities: Vec::new(),
            filters: None,
        }
    }

    pub fn utilities(mut self, utilities: impl Into<Element<'a, M>>) -> Self {
        self.utilities.push(utilities.into());
        self
    }

    pub fn filters(mut self, filters: impl Into<Element<'a, M>>) -> Self {
        self.filters = Some(filters.into());
        self
    }
}

impl<'a, M: Clone + 'a> SearchToolbar<'a, M> {
    /// Append regular-height choices beside the field. Start with `ui::search`
    /// to keep the choices aligned with adjacent fields.
    pub fn choices<T: Copy + Eq, L: Into<String>, const N: usize>(
        mut self,
        options: [(T, L); N],
        selected: T,
        select: impl Fn(T) -> M,
    ) -> Self {
        self.utilities
            .push(crate::ui::choice_strip(options, selected, select));
        self
    }

    pub fn toggle(
        mut self,
        label: impl Into<String>,
        value: bool,
        message: Option<M>,
    ) -> Self {
        let label = label.into();
        let width =
            crate::ui::label_width(&label) + settings::INLINE_SWITCH_WIDTH + 3.0 * GAP;
        self.utilities.push(
            container(crate::ui::switch(label, value, message).view())
                .width(width)
                .into(),
        );
        self
    }

    pub fn picker(
        mut self,
        anchor: impl Into<crate::popup::Anchor>,
        label: impl Into<String>,
        open: bool,
        toggle: M,
    ) -> Self {
        self.utilities.push(crate::popup::picker_trigger(
            anchor,
            label,
            open,
            controls::PickerWidth::Fit,
            toggle,
        ));
        self
    }

    pub fn menu(
        mut self,
        anchor: impl Into<crate::popup::Anchor>,
        icon: Icon,
        hint: impl Into<String>,
        open: bool,
        toggle: M,
    ) -> Self {
        self.utilities
            .push(crate::popup::icon_trigger(anchor, icon, hint, open, toggle));
        self
    }

    pub fn action(
        mut self,
        icon: Icon,
        hint: impl Into<String>,
        action: Option<M>,
    ) -> Self {
        self.utilities
            .push(controls::IconButton::new(icon, action).hint(hint).view());
        self
    }
}

impl<'a, M: 'a> From<SearchToolbar<'a, M>> for Element<'a, M> {
    fn from(toolbar: SearchToolbar<'a, M>) -> Self {
        toolbar.view()
    }
}

pub fn group_heading<'a, M: 'a>(label: impl Into<String>, first: bool) -> Element<'a, M> {
    let heading = layout::group_bar(label, None, None);
    if first {
        heading
    } else {
        container(heading).padding(Padding::ZERO.top(GAP)).into()
    }
}

fn inset_from_edge<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .padding(
            Padding::ZERO
                .right(WORKSPACE_FRAME_INSET)
                .bottom(WORKSPACE_FRAME_INSET),
        )
        .width(Fill)
        .height(Fill)
        .into()
}

const FIELD_HEADER: f32 = CONTROL + INSET + GAP;
const FIELD_LIST: f32 = WORKSPACE_SIDEBAR_WIDTH - INSET;

/// The camera uses the same bounds as the map before the first pointer event.
pub fn field_viewport(window: Size, finder_open: bool) -> Size {
    let left = if finder_open {
        FIELD_LIST
    } else {
        GAP
    };
    Size::new(
        (window.width - RAIL_WIDTH - WORKSPACE_FRAME_INSET - left - GAP).max(1.0),
        (window.height - 2.0 * WORKSPACE_FRAME_INSET - FIELD_HEADER - GAP).max(1.0),
    )
}

/// One toolbar above the list and map. No persistent controls cover the terrain.
pub fn field_workspace<'a, M: 'a>(
    layers: Element<'a, M>,
    picker: Element<'a, M>,
    context: Option<Element<'a, M>>,
    navigation: Element<'a, M>,
    finder: Option<Sidebar<'a, M>>,
    viewport: Element<'a, M>,
) -> Element<'a, M> {
    let layers = container(layers).width(FIELD_LIST).padding([0.0, INSET]);
    let mut bar = row![
        layers,
        container(picker).width(160),
        Space::new().width(Fill)
    ]
    .align_y(Center);
    if let Some(context) = context {
        bar = bar.push(container(context).width(FIELD_LIST).padding([0.0, GAP]));
    }
    let header = container(bar.push(navigation))
        .padding(Padding::ZERO.right(INSET))
        .height(FIELD_HEADER)
        .align_y(Center);
    let mut body = row![].height(Fill);
    if let Some(finder) = finder {
        body = body.push(
            container(finder.0)
                .width(FIELD_LIST)
                .height(Fill)
                .padding(Padding::from(INSET).top(0.0).bottom(GAP)),
        );
    } else {
        body = body.push(Space::new().width(GAP));
    }
    let map = container(viewport)
        .padding(Padding::ZERO.right(GAP).bottom(GAP))
        .width(Fill)
        .height(Fill);
    reading_pane(column![header, body.push(map)].into())
}

pub fn map_navigation<'a, M: Clone + 'a>(
    zoom_out: M,
    reset: M,
    zoom_in: M,
) -> Element<'a, M> {
    let action = |icon, label: &'static str, message| {
        surfaces::help(
            controls::IconButton::new(icon, message).view(),
            label,
            tooltip::Position::Bottom,
        )
    };
    layout::choices([
        action(Icon::Minimize, "Zoom out", zoom_out),
        action(Icon::Fit, "Reset map view", reset),
        action(Icon::Add, "Zoom in", zoom_in),
    ])
}
