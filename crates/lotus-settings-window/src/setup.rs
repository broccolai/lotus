use iced::widget::{Space, column, container, row};
use iced::{Center, Element, Fill};
use lotus_framework_ui::controls::{ActionWidth, Button, Segment};
use lotus_framework_ui::{settings, theme, ui};
use lotus_settings_protocol::{DockZone, SetupAction, SetupOptions, SetupOutcome};

#[derive(Clone, Copy, Debug)]
pub(super) enum Event {
    Align(DockZone),
    AutoHide,
    AllDisplays,
    Media,
    Finish,
}

pub(super) struct FirstRun {
    baseline: SetupOptions,
    value: SetupOptions,
    notice: Option<&'static str>,
}

impl FirstRun {
    pub(super) fn new(options: SetupOptions) -> Self {
        Self {
            baseline: options,
            value: options,
            notice: None,
        }
    }

    pub(super) fn update(&mut self, event: Event) -> Option<SetupAction> {
        self.notice = None;
        let value = &mut self.value;
        match event {
            Event::Align(zone) => value.dock_zone = zone,
            Event::AutoHide => value.auto_hide_dock = !value.auto_hide_dock,
            Event::AllDisplays => value.show_on_all_monitors = !value.show_on_all_monitors,
            Event::Media => value.show_media_controls = !value.show_media_controls,
            Event::Finish => {
                return Some(SetupAction {
                    baseline: self.baseline,
                    next: *value,
                });
            }
        }
        None
    }

    pub(super) fn receive(&mut self, outcome: &SetupOutcome) {
        self.notice = match outcome {
            SetupOutcome::Conflict(current) => {
                self.value = self.value.rebase(self.baseline, *current);
                self.baseline = *current;
                Some("settings changed. check your choices and try again.")
            }
            SetupOutcome::Busy => Some("still saving another change. try again shortly."),
            SetupOutcome::Failed => Some("couldn't save your choices. try again."),
            SetupOutcome::Saved => None,
        };
    }

    pub(super) fn view(&self, pending: bool) -> Element<'_, Event> {
        let value = self.value;
        let positions = [
            (DockZone::Left, "left"),
            (DockZone::Center, "centre"),
            (DockZone::Right, "right"),
        ]
        .map(|(zone, label)| {
            Segment::new(
                label,
                zone == value.dock_zone,
                (!pending).then_some(Event::Align(zone)),
            )
        });
        let alignment = row![
            theme::body("app position").width(Fill),
            container(ui::menu_segments(positions)).width(204),
        ]
        .align_y(Center);
        let switch = |label: &'static str, enabled, event| {
            ui::switch(label, enabled, (!pending).then_some(event)).view()
        };
        let choices = settings::preference_group([
            alignment.into(),
            switch("auto-hide the dock", value.auto_hide_dock, Event::AutoHide),
            switch(
                "show on all displays",
                value.show_on_all_monitors,
                Event::AllDisplays,
            ),
            switch("media controls", value.show_media_controls, Event::Media),
        ]);
        let heading = column![
            super::workspace::mark::<Event>(72.0),
            super::workspace::wordmark(32.0),
        ]
        .align_x(Center);
        let done = Button::new("done", (!pending).then_some(Event::Finish))
            .primary()
            .width(ActionWidth::Dialog)
            .view();
        let page = column![
            heading,
            Space::new().height(20),
            choices,
            container(theme::caption(
                self.notice
                    .unwrap_or("you can change these later in settings")
            ))
            .center_y(44),
            done,
        ]
        .align_x(Center)
        .width(Fill);
        container(page)
            .padding(iced::Padding::new(0.0).horizontal(32).bottom(24))
            .center(Fill)
            .into()
    }
}
