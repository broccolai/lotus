//! One real Iced application per visible example. The host retains sample values
//! while a canvas is offscreen. No native installer or filesystem actions run here.
use lotus_framework_ui::iced::widget::{Id, container};
use lotus_framework_ui::iced::{self, Element, Fill};
use wasm_bindgen::prelude::*;

use super::{
    CATALOG, Component, EntryKind, Icon, Segment, appearance, controls, desktop, fields,
    layout, theme, workspace,
};

#[wasm_bindgen]
extern "C" {
    fn lotus_event(value: &str);
}

#[derive(Debug, Clone)]
enum Message {
    Activate,
    Save,
    Edit(String),
    Balance(String),
    Slide(f32),
    Choice(usize),
    Percentage(appearance::PercentageEvent),
    Reset,
    NextCategory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ready,
    Busy,
    Disabled,
}

struct Example {
    fixture: &'static Component,
    selected: bool,
    mode: Mode,
    with_icon: bool,
    saved: bool,
    label: Option<String>,
    height: controls::ActionHeight,
    width: controls::ActionWidth,
    text: String,
    balance: String,
    value: f32,
    choice: usize,
    category: usize,
    draft: appearance::PercentageDraft<()>,
}

const CATEGORIES: [&str; 3] = ["All categories", "Studios", "Projects"];

impl Example {
    fn update(&mut self, message: Message) {
        self.saved = matches!(message, Message::Save);
        match message {
            Message::Save => {}
            Message::Activate => self.selected = !self.selected,
            Message::Reset => self.selected = false,
            Message::Edit(text) => self.text = text,
            Message::Balance(text) => self.balance = text,
            Message::Slide(value) => self.value = value,
            Message::Choice(choice) => self.choice = choice,
            Message::NextCategory => self.category = (self.category + 1) % CATEGORIES.len(),
            Message::Percentage(event) => {
                if let Some(value) = self.draft.update((), event, 0.0..=100.0, true) {
                    self.value = value;
                }
            }
        }
        lotus_event(&serde_json::json!({"saved":self.saved,"icon":self.with_icon,"selected":self.selected,"text":self.text,
            "balance":self.balance,"value":self.value,"choice":self.choice,"category":self.category}).to_string());
    }

    fn view(&self) -> Element<'_, Message> {
        let live = self.mode == Mode::Ready;
        let action = live.then_some(Message::Activate);

        let name = self.fixture.name;
        let view: Element<'_, Message> = match name {
            "search-field" | "text-field" | "table-field" | "time-field"
            | "number-field" | "percentage-field" => {
                let kind = match name {
                    "text-field" => EntryKind::Text,
                    "table-field" => EntryKind::TableNumber,
                    "time-field" => EntryKind::Time,
                    "number-field" => EntryKind::Number,
                    "percentage-field" => EntryKind::Percentage,
                    _ => EntryKind::Search,
                };
                super::sample_input(kind, &self.text, live.then_some(Message::Edit))
            }
            "amount-fields" => layout::actions([
                fields::labeled_amount(
                    "Credits",
                    &self.text,
                    Id::new("credits"),
                    Message::Edit,
                ),
                fields::labeled_amount(
                    "Balance",
                    &self.balance,
                    Id::new("balance"),
                    Message::Balance,
                ),
            ]),
            "opacity-draft" => appearance::percentage(
                "opacity",
                self.draft.view((), self.value, 0.0..=100.0),
                live,
            )
            .map(Message::Percentage),
            "progress" => lotus_framework_ui::status::progress(0.0..=100.0, self.value),
            "range" => {
                fields::range(0.0..=100.0, self.value, 1.0, live.then_some(Message::Slide))
            }
            "primary-button" | "text-button" | "destructive-button" | "labeled-button"
            | "busy-action" => super::button_sample(
                name,
                action,
                self.selected,
                self.mode == Mode::Busy,
                self.with_icon,
                self.label.as_deref(),
            )
            .height(self.height)
            .width(self.width)
            .view(),
            "digest-settings" => super::digest(
                &self.text,
                self.choice,
                self.selected,
                self.saved,
                Message::Edit,
                Message::Choice,
                (Message::Activate, Message::Save),
            ),
            "command-group" => layout::command_group(
                controls::Button::new("Save", action)
                    .primary()
                    .busy("Saving...", self.selected),
                Some(controls::Button::new(
                    "Cancel",
                    live.then_some(Message::Reset),
                )),
            ),
            _ => self.composition(),
        };
        container(view).center(Fill).padding([0, 16]).into()
    }

    fn composition(&self) -> Element<'_, Message> {
        let name = self.fixture.name;
        let live = self.mode == Mode::Ready;
        let action = live.then_some(Message::Activate);
        match name {
            "search-and-choices" | "narrow-search" => lotus_framework_ui::ui::search(
                "Find a piece",
                &self.text,
                Id::new("search"),
                Message::Edit,
            )
            .choices(
                [(0, "Sets"), (1, "Accessories"), (2, "Saved")],
                self.choice,
                Message::Choice,
            )
            .into(),
            "searchable-list" | "searchable-list-compact" => super::searchable_list(
                &self.text,
                self.selected,
                Message::Edit,
                Message::Activate,
            ),
            "catalogue-tools" => lotus_framework_ui::ui::search(
                "Search collection",
                &self.text,
                Id::new("catalogue"),
                Message::Edit,
            )
            .choices(
                [(0, "Closest"), (1, "Ready"), (2, "Browse")],
                self.choice,
                Message::Choice,
            )
            .picker(
                "category",
                CATEGORIES[self.category],
                false,
                Message::NextCategory,
            )
            .toggle("Stats only", self.selected, action)
            .into(),
            "field-tools" => layout::toolbar(
                super::popup::icon_trigger(
                    "finder",
                    Icon::Sidebar,
                    "Find on map",
                    self.selected,
                    Message::Activate,
                ),
                lotus_framework_ui::ui::choices(
                    [(0, "Studios"), (1, "Resources")],
                    self.choice,
                    Message::Choice,
                ),
            ),
            "segmented" | "tracked-segments" | "page-navigation" => {
                let labels = if name == "page-navigation" {
                    ["Checklist", "Events"]
                } else {
                    ["All", "Nearby"]
                };
                let choices = [0, 1].map(|i| {
                    Segment::new(
                        labels[i],
                        self.choice == i,
                        live.then_some(Message::Choice(i)),
                    )
                });
                match name {
                    "page-navigation" => workspace::section_navigation(
                        "Agenda",
                        choices.into_iter(),
                        iced::widget::Space::new().into(),
                    ),
                    "segmented" => lotus_framework_ui::ui::menu_segments(choices),
                    _ => lotus_framework_ui::ui::segments(choices),
                }
            }
            "switch-row" | "labeled-switch" | "preference-switch" | "control-switch" => {
                super::sample_switch(name, self.selected, action)
            }
            "bell-icon" => super::bell(self.selected, action).view(),
            "progress-feedback" => {
                super::progress_feedback(self.selected).map(|()| Message::Activate)
            }
            _ => (self.fixture.view)(self.selected, live.then_some(()))
                .map(|()| Message::Activate),
        }
    }
}

