//! A frameless window's drag edge and hover-revealed window actions.

mod cover;

use iced::time::Instant;
use iced::widget::{
    Space, button, column, container, mouse_area, pin, row, stack, tooltip,
};
use iced::{Background, Border, Element, Fill, Padding, Rectangle, Size, Task, window};
use lotus_framework_core::theme::metrics::{
    COMPACT_CONTROL, CONTROL, CONTROL_RADIUS, GAP, LARGE_CONTROL, PANEL_RADIUS,
    SECTION_GAP, UNIT, WINDOW_ACTIONS_WIDTH, WINDOW_CHROME_HEIGHT, WORKSPACE_FRAME_INSET,
};

use super::{Navigation, dock, workspace};
use crate::controls::{self, ButtonStyle};
use crate::icons::Icon;
use crate::{surfaces, theme};

const CORNER_HEIGHT: f32 = WORKSPACE_FRAME_INSET + CONTROL + 2.0 * SECTION_GAP;
const DRAG_HIT_HEIGHT: f32 = 2.0 * GAP;

/// The upper-right area reserved for revealing and using the window actions.
pub fn window_actions_bounds(viewport: Size) -> Rectangle {
    let width = viewport.width.min(WINDOW_ACTIONS_WIDTH);
    Rectangle {
        x: viewport.width - width,
        y: 0.0,
        width,
        height: viewport.height.min(CORNER_HEIGHT),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowAction {
    Drag,
    Minimize,
    Close,
}

impl WindowAction {
    /// Request the Iced window operation. The app can handle Close first if it
    /// needs to save or finish work before closing.
    pub fn request<M>(self, id: window::Id) -> Task<M> {
        match self {
            Self::Drag => window::drag(id),
            Self::Minimize => window::minimize(id, true),
            Self::Close => window::close(id),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ChromeEvent {
    Hover(bool),
    Frame(Instant),
    Action(WindowAction),
}

#[derive(Default)]
pub struct Chrome {
    hovered: bool,
    progress: f32,
    last_frame: Option<Instant>,
}

impl Chrome {
    /// Returns a window operation for the host to apply to its native window.
    pub fn update(&mut self, event: ChromeEvent, now: Instant) -> Option<WindowAction> {
        match event {
            ChromeEvent::Hover(hovered) if self.hovered != hovered => {
                self.advance(now);
                self.hovered = hovered;
                self.last_frame = Some(now);
            }
            ChromeEvent::Hover(_) => {}
            ChromeEvent::Frame(frame) => self.advance(frame),
            ChromeEvent::Action(action) => return Some(action),
        }
        None
    }

    fn advance(&mut self, now: Instant) {
        let Some(previous) = self.last_frame else {
            return;
        };
        self.last_frame = Some(previous.max(now));
        let step = now.saturating_duration_since(previous).as_secs_f32()
            / crate::motion::REVEAL.as_secs_f32();
        if self.hovered {
            self.progress = (self.progress + step).min(1.0);
        } else {
            self.progress = (self.progress - step).max(0.0);
        }
    }

    fn is_animating(&self) -> bool {
        if self.hovered {
            self.progress < 1.0
        } else {
            self.progress > 0.0
        }
    }

    fn eased(&self) -> f32 {
        self.progress * self.progress * (3.0 - 2.0 * self.progress)
    }
}

/// Use for an undecorated window. Route chrome events to `Chrome::update`.
/// Mount the popup host outside the workspace so its panels sit above the chrome.
pub(super) fn frameless_workspace<'a, M: Clone + 'a>(
    navigation: Navigation<M>,
    content: impl Into<Element<'a, M>>,
    chrome: &Chrome,
    on_event: impl Fn(ChromeEvent) -> M + 'a,
    corner_controls: bool,
) -> Element<'a, M> {
    let drag = on_event(ChromeEvent::Action(WindowAction::Drag));
    let inset = match &navigation {
        Navigation::Rail(_) => super::RAIL_WIDTH,
        Navigation::Dock(_) => 0.0,
    };
    let coverage = (WINDOW_CHROME_HEIGHT - WORKSPACE_FRAME_INSET) * chrome.eased();
    let bar = bar(
        chrome,
        coverage,
        inset,
        drag.clone(),
        corner_controls,
        &on_event,
    );
    let content = container(content).width(Fill).height(Fill);
    let frame = chrome.last_frame.filter(|_| chrome.is_animating());
    let clip = if corner_controls {
        0.0
    } else {
        coverage
    };
    let content = cover::clip_top(content.into(), clip, frame, chrome.hovered, on_event);
    let strip = Space::new().width(Fill).height(WORKSPACE_FRAME_INSET);
    let content = column![strip, content].width(Fill).height(Fill).into();
    let body = match navigation {
        Navigation::Rail(rail) => workspace(rail, content),
        Navigation::Dock(dock) => dock::workspace(dock, content),
    };
    let drag = drag_region(drag, inset);
    let layers = if corner_controls {
        // Interactive artwork can cover the edge without taking the drag press.
        stack![body, drag, bar]
    } else {
        stack![drag, body, bar]
    };
    layers.width(Fill).height(Fill).into()
}

fn drag_region<'a, M: Clone + 'a>(drag: M, inset: f32) -> Element<'a, M> {
    let drag = mouse_area(Space::new().width(Fill).height(DRAG_HIT_HEIGHT)).on_press(drag);
    container(row![
        Space::new().width(inset),
        drag,
        Space::new().width(WINDOW_ACTIONS_WIDTH),
    ])
    .width(Fill)
    .height(Fill)
    .into()
}

fn bar<'a, M: Clone + 'a>(
    chrome: &Chrome,
    coverage: f32,
    inset: f32,
    drag: M,
    corner_controls: bool,
    on_event: &impl Fn(ChromeEvent) -> M,
) -> Element<'a, M> {
    let alpha = chrome.eased();
    let enabled = chrome.hovered && alpha > 0.15;
    let target = if corner_controls {
        Size::new(LARGE_CONTROL, CONTROL)
    } else {
        Size::new(COMPACT_CONTROL, COMPACT_CONTROL)
    };
    let buttons = row![
        control(
            Icon::Minimize,
            "Minimize",
            alpha,
            target,
            enabled.then(|| on_event(ChromeEvent::Action(WindowAction::Minimize)))
        ),
        control(
            Icon::Close,
            "Close",
            alpha,
            target,
            enabled.then(|| on_event(ChromeEvent::Action(WindowAction::Close)))
        ),
    ];
    let (controls, height): (Element<'a, M>, f32) = if corner_controls {
        if !chrome.hovered && alpha <= 0.0 {
            (
                Space::new()
                    .width(Fill)
                    .height(WORKSPACE_FRAME_INSET)
                    .into(),
                WORKSPACE_FRAME_INSET,
            )
        } else {
            // Cover a full toolbar group, including the space between buttons.
            // Once revealed, neither the glyphs nor their hit targets move.
            let plate =
                container(buttons.spacing(UNIT))
                    .padding(SECTION_GAP)
                    .style(move |theme| {
                        container::Style::default()
                            .background(theme::chrome(theme).scale_alpha(alpha))
                            .border(
                                Border::default().rounded(
                                    iced::border::top_right(PANEL_RADIUS)
                                        .bottom_left(SECTION_GAP),
                                ),
                            )
                    });
            let corner = container(iced::widget::opaque(plate))
                .padding(
                    Padding::ZERO
                        .top(WORKSPACE_FRAME_INSET)
                        .right(WORKSPACE_FRAME_INSET),
                )
                .width(Fill)
                .align_x(iced::Right);
            (corner.into(), CORNER_HEIGHT)
        }
    } else {
        let height = WORKSPACE_FRAME_INSET + coverage;
        let buttons = container(buttons)
            .padding(Padding::ZERO.right(WORKSPACE_FRAME_INSET))
            .width(Fill)
            .height(WINDOW_CHROME_HEIGHT)
            .align_x(iced::Right)
            .align_y(iced::Center);
        let actions = container(
            pin(buttons)
                .y(height - WINDOW_CHROME_HEIGHT)
                .width(Fill)
                .height(WINDOW_CHROME_HEIGHT),
        )
        .width(WINDOW_ACTIONS_WIDTH)
        .height(height)
        .clip(true);
        let drag = mouse_area(Space::new().width(Fill).height(height)).on_press(drag);
        (
            row![Space::new().width(inset), drag, actions]
                .width(Fill)
                .into(),
            height,
        )
    };
    let reveal = mouse_area(Space::new().width(WINDOW_ACTIONS_WIDTH).height(height))
        .on_enter(on_event(ChromeEvent::Hover(true)))
        .on_exit(on_event(ChromeEvent::Hover(false)));
    stack![controls, container(reveal).width(Fill).align_x(iced::Right),]
        .width(Fill)
        .into()
}

fn control<'a, M: Clone + 'a>(
    icon: Icon,
    label: &str,
    alpha: f32,
    target: Size,
    message: Option<M>,
) -> Element<'a, M> {
    let glyph = icon
        .tinted(16.0, |theme| theme.palette().text)
        .opacity(alpha);
    let button = button(
        container(glyph)
            .center_x(target.width)
            .center_y(target.height),
    )
    .padding(0)
    .on_press_maybe(message)
    .style(move |theme, status| {
        let mut style =
            controls::button_style(ButtonStyle::Selection(false), theme, status);
        style.border.radius = CONTROL_RADIUS.into();
        if icon == Icon::Close {
            let strength = match status {
                button::Status::Hovered => 0.23,
                button::Status::Pressed => 0.35,
                _ => 0.0,
            };
            style.background = Some(theme.palette().primary.scale_alpha(strength).into());
        }
        if let Some(Background::Color(fill)) = style.background {
            style.background = Some(fill.scale_alpha(alpha).into());
        }
        style
    });
    surfaces::action_hint(button, label, tooltip::Position::Bottom)
}
