use lotus_framework_core::theme::metrics::GAP;
use lotus_framework_ui::controls::{self, Segment};
use lotus_framework_ui::desktop::{self, Brand, Chrome, Rail, RailIndicator, RailItem};
use lotus_framework_ui::fields::{self, EntryKind};
use lotus_framework_ui::iced::widget::{Id, column, container, image, row, text};
use lotus_framework_ui::iced::{Element, Fill, Point, Size};
use lotus_framework_ui::icons::{GlyphTone, Icon};
use lotus_framework_ui::patterns::{briefing, schedule};
#[cfg(not(target_arch = "wasm32"))]
use lotus_framework_ui::preview::Scene;
use lotus_framework_ui::preview::State;
use lotus_framework_ui::settings::{self, SwitchLabel};
use lotus_framework_ui::{
    about, appearance, layout, overlay, popup, status, theme, typography, updates, wizard,
    workspace,
};

#[cfg(not(target_arch = "wasm32"))]
mod atlas;
#[cfg(not(target_arch = "wasm32"))]
pub mod export;
#[cfg(not(target_arch = "wasm32"))]
mod geometry;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(not(target_arch = "wasm32"))]
pub use geometry::check_geometry;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use atlas::{Atlas, AtlasRow};
#[cfg(not(target_arch = "wasm32"))]
pub use native::Native;

#[derive(Clone, Copy)]
pub struct StateSelection {
    pub name: &'static str,
    pub input: State,
    pub selected: bool,
}

type View = fn(bool, Option<()>) -> Element<'static, ()>;

pub struct Component {
    pub name: &'static str,
    pub size: Size<u32>,
    #[cfg(not(target_arch = "wasm32"))]
    pointer: Point,
    view: View,
    states: &'static [StateSelection],
}

impl Component {
    pub fn states(&self) -> impl Iterator<Item = StateSelection> {
        self.states.iter().copied()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn scene(&self, state: StateSelection) -> Scene<'static, ()> {
        Scene {
            size: self.size,
            pointer: self.pointer,
            content: container((self.view)(
                state.selected,
                (state.input != State::Disabled).then_some(()),
            ))
            .center(Fill)
            .padding([0, 16])
            .into(),
        }
    }
}

const fn state(input: State, selected: bool) -> StateSelection {
    StateSelection {
        name: input.name(),
        input,
        selected,
    }
}

const ACTION: &[StateSelection] = &[
    state(State::Rest, false),
    state(State::Hover, false),
    state(State::Press, false),
    state(State::Focus, false),
    state(State::Disabled, false),
];
const CHOICE: &[StateSelection] = &[
    state(State::Rest, false),
    state(State::Hover, false),
    state(State::Press, false),
    state(State::Focus, false),
    state(State::Selected, true),
    state(State::Disabled, false),
];
const TOGGLE: &[StateSelection] = &[
    state(State::Rest, false),
    StateSelection {
        name: "on",
        input: State::Rest,
        selected: true,
    },
    StateSelection {
        name: "on-hover",
        input: State::Hover,
        selected: true,
    },
    StateSelection {
        name: "on-press",
        input: State::Press,
        selected: true,
    },
    StateSelection {
        name: "on-focus",
        input: State::Focus,
        selected: true,
    },
    StateSelection {
        name: "on-disabled",
        input: State::Disabled,
        selected: true,
    },
    state(State::Hover, false),
    state(State::Press, false),
    state(State::Focus, false),
    state(State::Disabled, false),
];
const FEEDBACK: &[StateSelection] = &[
    StateSelection {
        name: "pickup",
        input: State::Rest,
        selected: false,
    },
    StateSelection {
        name: "complete",
        input: State::Rest,
        selected: true,
    },
];
const STATIC: &[StateSelection] = &[state(State::Rest, false)];
const BUSY: &[StateSelection] = &[
    state(State::Rest, false),
    StateSelection {
        name: "working",
        input: State::Rest,
        selected: true,
    },
    state(State::Disabled, false),
];
const LIVE_ACTION: &[StateSelection] = &[
    state(State::Rest, false),
    state(State::Hover, false),
    state(State::Press, false),
    state(State::Focus, false),
];
const RAIL_CHOICE: &[StateSelection] = &[
    state(State::Rest, false),
    state(State::Hover, false),
    state(State::Press, false),
    state(State::Focus, false),
    state(State::Selected, true),
];

