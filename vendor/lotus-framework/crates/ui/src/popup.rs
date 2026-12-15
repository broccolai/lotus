//! Window-level hosting for anchored panels and dialogs.

mod host;
mod motion;
mod operation;
mod region;
mod session;

use iced::widget::{Id, container};
use iced::{Element, Length, Rectangle};
use lotus_framework_core::theme::metrics::{DIALOG_ACTION_WIDTH, GAP};
pub use region::{OutlineTarget, outlined_region};
pub use session::{
    Active, Anchor, CloseReason, Closed, Delivery, Dismissed, PanelId, Session,
};

use crate::controls::ActionWidth;
pub use crate::controls::PickerWidth;
use crate::surfaces::{self, Alignment, PanelWidth};
use crate::{controls, focus, layout, settings, theme};
pub(crate) struct Trigger;

#[derive(Clone, Copy)]
pub struct Confirmation<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub action: &'a str,
}

/// Confirm a destructive action with a standard Cancel button and a labeled action.
pub fn confirmation<'a, M: Clone + 'a>(
    return_to: impl Into<Anchor>,
    copy: Confirmation<'_>,
    cancel: M,
    confirm: M,
) -> Panel<'a, M> {
    let actions = container(layout::actions([
        cancel_button(ActionWidth::Fill, cancel),
        controls::Button::new(copy.action, confirm)
            .destructive()
            .width(ActionWidth::Fill)
            .view(),
    ]))
    .max_width(DIALOG_ACTION_WIDTH * 2.0 + GAP);
    titled_dialog(
        return_to,
        copy.title,
        theme::body(copy.detail).into(),
        actions.into(),
    )
}

/// Select a value in a centered dialog. Choosing a result is handled by its content.
pub fn selection_dialog<'a, M: Clone + 'a>(
    return_to: impl Into<Anchor>,
    title: impl Into<String>,
    choices: Element<'a, M>,
    cancel: M,
) -> Panel<'a, M> {
    titled_dialog(
        return_to,
        title,
        choices,
        cancel_button(ActionWidth::Fit, cancel),
    )
}

fn titled_dialog<'a, M: 'a>(
    return_to: impl Into<Anchor>,
    title: impl Into<String>,
    content: Element<'a, M>,
    actions: Element<'a, M>,
) -> Panel<'a, M> {
    Panel::dialog(
        return_to,
        PanelWidth::Wide,
        settings::section(title, [content, actions]),
    )
}

fn cancel_button<'a, M: Clone + 'a>(width: ActionWidth, cancel: M) -> Element<'a, M> {
    controls::Button::new("Cancel", cancel).width(width).view()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Dismiss {
    Outside,
    Escape,
    FocusLost,
    AnchorLost,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Position {
    Anchored(Alignment),
    Rail,
    Centered,
}

pub struct Panel<'a, M> {
    id: PanelId,
    width: PanelWidth,
    position: Position,
    body: Element<'a, M>,
    region: Option<RegionActions<'a, M>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub panel: Rectangle,
    pub region: Option<Rectangle>,
}

struct RegionActions<'a, M> {
    on_placed: Box<dyn Fn(Placement) -> M + 'a>,
    on_target: Box<dyn Fn(usize) -> M + 'a>,
}

impl<'a, M: 'a> Panel<'a, M> {
    /// A utility panel beside a desktop rail item. Pass the item's stable ID.
    pub fn rail_popover(
        anchor: impl Into<Anchor>,
        width: PanelWidth,
        content: impl Into<Element<'a, M>>,
    ) -> Self {
        Self::new(
            anchor,
            width,
            Position::Rail,
            surfaces::popover(scroll_content(content), width),
        )
    }

    pub fn popover(
        anchor: impl Into<Anchor>,
        width: PanelWidth,
        alignment: Alignment,
        content: impl Into<Element<'a, M>>,
    ) -> Self {
        Self::new(
            anchor,
            width,
            Position::Anchored(alignment),
            surfaces::popover(scroll_content(content), width),
        )
    }

    pub fn menu(
        anchor: impl Into<Anchor>,
        width: PanelWidth,
        alignment: Alignment,
        content: impl Into<Element<'a, M>>,
    ) -> Self {
        Self::new(
            anchor,
            width,
            Position::Anchored(alignment),
            surfaces::menu(scroll_content(content), width),
        )
    }

    pub fn dialog(
        return_to: impl Into<Anchor>,
        width: PanelWidth,
        content: impl Into<Element<'a, M>>,
    ) -> Self {
        Self::new(
            return_to,
            width,
            Position::Centered,
            surfaces::dialog(scroll_content(content), width),
        )
    }

    fn new(
        anchor: impl Into<Anchor>,
        width: PanelWidth,
        position: Position,
        body: Element<'a, M>,
    ) -> Self {
        Self {
            id: PanelId {
                anchor: anchor.into(),
                generation: 0,
            },
            width,
            position,
            body,
            region: None,
        }
    }

    pub const fn id(&self) -> PanelId {
        self.id
    }

    fn map<N: 'a>(self, map: impl Fn(M) -> N + Copy + 'a) -> Panel<'a, N> {
        Panel {
            id: self.id,
            width: self.width,
            position: self.position,
            body: self.body.map(map),
            region: self.region.map(|actions| RegionActions {
                on_placed: Box::new(move |placement| map((actions.on_placed)(placement))),
                on_target: Box::new(move |target| map((actions.on_target)(target))),
            }),
        }
    }

    /// Allow a release on the same registered region target to emit an action.
    /// The placement callback receives the final panel bounds for content framing.
    #[must_use]
    pub fn region(
        mut self,
        on_placed: impl Fn(Placement) -> M + 'a,
        on_target: impl Fn(usize) -> M + 'a,
    ) -> Self {
        self.region = Some(RegionActions {
            on_placed: Box::new(on_placed),
            on_target: Box::new(on_target),
        });
        self
    }
}

