//! Host-owned panel identity and transitions. Application drafts stay in the host.

use iced::Element;

use super::{Dismiss, Panel, trigger_control};

/// A stable, window-local anchor shared by a control and the panel it opens.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Anchor(&'static str);

impl Anchor {
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    pub const fn name(self) -> &'static str {
        self.0
    }

    /// Build pointer and keyboard activation from the same message.
    pub fn control<'a, M: Clone + 'a>(
        self,
        on_toggle: M,
        control: impl FnOnce(M) -> Element<'a, M>,
    ) -> Element<'a, M> {
        trigger_control(self.name(), control(on_toggle.clone()), on_toggle)
    }
}

impl From<&'static str> for Anchor {
    fn from(name: &'static str) -> Self {
        Self::new(name)
    }
}

/// Identifies one opening of a panel within its host window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PanelId {
    pub(super) anchor: Anchor,
    pub(super) generation: u64,
}

impl PanelId {
    pub const fn anchor(self) -> Anchor {
        self.anchor
    }
}

/// A dismissal requested by the widget host. Applications may receive it after a switch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dismissed {
    pub panel: PanelId,
    pub reason: Dismiss,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloseReason {
    Dismissed(Dismiss),
    Commit,
    Toggle,
    Switch,
    Navigation,
}

/// A result tagged with the opening that produced it. Keep this tag when
/// dispatching asynchronous work, including when reopening the same anchor.
#[derive(Clone, Debug)]
pub struct Delivery<M> {
    panel: PanelId,
    message: M,
}

impl PanelId {
    pub fn deliver<M>(self, message: M) -> Delivery<M> {
        Delivery {
            panel: self,
            message,
        }
    }
}

pub struct Active<K> {
    id: PanelId,
    key: K,
}

impl<K> Active<K> {
    pub const fn id(&self) -> PanelId {
        self.id
    }

    pub const fn key(&self) -> &K {
        &self.key
    }

    /// Build the view using the anchor and identity of the active opening.
    pub fn panel<'a, M: 'a>(
        &self,
        view: impl FnOnce(Anchor) -> Panel<'a, M>,
    ) -> Panel<'a, M> {
        self.bind(view(self.id.anchor))
    }

    /// Bind the opening and tag every body, placement and region message.
    /// The outer handler must call `Session::receive` before dispatch.
    pub fn route<'a, M: 'a, N: 'a>(
        &self,
        panel: Panel<'a, M>,
        wrap: impl Fn(Delivery<M>) -> N + Copy + 'a,
    ) -> Panel<'a, N> {
        let id = self.id;
        self.bind(panel)
            .map(move |message| wrap(id.deliver(message)))
    }

    /// Associate a panel returned by a composed component with this opening.
    pub fn bind<'a, M>(&self, mut panel: Panel<'a, M>) -> Panel<'a, M> {
        panel.id = self.id;
        panel
    }
}

/// A closed panel and the reason for closing it. The host applies app effects.
pub struct Closed<K> {
    pub key: K,
    pub reason: CloseReason,
    anchor: Anchor,
}

impl<K> Closed<K> {
    /// Restore to the original trigger when the next screen still contains it.
    pub const fn focus_return(&self) -> Option<Anchor> {
        match self.reason {
            CloseReason::Commit
            | CloseReason::Toggle
            | CloseReason::Dismissed(Dismiss::Outside | Dismiss::Escape) => {
                Some(self.anchor)
            }
            _ => None,
        }
    }
}

/// One panel session per window. It validates delayed events without owning the
/// application's navigation, preview effects, or persistence.
pub struct Session<K> {
    active: Option<Active<K>>,
    generation: u64,
}

impl<K> Default for Session<K> {
    fn default() -> Self {
        Self {
            active: None,
            generation: 0,
        }
    }
}

impl<K> Session<K> {
    pub const fn active(&self) -> Option<&Active<K>> {
        self.active.as_ref()
    }

    pub fn accepts(&self, id: PanelId) -> bool {
        self.active().is_some_and(|active| active.id == id)
    }

    /// Reject delayed input after a close, switch or same-anchor reopen.
    pub fn receive<M>(&self, delivery: Delivery<M>) -> Option<M> {
        self.accepts(delivery.panel).then_some(delivery.message)
    }

    /// Start a new opening and report any previous panel's switch.
    pub fn open(&mut self, key: K, anchor: Anchor) -> Option<Closed<K>> {
        let closed = self.close(CloseReason::Switch);
        self.generation = self.generation.wrapping_add(1);
        self.active = Some(Active {
            id: PanelId {
                anchor,
                generation: self.generation,
            },
            key,
        });
        closed
    }

    pub fn toggle(&mut self, key: K, anchor: Anchor) -> Option<Closed<K>>
    where
        K: PartialEq,
    {
        if self
            .active()
            .is_some_and(|active| active.id.anchor == anchor && active.key == key)
        {
            self.close(CloseReason::Toggle)
        } else {
            self.open(key, anchor)
        }
    }

    pub fn dismiss(&mut self, event: Dismissed) -> Option<Closed<K>> {
        if self.accepts(event.panel) {
            self.close(CloseReason::Dismissed(event.reason))
        } else {
            None
        }
    }

    pub fn close(&mut self, reason: CloseReason) -> Option<Closed<K>> {
        let active = self.active.take()?;
        Some(Closed {
            key: active.key,
            reason,
            anchor: active.id.anchor,
        })
    }
}