const fn component(
    name: &'static str,
    size: Size<u32>,
    pointer: Point,
    view: View,
    states: &'static [StateSelection],
) -> Component {
    #[cfg(target_arch = "wasm32")]
    let _ = pointer;
    Component {
        name,
        size,
        #[cfg(not(target_arch = "wasm32"))]
        pointer,
        view,
        states,
    }
}

const STANDARD: Size<u32> = Size::new(210, 72);
const CENTER: Point = Point::new(105.0, 36.0);
const LEFT: Point = Point::new(28.0, 36.0);

const PAIR: &[StateSelection] = &[state(State::Rest, false), state(State::Selected, true)];
// Both exporters exercise the same label set and width reservation.
fn sample_button<'a, M: Clone + 'a>(
    name: &str,
    action: Option<M>,
    complete: bool,
    busy: bool,
    with_icon: bool,
) -> Element<'a, M> {
    button_sample(name, action, complete, busy, with_icon, None).view()
}

fn button_sample<M: Clone>(
    name: &str,
    action: Option<M>,
    complete: bool,
    busy: bool,
    with_icon: bool,
    custom_label: Option<&str>,
) -> controls::Button<M> {
    let (label, done, wait) = match name {
        "primary-button" => ("Apply", "Applied", "Applying..."),
        "text-button" => ("Check for updates", "Up to date", "Checking..."),
        "destructive-button" => ("Hide task", "Undo", "Hiding..."),
        "labeled-button" => ("Edit layout", "Done", "Saving..."),
        "busy-action" => ("Import", "Imported", "Importing..."),
        _ => unreachable!("unknown button sample"),
    };
    let button = controls::Button::<M>::new(custom_label.unwrap_or(label), action);
    let mut button = match name {
        "primary-button" | "busy-action" => button.primary(),
        "destructive-button" => button.destructive(),
        _ => button,
    }
    .completed(done, complete)
    .busy(wait, busy);
    if with_icon {
        button = button.icon(Icon::Edit);
    }
    button
}

fn sample_input<'a, M: Clone + 'a>(
    kind: EntryKind,
    value: &str,
    edit: Option<impl Fn(String) -> M + 'a>,
) -> Element<'a, M> {
    let hint = match kind {
        EntryKind::Search => "Find an event",
        EntryKind::Time => "h:mm",
        EntryKind::Text => "Name",
        _ => "",
    };
    let input = fields::Input::new(kind, hint, value);
    if let Some(edit) = edit {
        input.on_edit(edit).view()
    } else {
        input.view()
    }
}

fn sample_switch<'a, M: Clone + 'a>(
    name: &str,
    selected: bool,
    action: Option<M>,
) -> Element<'a, M> {
    let switch = lotus_framework_ui::ui::switch("Reminders", selected, action);
    match name {
        "switch-row" => switch.icon(Icon::Bell),
        "preference-switch" => switch.preference(Icon::Bell),
        "labeled-switch" => switch.label(SwitchLabel::Aligned),
        _ => switch,
    }
    .view()
}

fn bell<M: Clone>(selected: bool, action: Option<M>) -> controls::IconButton<M> {
    controls::IconButton::<M>::new(Icon::Bell, action)
        .selected_icon(Icon::BellFilled)
        .selected(selected)
        .hint("Remind me")
}

/// Native captures and the live example share the same form and layout.
fn digest<'a, M: Clone + 'a>(
    address: &str,
    frequency: usize,
    alerts: bool,
    saved: bool,
    edit: impl Fn(String) -> M + 'a,
    choose: impl Fn(usize) -> M,
    actions: (M, M),
) -> Element<'a, M> {
    let (toggle, save) = actions;
    let valid = address
        .split_once('@')
        .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'));
    let field =
        fields::Input::new(EntryKind::Text, "name@example.com", address).on_edit(edit);
    let cadence = lotus_framework_ui::ui::choices(
        [(0, "Daily"), (1, "Weekly"), (2, "Monthly")],
        frequency,
        choose,
    );
    let alerts = lotus_framework_ui::ui::switch("Include mentions", alerts, toggle)
        .preference(Icon::Bell);
    let apply = controls::Button::new("Save changes", (valid && !saved).then_some(save))
        .primary()
        .completed("Saved", saved);
    column![
        layout::section_heading("Email digest"),
        settings::preference_group([
            settings::line("Send to", field.view()),
            settings::line("Frequency", cadence),
            alerts.view()
        ]),
        container(apply).align_right(Fill),
    ]
    .spacing(2.0 * GAP)
    .into()
}