fn scroll_content<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    layout::with_scroll_hint(
        layout::scrollable_area(content).height(Length::Shrink),
        layout::ScrollSurface::Utility,
    )
}

/// A disclosure that can anchor a panel. Use a unique ID within the window.
pub fn trigger<'a, M: Clone + 'a>(
    id: impl Into<Anchor>,
    label: impl Into<String>,
    open: bool,
    on_toggle: M,
) -> Element<'a, M> {
    picker_trigger(id, label, open, PickerWidth::Fit, on_toggle)
}

/// An icon disclosure has one keyboard target, owned by the anchor.
pub fn icon_trigger<'a, M: Clone + 'a>(
    anchor: impl Into<Anchor>,
    icon: crate::icons::Icon,
    hint: impl Into<String>,
    open: bool,
    toggle: M,
) -> Element<'a, M> {
    let trigger = anchor.into().control(toggle, |message| {
        controls::icon_target(icon, open, true)
            .on_press(message)
            .into()
    });
    surfaces::action_hint(trigger, hint, iced::widget::tooltip::Position::Bottom)
}

/// An anchored picker with one keyboard target and a named width.
pub fn picker_trigger<'a, M: Clone + 'a>(
    id: impl Into<Anchor>,
    label: impl Into<String>,
    open: bool,
    width: PickerWidth,
    on_toggle: M,
) -> Element<'a, M> {
    id.into().control(on_toggle, |message| {
        controls::picker_button(label, open, width)
            .on_press(message)
            .into()
    })
}

/// Open a dialog from a standard action and return focus here when it closes.
pub fn dialog_trigger<'a, M: Clone + 'a>(
    id: impl Into<Anchor>,
    label: impl Into<String>,
    on_open: Option<M>,
) -> Element<'a, M> {
    let button = controls::Button::new(label, on_open.clone()).view();
    match on_open {
        Some(message) => trigger_control(id, button, message),
        None => button,
    }
}

/// Give an existing one-action control a popup anchor and one keyboard target.
pub fn trigger_control<'a, M: Clone + 'a>(
    id: impl Into<Anchor>,
    control: impl Into<Element<'a, M>>,
    on_toggle: M,
) -> Element<'a, M> {
    focus::popup_trigger(control.into(), on_toggle, Id::new(id.into().name()), None)
}

#[derive(Clone, Copy, Default)]
pub struct HostOptions<'a> {
    frameless: bool,
    switchers: &'a [&'static str],
    application_focus_return: bool,
}

impl<'a> HostOptions<'a> {
    /// Preserve the desktop chrome and route registered popup controls while a panel is open.
    pub const fn frameless(switchers: &'a [&'static str]) -> Self {
        Self {
            frameless: true,
            switchers,
            application_focus_return: false,
        }
    }

    /// Let the application choose whether to restore focus after closing a panel.
    #[must_use]
    pub const fn application_focus_return(mut self) -> Self {
        self.application_focus_return = true;
        self
    }
}

/// Mount once around the window body. It owns Tab navigation and popup dismissal.
/// The application supplies at most one panel and removes it on dismissal.
pub fn host<'a, M: Clone + 'a>(
    body: impl Into<Element<'a, M>>,
    panel: Option<Panel<'a, M>>,
    on_dismiss: impl Fn(Dismiss) -> M + 'a,
) -> Element<'a, M> {
    host_with(body, panel, HostOptions::default(), on_dismiss)
}

pub fn host_with<'a, M: Clone + 'a>(
    body: impl Into<Element<'a, M>>,
    panel: Option<Panel<'a, M>>,
    options: HostOptions<'a>,
    on_dismiss: impl Fn(Dismiss) -> M + 'a,
) -> Element<'a, M> {
    host_with_identity(body, panel, options, move |event| on_dismiss(event.reason))
}

pub(crate) fn host_with_identity<'a, M: Clone + 'a>(
    body: impl Into<Element<'a, M>>,
    panel: Option<Panel<'a, M>>,
    options: HostOptions<'a>,
    on_dismiss: impl Fn(Dismissed) -> M + 'a,
) -> Element<'a, M> {
    Element::new(host::Host {
        body: body.into(),
        panel,
        options,
        on_dismiss: Box::new(on_dismiss),
    })
}