#[wasm_bindgen]
pub fn mount(name: &str, preset: &str, mode: &str, saved: &str) -> Result<(), JsValue> {
    let fixture = CATALOG
        .iter()
        .find(|item| item.name == name)
        .ok_or("Unknown component")?;
    let preset = theme::Preset::ALL
        .into_iter()
        .find(|p| p.name() == preset)
        .ok_or("Unknown theme")?;
    let base = fixture
        .states()
        .find(|state| state.name == "rest")
        .unwrap_or(fixture.states[0]);
    let initial = match name {
        "digest-settings" => "alex@example.com",
        "text-field" => "Studio",
        "table-field" => "12500",
        "number-field" | "amount-fields" => "40",
        "percentage-field" => "80",
        "time-field" => "1:30",
        _ => "",
    };
    let data: serde_json::Value = serde_json::from_str(saved).unwrap_or_default();
    let mode = match mode {
        "Busy" => Mode::Busy,
        "Disabled" => Mode::Disabled,
        _ if base.input == super::State::Disabled => Mode::Disabled,
        _ => Mode::Ready,
    };
    let percentage = name == "opacity-draft";
    let boot = move || {
        let index = |key: &str| {
            data[key]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default()
                % 3
        };
        Example {
            fixture,
            selected: data["selected"]
                .as_bool()
                .unwrap_or(fixture.name == "digest-settings" || base.selected),
            saved: data["saved"].as_bool().unwrap_or(false),
            label: data["label"].as_str().map(str::to_owned),
            height: match data["height"].as_str() {
                Some("Compact") => controls::ActionHeight::Compact,
                Some("Large") => controls::ActionHeight::Large,
                _ => controls::ActionHeight::Regular,
            },
            width: match data["width"].as_str() {
                Some("Fill") => controls::ActionWidth::Fill,
                Some("Row") => controls::ActionWidth::Row,
                _ => controls::ActionWidth::Fit,
            },
            mode,
            with_icon: data["icon"]
                .as_bool()
                .unwrap_or(fixture.name == "labeled-button"),
            text: data["text"].as_str().unwrap_or(initial).into(),
            balance: data["balance"].as_str().unwrap_or("10000000").into(),
            value: serde_json::from_value(data["value"].clone()).unwrap_or(if percentage {
                52.0
            } else {
                40.0
            }),
            category: index("category"),
            choice: if fixture.name == "digest-settings" && data["choice"].is_null() {
                1
            } else {
                index("choice")
            },
            draft: appearance::PercentageDraft::new(),
        }
    };
    iced::application(boot, Example::update, Example::view)
        .window_size(iced::Size::new(
            f32::from(u16::try_from(fixture.size.width).unwrap_or(u16::MAX)),
            f32::from(u16::try_from(fixture.size.height).unwrap_or(u16::MAX)),
        ))
        .settings(desktop::application_settings())
        .theme(move |_: &Example| theme::preset(preset))
        .run()
        .map_err(|e| JsValue::from_str(&e.to_string()))
}
