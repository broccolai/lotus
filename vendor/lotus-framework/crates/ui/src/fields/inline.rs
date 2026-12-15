use iced::Element;
use iced::widget::{Id, column, row};
use lotus_framework_core::theme::metrics::{GAP, UNIT};

use super::{EntryKind, Input};
use crate::{controls, focus, theme};

#[must_use]
pub struct InlineEditor<'a, M> {
    label: Option<&'a str>,
    kind: EntryKind,
    placeholder: &'a str,
    value: &'a str,
    id: Id,
    submit_label: &'a str,
    submit: Option<M>,
    valid: bool,
    cancel: Option<M>,
    clear: Option<M>,
    feedback: Option<&'a str>,
}

impl<'a, M> InlineEditor<'a, M> {
    /// An absent action disables both the primary button and Enter.
    pub fn new(
        placeholder: &'a str,
        value: &'a str,
        id: Id,
        submit_label: &'a str,
        submit: impl Into<Option<M>>,
    ) -> Self {
        Self {
            label: None,
            kind: EntryKind::Text,
            placeholder,
            value,
            id,
            submit_label,
            submit: submit.into(),
            valid: true,
            cancel: None,
            clear: None,
            feedback: None,
        }
    }

    /// Edit an hours:minutes duration. Parsing and limits belong to the host.
    pub fn duration(label: &'a str, value: &'a str, id: Id, save: M, cancel: M) -> Self {
        Self {
            label: Some(label),
            kind: EntryKind::Time,
            cancel: Some(cancel),
            ..Self::new("h:mm", value, id, "Save", save)
        }
    }

    /// Keep Enter available for validation feedback while disabling the Save button.
    pub fn validate_on_enter(mut self, valid: bool) -> Self {
        self.valid = valid;
        self
    }

    pub fn clear(mut self, clear: Option<M>) -> Self {
        self.clear = clear;
        self
    }

    pub fn feedback(mut self, feedback: Option<&'a str>) -> Self {
        self.feedback = feedback;
        self
    }
}

impl<'a, M: Clone + 'a> InlineEditor<'a, M> {
    /// Escape cancels from the field when a Cancel action is present.
    pub fn view(self, on_edit: impl Fn(String) -> M + 'a) -> Element<'a, M> {
        let mut input = Input::new(self.kind, self.placeholder, self.value)
            .id(self.id)
            .on_edit(on_edit);
        if let Some(message) = &self.submit {
            input = input.on_submit(message.clone());
        }
        let field = input.view();
        let field = match &self.cancel {
            Some(cancel) => {
                focus::cancel_input(field, cancel.clone(), focus::CancelInput::Escape)
            }
            None => field,
        };

        let mut line = row(self.label.map(|label| theme::caption(label).into()))
            .spacing(GAP)
            .align_y(iced::Center)
            .push(field)
            .push(
                controls::Button::new(
                    self.submit_label,
                    self.submit.filter(|_| self.valid),
                )
                .primary()
                .view(),
            );
        for (label, action) in [("Cancel", self.cancel), ("Clear", self.clear)] {
            if let Some(action) = action {
                line = line.push(controls::Button::new(label, action).view());
            }
        }
        let mut content = column![line].spacing(UNIT);
        if let Some(feedback) = self.feedback {
            content = content.push(theme::caption(feedback).style(|theme| {
                iced::widget::text::Style {
                    color: Some(theme.palette().warning),
                }
            }));
        }
        content.into()
    }
}
