use std::ops::RangeInclusive;

use iced::Element;
use iced::widget::{Id, tooltip};

use crate::{fields, settings, surfaces};

#[derive(Clone, Copy)]
pub struct Percentage<'a> {
    pub percent: f32,
    pub minimum: f32,
    pub maximum: f32,
    pub draft: Option<&'a str>,
}

#[derive(Clone, Debug)]
pub enum PercentageEvent {
    Change(f32),
    Edit(String),
    Commit,
    Cancel,
}

/// One pending percentage edit across related fields. Store accepted values in the app.
pub struct PercentageDraft<Field> {
    active: Option<(Field, String)>,
}

impl<Field> Default for PercentageDraft<Field> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Field> PercentageDraft<Field> {
    pub const fn new() -> Self {
        Self { active: None }
    }

    pub fn clear(&mut self) {
        self.active = None;
    }
}

impl<Field: Copy + Eq> PercentageDraft<Field> {
    pub fn view(
        &self,
        field: Field,
        percent: f32,
        bounds: RangeInclusive<f32>,
    ) -> Percentage<'_> {
        Percentage {
            percent,
            minimum: *bounds.start(),
            maximum: *bounds.end(),
            draft: self
                .active
                .as_ref()
                .and_then(|(editing, text)| (*editing == field).then_some(text.as_str())),
        }
    }

    /// Return an accepted value in percentage points. Typing alone never changes the value.
    pub fn update(
        &mut self,
        field: Field,
        event: PercentageEvent,
        bounds: RangeInclusive<f32>,
        enabled: bool,
    ) -> Option<f32> {
        let editing = self
            .active
            .as_ref()
            .is_some_and(|(active, _)| *active == field);
        if !enabled || !fields::valid_percentage_bounds(&bounds) {
            if editing {
                self.clear();
            }
            return None;
        }

        let percent = match event {
            PercentageEvent::Change(percent) => percent,
            PercentageEvent::Edit(text) => {
                self.active =
                    Some((field, text.trim_end().trim_end_matches('%').to_owned()));
                return None;
            }
            PercentageEvent::Commit if editing => {
                let (_, text) = self.active.take()?;
                text.trim()
                    .trim_end_matches('%')
                    .trim()
                    .parse::<f32>()
                    .ok()?
            }
            PercentageEvent::Cancel if editing => {
                self.clear();
                return None;
            }
            PercentageEvent::Commit | PercentageEvent::Cancel => return None,
        };
        if !bounds.contains(&percent) {
            return None;
        }

        self.clear();
        Some(percent)
    }
}

/// A slider and editable readout with a stable ID and explicit commit and cancel events.
pub fn percentage(
    id: &'static str,
    value: Percentage<'_>,
    enabled: bool,
) -> Element<'static, PercentageEvent> {
    let bounds = value.minimum..=value.maximum;
    let enabled = enabled && fields::valid_percentage_bounds(&bounds);
    let text = if enabled {
        value
            .draft
            .map_or_else(|| format!("{:.0}", value.percent), str::to_owned)
    } else {
        "—".into()
    };
    let slider = fields::percent_range(
        value.percent,
        bounds,
        enabled.then_some(PercentageEvent::Change),
    );
    let input = fields::draft_percentage(
        &text,
        Id::new(id),
        enabled.then_some(PercentageEvent::Edit),
        PercentageEvent::Commit,
        PercentageEvent::Cancel,
    );
    let input = if enabled {
        surfaces::help(
            input,
            format!("{:.0}–{:.0}% · Enter to set", value.minimum, value.maximum),
            tooltip::Position::Top,
        )
    } else {
        input
    };
    settings::range_value(slider, input)
}
