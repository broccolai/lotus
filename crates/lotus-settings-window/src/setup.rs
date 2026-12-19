mod preview;
use iced::widget::{Space, column, container, row};
use iced::{Center, Element, Fill, Font, font};
use lotus_framework_ui::controls::{ActionWidth, Button, Segment};
use lotus_framework_ui::{layout, theme, ui};
use lotus_settings_protocol::{
    DockPart, DockZone, SetupAction, SetupOptions, SetupOutcome,
};
pub(super) use preview::Wallpaper;

#[derive(Clone, Copy, Debug)]
pub(super) enum Event {
    Select(Option<DockPart>),
    Align(DockPart, DockZone),
    AutoHide,
    AllDisplays,
    Media,
    Finish,
}

pub(super) struct FirstRun {
    samples: preview::Samples,
    selected: Option<DockPart>,
    baseline: SetupOptions,
    value: SetupOptions,
    notice: Option<&'static str>,
}

impl FirstRun {
    pub(super) fn new(options: SetupOptions) -> Self {
        Self {
            samples: preview::Samples::default(),
            selected: None,
            baseline: options,
            value: options,
            notice: None,
        }
    }

    pub(super) fn update(&mut self, event: Event) -> Option<SetupAction> {
        self.notice = None;
        let value = &mut self.value;
        let previous = self.selected.take();
        match event {
            Event::Select(part) => self.selected = part.filter(|p| Some(*p) != previous),
            Event::Align(part, zone) => match part {
                DockPart::Apps => value.dock_zone = zone,
                DockPart::Media => {
                    value.media_zone = zone;
                    value.show_media_controls = true;
                }
                DockPart::Status => value.system_status_zone = zone,
            },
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

    pub(super) fn wallpaper(&mut self, wallpaper: Option<Wallpaper>) {
        self.samples.wallpaper = wallpaper;
    }

    pub(super) fn preview(&mut self, sample: &lotus_settings_protocol::DockPreview) {
        self.samples.insert(sample);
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
        let heading = row![
            super::workspace::mark::<Event>(48.0),
            iced::widget::text("your dock")
                .font(Font {
                    weight: font::Weight::Bold,
                    ..Font::with_name("Georgia")
                })
                .size(27),
            Space::new().width(Fill),
            theme::body("drag each section left or right"),
        ]
        .spacing(12)
        .align_y(Center);
        let toggle = |label: &'static str, checked, event| {
            container(ui::switch(label, checked, (!pending).then_some(event)).view())
                .center_y(46)
        };
        let done = Button::new("done", (!pending).then_some(Event::Finish))
            .primary()
            .width(ActionWidth::Footer)
            .view();
        let action: Element<'_, Event> = if let Some(part) = self.selected {
            let label = match part {
                DockPart::Apps => "apps",
                DockPart::Media => "media controls",
                DockPart::Status => "system status",
            };
            let placements = DockZone::ALL
                .into_iter()
                .zip(["left", "centre", "right"])
                .map(|(zone, name)| {
                    let selected = part.zone(value) == zone;
                    (
                        Segment::new(
                            name,
                            selected,
                            (!pending).then_some(Event::Align(part, zone)),
                        ),
                        placement(zone, selected),
                    )
                });
            row![
                theme::body(label),
                container(lotus_framework_ui::controls::graphic_segments(placements))
                    .width(152)
            ]
            .align_y(Center)
            .spacing(12)
            .into()
        } else {
            theme::caption(self.notice.unwrap_or_default()).into()
        };
        let footer = row![action, Space::new().width(Fill), done].align_y(Center);
        let page = column![
            heading,
            Space::new().height(12),
            self.samples.view(value, self.selected, pending),
            Space::new().height(8),
            toggle("media controls", value.show_media_controls, Event::Media),
            layout::separator(),
            toggle("auto-hide the dock", value.auto_hide_dock, Event::AutoHide),
            layout::separator(),
            toggle(
                "show on all displays",
                value.show_on_all_monitors,
                Event::AllDisplays
            ),
            Space::new().height(Fill),
            footer
        ];
        container(page)
            .padding(iced::Padding::new(0.0).horizontal(32).bottom(24))
            .width(Fill)
            .height(Fill)
            .into()
    }
}

fn placement(zone: DockZone, selected: bool) -> Element<'static, Event> {
    use iced::alignment::Horizontal;
    let align = match zone {
        DockZone::Left => Horizontal::Left,
        DockZone::Center => Horizontal::Center,
        DockZone::Right => Horizontal::Right,
    };
    let ink = move |theme: &iced::Theme| {
        if selected {
            theme.palette().primary
        } else {
            theme.palette().text.scale_alpha(0.72)
        }
    };
    let dock = container(Space::new())
        .width(8)
        .height(3)
        .style(move |theme| {
            container::Style::default()
                .background(ink(theme))
                .border(iced::border::rounded(1))
        });
    let screen = container(dock)
        .width(22)
        .height(16)
        .padding(3)
        .align_x(align)
        .align_y(iced::Bottom)
        .style(move |theme| {
            container::Style::default()
                .border(iced::border::rounded(3).width(1).color(ink(theme)))
        });
    container(screen).center(Fill).into()
}
