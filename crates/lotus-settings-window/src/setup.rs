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
    Align(DockPart, DockZone),
    AutoHide,
    AllDisplays,
    Media,
    Finish,
}

pub(super) struct FirstRun {
    samples: preview::Samples,
    baseline: SetupOptions,
    value: SetupOptions,
    notice: Option<&'static str>,
}

impl FirstRun {
    pub(super) fn new(options: SetupOptions) -> Self {
        Self {
            samples: preview::Samples::default(),
            baseline: options,
            value: options,
            notice: None,
        }
    }

    pub(super) fn update(&mut self, event: Event) -> Option<SetupAction> {
        self.notice = None;
        let value = &mut self.value;
        match event {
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
                .size(27)
        ]
        .spacing(12)
        .align_y(Center);
        let align = |part: DockPart, label: &'static str| {
            let media = part == DockPart::Media;
            let enabled = !media || value.show_media_controls;
            let mut segments = Vec::with_capacity(4);
            if media {
                segments.push((
                    Segment::new(
                        "hide media controls",
                        !enabled,
                        (!pending && enabled).then_some(Event::Media),
                    ),
                    container(theme::body("off")).center(Fill).into(),
                ));
            }
            for (zone, name) in DockZone::ALL.into_iter().zip(["left", "centre", "right"]) {
                let selected = enabled && part.zone(value) == zone;
                segments.push((
                    Segment::new(
                        name,
                        selected,
                        (!pending).then_some(Event::Align(part, zone)),
                    ),
                    placement(zone, selected),
                ));
            }
            container(
                row![
                    theme::body(label).width(Fill),
                    container(lotus_framework_ui::controls::graphic_segments(segments))
                        .width(if media {
                            204
                        } else {
                            152
                        })
                ]
                .align_y(Center),
            )
            .padding([0, 8])
            .center_y(46)
        };
        let toggle = |label: &'static str, checked, event| {
            container(ui::switch(label, checked, (!pending).then_some(event)).view())
                .center_y(46)
        };
        let done = Button::new("done", (!pending).then_some(Event::Finish))
            .primary()
            .width(ActionWidth::Footer)
            .view();
        let footer = row![
            theme::caption(self.notice.unwrap_or(if value.auto_hide_dock {
                "hover over the preview to reveal your dock"
            } else {
                "drag the pieces to arrange your dock"
            }))
            .width(Fill),
            done
        ]
        .align_y(Center);
        let page = column![
            heading,
            Space::new().height(12),
            self.samples.view(value, pending),
            Space::new().height(8),
            align(DockPart::Apps, "apps"),
            layout::separator(),
            align(DockPart::Media, "media controls"),
            layout::separator(),
            align(DockPart::Status, "system status"),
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
    let line = |width| {
        container(Space::new())
            .width(width)
            .height(2)
            .style(move |theme: &iced::Theme| {
                let color = if selected {
                    theme.palette().primary
                } else {
                    theme.palette().text.scale_alpha(0.72)
                };
                container::Style::default()
                    .background(color)
                    .border(iced::border::rounded(1))
            })
    };
    container(
        column![line(16), line(10), line(16), line(10)]
            .align_x(align)
            .spacing(2),
    )
    .center(Fill)
    .into()
}