pub const CATALOG: &[Component] = &[
    component(
        "digest-settings",
        Size::new(564, 304),
        LEFT,
        |saved, _| digest("alex@example.com", 1, true, saved, |_| (), |_| (), ((), ())),
        PAIR,
    ),
    component(
        "about-credits",
        Size::new(560, 340),
        LEFT,
        |expanded, _| {
            about::view(about::Info {
                app_name: "Studio",
                version: "2.4.0",
                channel: None,
                update: Some(updates::View::new(updates::Phase::Checking, None)),
                credits: Some(about::Credits {
                    text: "Instrument Sans and the Iced community",
                    expanded,
                }),
            })
            .map(|_| ())
        },
        PAIR,
    ),
    component(
        "update-retry",
        Size::new(352, 232),
        LEFT,
        |blocked, _| {
            let update = if blocked {
                updates::View::new(
                    updates::Phase::Ready {
                        version: "2.5.0",
                        installed: true,
                    },
                    None,
                )
                .install_notice(updates::InstallNotice::Blocked(
                    "Finish exporting before restarting.",
                ))
            } else {
                updates::View::new(
                    updates::Phase::Available {
                        version: "2.5.0",
                        notes: "Faster exports and more shortcuts.",
                    },
                    Some("Download interrupted."),
                )
            };
            updates::popover("Studio", "2.4.0", update).map(|_| ())
        },
        PAIR,
    ),
    component(
        "restore-wizard",
        Size::new(560, 320),
        LEFT,
        |confirmed, _| {
            wizard::view(
                wizard::Step {
                    title: "Restore workspace",
                    detail: "Choose which layout to keep.",
                    position: Some((2, 3)),
                },
                lotus_framework_ui::ui::switch(
                    "Replace current layout",
                    confirmed,
                    Some(()),
                )
                .icon(Icon::Sidebar)
                .view(),
                wizard::Navigation {
                    primary_label: "Restore",
                    primary: confirmed.then_some(()),
                    back: Some(()),
                    cancel: Some(()),
                },
                None,
            )
        },
        PAIR,
    ),
    component(
        "opacity-draft",
        Size::new(336, 80),
        LEFT,
        |editing, action| {
            let mut draft = appearance::PercentageDraft::new();
            if editing {
                draft.update(
                    (),
                    appearance::PercentageEvent::Edit("7".into()),
                    0.0..=100.0,
                    true,
                );
            }
            appearance::percentage(
                "opacity",
                draft.view((), 52.0, 0.0..=100.0),
                action.is_some(),
            )
            .map(|_| ())
        },
        CHOICE,
    ),
    component(
        "studio-schedule",
        Size::new(460, 184),
        LEFT,
        |empty, _| {
            let rows = [
                ("10:30 AM", "Sound check", "00:09:10"),
                (
                    "11:45 PM",
                    "Final review with the entire production team",
                    "123:45:56",
                ),
            ];
            briefing::scrolling_section(
                Icon::Clock,
                "Upcoming",
                rows.into_iter()
                    .take(if empty {
                        0
                    } else {
                        2
                    })
                    .map(|(time, title, left)| {
                        schedule::upcoming_row(
                            time,
                            Icon::Clock.glyph(),
                            title,
                            left,
                            GlyphTone::Text,
                            Some(()),
                        )
                    }),
                "No upcoming events",
                None,
            )
        },
        PAIR,
    ),
    component(
        "studio-agenda",
        Size::new(572, 92),
        Point::new(532.0, 46.0),
        |selected, action| {
            schedule::entry(schedule::Entry {
                title: "Final review with the entire production team",
                artwork: None,
                timing: schedule::Timing::Scheduled {
                    active: false,
                    clock: "11:45 PM",
                    countdown: "123:45:56",
                    tone: GlyphTone::Text,
                    detail: Some("Studio B"),
                    edit: None,
                },
                action: bell(selected, action),
            })
        },
        CHOICE,
    ),
    component(
        "studio-task",
        Size::new(372, 200),
        LEFT,
        |blocked, _| {
            let header = layout::menu_heading("Weekly backup");
            let detail = layout::menu_caption("Every Friday");
            if blocked {
                layout::menu_groups([
                    header,
                    detail,
                    layout::menu_caption("Connect the archive drive."),
                ])
            } else {
                layout::menu_groups([
                    header,
                    detail,
                    layout::actions([
                        controls::Button::new("Skip", ()).view(),
                        controls::Button::new("Complete", ()).primary().view(),
                    ]),
                ])
            }
        },
        PAIR,
    ),
    component(
        "reminder-grid",
        Size::new(340, 184),
        LEFT,
        |named, _| {
            reminder_grid(
                if named {
                    280.0
                } else {
                    279.0
                },
                3,
            )
        },
        PAIR,
    ),
    component(
        "studio-dock",
        Size::new(484, 240),
        LEFT,
        |selected, _| {
            static CHROME: std::sync::OnceLock<Chrome> = std::sync::OnceLock::new();
            let dock = desktop::Dock::new(
                Brand::from_icon("studio-home", Icon::Sprout, ()),
                !selected,
                [RailItem::new(
                    "studio-events",
                    Icon::Clock,
                    "Schedule",
                    selected,
                    (),
                )],
            );
            desktop::Window::with_dock(dock, CHROME.get_or_init(Chrome::default), |_| ())
                .view(iced_element(), None, |_| ())
        },
        PAIR,
    ),
    component(
        "type-and-icons",
        Size::new(392, 160),
        Point::new(32.0, 108.0),
        |_, action| {
            column![
                layout::icon_label(Icon::Profile, layout::section_heading("Studio")),
                row![
                    container(typography::ellipsized(
                        if cfg!(target_arch = "wasm32") {
                            "Résumé · Studio · Production archive"
                        } else {
                            "Résumé · 東京 · 서울 — Production archive"
                        },
                        theme::TextRole::Body
                    ))
                    .width(Fill),
                    typography::tabular_number("1,234,567")
                ]
                .spacing(GAP)
                .align_y(lotus_framework_ui::iced::Center),
                row![
                    controls::IconButton::new(Icon::Bell, action)
                        .hint("Reminders")
                        .view(),
                    controls::Button::new("Export", action).primary().view(),
                    controls::Button::new("Discard", None::<()>).view()
                ]
                .spacing(GAP)
            ]
            .spacing(GAP)
            .into()
        },
        ACTION,
    ),
    component(
        "field-tools",
        Size::new(352, 72),
        LEFT,
        |selected, _| {
            layout::toolbar(
                popup::icon_trigger("finder", Icon::Sidebar, "Find on map", selected, ()),
                lotus_framework_ui::ui::choices(
                    [(0, "Studios"), (1, "Resources")],
                    0,
                    |_| (),
                ),
            )
        },
        RAIL_CHOICE,
    ),
    component(
        "search-and-choices",
        Size::new(664, 72),
        Point::new(384.0, 36.0),
        |selected, _| {
            lotus_framework_ui::ui::search(
                "Find a set or piece",
                "",
                Id::new("search"),
                |_| (),
            )
            .choices(
                [(0, "Sets"), (1, "Accessories"), (2, "Saved")],
                if selected {
                    2
                } else {
                    0
                },
                |_| (),
            )
            .into()
        },
        RAIL_CHOICE,
    ),
    component(
        "narrow-search",
        Size::new(332, 104),
        Point::new(58.0, 71.0),
        |selected, _| {
            lotus_framework_ui::ui::search("Find a piece", "", Id::new("narrow"), |_| ())
                .choices(
                    [(0, "Sets"), (1, "Accessories"), (2, "Saved")],
                    if selected {
                        2
                    } else {
                        0
                    },
                    |_| (),
                )
                .into()
        },
        RAIL_CHOICE,
    ),
    component(
        "catalogue-tools",
        Size::new(936, 72),
        Point::new(875.0, 36.0),
        |selected, action| {
            lotus_framework_ui::ui::search(
                "Search collection",
                "",
                Id::new("catalogue"),
                |_| (),
            )
            .choices([(0, "Closest"), (1, "Ready"), (2, "Browse")], 0, |_| ())
            .picker("catalogue-kind", "All categories", false, ())
            .toggle("Stats only", selected, action)
            .into()
        },
        TOGGLE,
    ),
    component(
        "detail-rows",
        Size::new(304, 168),
        LEFT,
        |_, _| {
            layout::detail_section(
                "Equipment",
                column![
                    layout::value_row("Level", theme::quantity("80")),
                    layout::value_row(
                        "A long item name with a fixed value at the right",
                        theme::quantity("85,521,970")
                    ),
                    layout::comparison_entry(
                        theme::body("Preferred"),
                        theme::quantity("84/100"),
                        true
                    ),
                ]
                .into(),
            )
        },
        STATIC,
    ),
    component(
        "counted-heading",
        Size::new(240, 128),
        LEFT,
        |_, _| {
            column![
                layout::control_row(layout::counted_heading(Icon::Layers, "Sets", 77)),
                layout::control_row(layout::counted_heading(Icon::Clock, "Studios", 5)),
                layout::control_row(layout::counted_heading(
                    Icon::Trophy,
                    "Projects",
                    1_608
                )),
            ]
            .into()
        },
        STATIC,
    ),
    component(
        "artwork-cell",
        Size::new(136, 96),
        Point::new(68.0, 48.0),
        |selected, _| {
            let selection = if selected {
                layout::ArtworkSelection::Individual
            } else {
                layout::ArtworkSelection::Off
            };
            layout::artwork_cell(
                Some(landscape(0)),
                selection,
                (),
                Id::new("preview-artwork-cell"),
            )
        },
        RAIL_CHOICE,
    ),
    component(
        "command-group",
        Size::new(344, 76),
        LEFT,
        |busy, action| {
            layout::command_group(
                controls::Button::new("Save", action)
                    .primary()
                    .busy("Saving...", busy),
                Some(controls::Button::new("Cancel", action)),
            )
        },
        BUSY,
    ),
    component(
        "amount-fields",
        Size::new(360, 92),
        Point::new(96.0, 56.0),
        |_, _| {
            layout::actions([
                fields::labeled_amount("Credits", "40", Id::new("credits"), |_| ()),
                fields::labeled_amount("Balance", "10000000", Id::new("balance"), |_| ()),
            ])
        },
        LIVE_ACTION,
    ),
    component(
        "icon-trigger",
        STANDARD,
        CENTER,
        |open, _| popup::icon_trigger("options", Icon::Options, "List options", open, ()),
        RAIL_CHOICE,
    ),
    component(
        "artwork-tile",
        Size::new(128, 128),
        Point::new(30.0, 42.0),
        |selected, _| {
            layout::artwork_tile(
                Icon::ShoppingBag.glyph(),
                "Equipment",
                selected,
                (),
                Id::new("tile"),
            )
        },
        RAIL_CHOICE,
    ),
    component(
        "activity-row",
        Size::new(360, 88),
        LEFT,
        |selected, _| {
            lotus_framework_ui::ui::activity_row(layout::ActivityRow {
                artwork: Icon::ShoppingBag.glyph(),
                title: "Weekly supplies",
                subtitle: "Shared",
                value: theme::caption("3 / 5").into(),
                selected,
                completed: false,
                message: (),
            })
        },
        RAIL_CHOICE,
    ),
    component(
        "busy-action",
        STANDARD,
        CENTER,
        |busy, action| sample_button("busy-action", action, false, busy, false),
        BUSY,
    ),
    component(
        "divided-rows",
        Size::new(240, 164),
        LEFT,
        |_, _| {
            layout::divided_rows(
                ["Studio A", "Studio B", "Remote"]
                    .map(|label| layout::ListRow::new(text(label), Some(())).view()),
                layout::RowDivider::Text,
            )
        },
        STATIC,
    ),
    component(
        "scroll-edge-hint",
        Size::new(260, 180),
        LEFT,
        |_, _| crate_scroll_hint(),
        STATIC,
    ),
    component(
        "rail-status-saved",
        Size::new(260, 200),
        Point::new(44.0, 168.0),
        |selected, _| rail_status(selected, RailIndicator::Saved),
        RAIL_CHOICE,
    ),
    component(
        "rail-status-waiting",
        Size::new(260, 200),
        Point::new(44.0, 168.0),
        |selected, _| rail_status(selected, RailIndicator::Waiting),
        RAIL_CHOICE,
    ),
    component(
        "rail-status-attention",
        Size::new(260, 200),
        Point::new(44.0, 168.0),
        |selected, _| rail_status(selected, RailIndicator::Attention),
        RAIL_CHOICE,
    ),
    component(
        "compact-status",
        Size::new(256, 80),
        Point::new(224.0, 40.0),
        |_, _| {
            status::compact_notice(
                status::Tone::Attention,
                "Saved data",
                "Teleport or relog to sync.",
                (),
            )
        },
        LIVE_ACTION,
    ),
    component(
        "icon-action",
        STANDARD,
        CENTER,
        |selected, action| {
            controls::IconButton::<()>::new(Icon::Edit, action)
                .selected(selected)
                .view()
        },
        CHOICE,
    ),
    component(
        "toolbar-icon",
        STANDARD,
        CENTER,
        |selected, action| {
            controls::IconButton::<()>::new(Icon::Search, action)
                .selected(selected)
                .view()
        },
        CHOICE,
    ),
    component(
        "text-button",
        STANDARD,
        CENTER,
        |_, action| sample_button("text-button", action, false, false, false),
        ACTION,
    ),
    component(
        "primary-button",
        STANDARD,
        CENTER,
        |_, action| sample_button("primary-button", action, false, false, false),
        ACTION,
    ),
    component(
        "destructive-button",
        STANDARD,
        CENTER,
        |_, action| sample_button("destructive-button", action, false, false, false),
        ACTION,
    ),
    component(
        "labeled-button",
        STANDARD,
        CENTER,
        |_, action| sample_button("labeled-button", action, false, false, true),
        ACTION,
    ),
    component(
        "link",
        STANDARD,
        CENTER,
        |_, action| controls::link("Credits & licenses", action),
        ACTION,
    ),
    component(
        "artwork-action",
        STANDARD,
        CENTER,
        |_, action| {
            controls::Button::new("Studio 1.2", action)
                .on_artwork()
                .view()
        },
        ACTION,
    ),
    component(
        "toggle-button",
        STANDARD,
        CENTER,
        |selected, action| {
            controls::Button::new("Resources", action)
                .toggle(selected)
                .view()
        },
        TOGGLE,
    ),
    component(
        "switch-row",
        STANDARD,
        CENTER,
        |selected, action| sample_switch("switch-row", selected, action),
        TOGGLE,
    ),
    component(
        "control-switch",
        STANDARD,
        CENTER,
        |selected, action| sample_switch("control-switch", selected, action),
        TOGGLE,
    ),
    component(
        "preference-switch",
        STANDARD,
        CENTER,
        |selected, action| sample_switch("preference-switch", selected, action),
        TOGGLE,
    ),
    component(
        "labeled-switch",
        STANDARD,
        CENTER,
        |selected, action| sample_switch("labeled-switch", selected, action),
        TOGGLE,
    ),
    component(
        "utility-row",
        STANDARD,
        CENTER,
        |selected, action| {
            layout::ListRow::with_icon(Icon::Sprout, "Resources", action)
                .selected(selected)
                .view()
        },
        TOGGLE,
    ),
    component(
        "picker-trigger",
        STANDARD,
        CENTER,
        |selected, action| controls::disclosure("All resources", selected, action),
        CHOICE,
    ),
    component(
        "utility-row-long",
        STANDARD,
        CENTER,
        |selected, action| {
            layout::ListRow::with_icon(
                Icon::Sprout,
                "Resources shared across production teams",
                action,
            )
            .selected(selected)
            .view()
        },
        TOGGLE,
    ),
    component(
        "menu-item-long",
        STANDARD,
        CENTER,
        |selected, action| {
            layout::MenuItem::<()>::new("All studios and production locations", action)
                .selected(selected)
                .view()
        },
        CHOICE,
    ),
    component(
        "menu-option",
        STANDARD,
        CENTER,
        |selected, action| {
            layout::MenuItem::<()>::new("Studio B", action)
                .checked(selected)
                .view()
        },
        CHOICE,
    ),
    component(
        "segmented",
        STANDARD,
        Point::new(60.0, 36.0),
        |selected, action| {
            lotus_framework_ui::ui::menu_segments([
                Segment::new("All", !selected, action),
                Segment::new("Nearby", selected, action),
            ])
        },
        CHOICE,
    ),
    component(
        "page-navigation",
        Size::new(480, 64),
        Point::new(280.0, 24.0),
        |selected, action| {
            workspace::section_navigation(
                "Agenda",
                [
                    Segment::new("Checklist", !selected, action),
                    Segment::new("Events", selected, action),
                ]
                .into_iter(),
                iced::widget::Space::new().into(),
            )
        },
        CHOICE,
    ),
    component(
        "tracked-segments",
        STANDARD,
        Point::new(60.0, 36.0),
        |selected, action| {
            lotus_framework_ui::ui::segments([
                Segment::new("All", !selected, action),
                Segment::new("Nearby", selected, action),
            ])
        },
        CHOICE,
    ),
    component(
        "search-field",
        STANDARD,
        CENTER,
        |_, action| sample_input(EntryKind::Search, "", action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "text-field",
        STANDARD,
        CENTER,
        |_, action| sample_input(EntryKind::Text, "Studio", action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "time-field",
        STANDARD,
        CENTER,
        |_, action| sample_input(EntryKind::Time, "1:30", action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "number-field",
        STANDARD,
        CENTER,
        |_, action| sample_input(EntryKind::Number, "40", action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "percentage-field",
        STANDARD,
        CENTER,
        |_, action| sample_input(EntryKind::Percentage, "80", action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "table-field",
        STANDARD,
        CENTER,
        |_, action| sample_input(EntryKind::TableNumber, "12500", action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "range",
        STANDARD,
        Point::new(85.0, 36.0),
        |_, action| fields::range(0.0..=100.0, 40.0, 1.0, action.map(|()| |_| ())),
        ACTION,
    ),
    component(
        "theme-card",
        Size::new(210, 136),
        Point::new(48.0, 60.0),
        |selected, action| {
            settings::palette_choice(
                "Slate",
                lotus_framework_ui::theme::Preset::Slate.palette(),
                selected,
                action,
            )
        },
        CHOICE,
    ),
    component(
        "list-row",
        STANDARD,
        CENTER,
        |selected, action| {
            layout::counted_row(
                lotus_framework_ui::typography::row_title("Aberrant Armadon", selected),
                "105",
                selected,
                action,
            )
        },
        CHOICE,
    ),
    component(
        "summary-row",
        Size::new(290, 84),
        Point::new(48.0, 42.0),
        |_, _| {
            layout::ListRow::new(
                layout::actions([
                    layout::text_stack(
                        theme::body("Studio B"),
                        Some(theme::caption("Editing suite").into()),
                    ),
                    theme::caption("1").into(),
                ]),
                Some(()),
            )
            .view()
        },
        LIVE_ACTION,
    ),
    component(
        "status-notice",
        Size::new(330, 92),
        Point::ORIGIN,
        |_, _| {
            status::Notice::new(status::Kind::Success, "Synced")
                .description("Your collection is up to date.")
                .view()
        },
        STATIC,
    ),
    component(
        "progress",
        STANDARD,
        Point::ORIGIN,
        |_, _| status::progress(0.0..=100.0, 40.0),
        STATIC,
    ),
    component(
        "progress-feedback",
        Size::new(392, 72),
        Point::ORIGIN,
        |selected, _| progress_feedback(selected),
        FEEDBACK,
    ),
    component(
        "searchable-list-compact",
        Size::new(800, 540),
        Point::ORIGIN,
        |_, _| searchable_list("", false, |_| (), ()),
        STATIC,
    ),
    component(
        "searchable-list",
        Size::new(1120, 740),
        Point::ORIGIN,
        |_, _| searchable_list("", false, |_| (), ()),
        STATIC,
    ),
    component(
        "bell-icon",
        STANDARD,
        CENTER,
        |selected, action| bell(selected, action).view(),
        CHOICE,
    ),
    component(
        "confirmation",
        Size::new(380, 190),
        Point::ORIGIN,
        |_, _| {
            popup::host(
                iced_element(),
                Some(popup::confirmation(
                    "preview-confirmation",
                    popup::Confirmation {
                        title: "Reset controls?",
                        detail: "Restore the default choices.",
                        action: "Reset",
                    },
                    (),
                    (),
                )),
                |_| (),
            )
        },
        STATIC,
    ),
];

// Small, deterministic artwork shared by desktop captures and the browser.
fn landscape(index: usize) -> image::Handle {
    const PALETTES: [[[u8; 3]; 4]; 3] = [
        [
            [243, 158, 135],
            [255, 219, 152],
            [154, 90, 111],
            [63, 52, 81],
        ],
        [
            [99, 152, 190],
            [198, 227, 224],
            [62, 119, 136],
            [33, 63, 89],
        ],
        [
            [155, 132, 193],
            [255, 190, 184],
            [98, 88, 146],
            [45, 42, 82],
        ],
    ];
    let [sky, horizon, back, front] = PALETTES[index % 3];
    let mut pixels = Vec::with_capacity(96 * 96 * 4);
    for y in 0_i32..96 {
        for x in 0_i32..96 {
            let x = if index % 2 == 1 {
                95 - x
            } else {
                x
            };
            let rgb = if y > 54 + x / 3 || y > 114 - x * 2 / 3 {
                front
            } else if y > 25 + (x - 27).abs() || y > 40 + (x - 80).abs() / 2 {
                back
            } else if (x - 64).pow(2) + (y - 29).pow(2) < 180 {
                [255, 242, 202]
            } else {
                std::array::from_fn(|i| {
                    u8::try_from(
                        (i32::from(sky[i]) * (96 - y) + i32::from(horizon[i]) * y) / 96,
                    )
                    .expect("color channel")
                })
            };
            pixels.extend_from_slice(&rgb);
            pixels.push(255);
        }
    }
    image::Handle::from_rgba(96, 96, pixels)
}

fn reminder_grid(width: f32, count: usize) -> Element<'static, ()> {
    overlay::adaptive_countdowns(width, 0..count, |plan, index| {
        let (name, time) = [
            ("Review", "12:34"),
            ("Studio", "06:20"),
            ("Rehearsal", "Now"),
        ][index % 3];
        overlay::event_tile(plan, landscape(index), name, time, status::Tone::Neutral)
    })
}

fn crate_scroll_hint() -> Element<'static, ()> {
    let rows = lotus_framework_ui::iced::widget::column(
        (1..=12).map(|index| layout::MenuItem::new(format!("Location {index}"), ()).view()),
    );
    workspace::List::new(rows, Id::new("location-list"))
        .header(text("Locations"))
        .on_canvas()
}

fn iced_element() -> Element<'static, ()> {
    lotus_framework_ui::iced::widget::Space::new()
        .width(Fill)
        .height(Fill)
        .into()
}

fn rail_status(selected: bool, indicator: RailIndicator) -> Element<'static, ()> {
    static CHROME: std::sync::OnceLock<Chrome> = std::sync::OnceLock::new();
    let rail =
        Rail::new(Brand::from_icon("preview-home", Icon::Sprout, ()), []).utilities([
            RailItem::new("preview-session", Icon::Profile, "Session", selected, ())
                .indicator(Some(indicator)),
        ]);
    desktop::Window::workspace(rail, CHROME.get_or_init(Chrome::default), |_| ()).view(
        iced_element(),
        None,
        |_| (),
    )
}

fn progress_feedback(selected: bool) -> Element<'static, ()> {
    layout::feedback_progress_row(
        layout::ProgressRow {
            title: "Tracked target".into(),
            value: if selected {
                layout::ProgressValue::Complete
            } else {
                layout::ProgressValue::Remaining {
                    count: std::num::NonZeroU32::new(12).expect("nonzero fixture"),
                    completion: 0.7,
                }
            },
            color: lotus_framework_ui::icons::GlyphTone::Accent.into(),
            selected: false,
            context: None,
        },
        Icon::Cat.glyph(),
        layout::ProgressFeedback {
            gain: if selected {
                0
            } else {
                5
            },
            animation: Some(if selected {
                layout::ProgressAnimation::Complete(0.4)
            } else {
                layout::ProgressAnimation::Pickup(0.4)
            }),
        },
    )
}

fn searchable_list<M: Clone + 'static>(
    query: &str,
    hide_missing: bool,
    edit: impl Fn(String) -> M + 'static,
    toggle: M,
) -> Element<'static, M> {
    use std::num::NonZeroU32;

    use layout::{
        ProgressReadoutColumn, ProgressReadoutFormat, ProgressRow, ProgressRowOptions,
        ProgressValue,
    };

    let entries = [
        (
            "Regional quests",
            ProgressValue::Goal {
                current: 8,
                target: NonZeroU32::new(10).expect("nonzero fixture"),
            },
        ),
        (
            "Merchant purchases",
            ProgressValue::Goal {
                current: 999_600,
                target: NonZeroU32::new(1_000_000).expect("nonzero fixture"),
            },
        ),
        (
            "Unavailable",
            ProgressValue::Unavailable {
                reason: "Waiting for sync",
            },
        ),
    ];
    let readouts = ProgressReadoutColumn::new(
        entries.map(|(_, value)| value),
        ProgressReadoutFormat::Compact,
    );
    let query_lower = query.to_lowercase();
    let rows = column(
        entries
            .into_iter()
            .filter(|(title, value)| {
                title.to_lowercase().contains(&query_lower)
                    && !(hide_missing && matches!(value, ProgressValue::Unavailable { .. }))
            })
            .map(|(title, value)| {
                layout::progress_row(
                    ProgressRow {
                        title: title.into(),
                        value,
                        color: lotus_framework_ui::icons::GlyphTone::Accent.into(),
                        selected: false,
                        context: None,
                    },
                    ProgressRowOptions::default()
                        .artwork(Icon::Check.glyph())
                        .column(readouts),
                )
            }),
    );
    let toolbar = lotus_framework_ui::ui::search(
        "Search titles",
        query,
        Id::new("preview-search"),
        edit,
    )
    .utilities(
        controls::IconButton::new(Icon::Settings, toggle.clone())
            .selected(hide_missing)
            .view(),
    )
    .filters(layout::choices([controls::Button::new(
        if hide_missing {
            "Available"
        } else {
            "All titles"
        },
        toggle,
    )
    .view()]));
    workspace::full_width(
        workspace::List::new(rows, Id::new("preview-list"))
            .header(toolbar)
            .in_pane(),
    )
}
