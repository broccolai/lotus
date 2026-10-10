use super::{
    SettingsAction, SettingsControl, SettingsRect, SettingsScene, SettingsUpdatePrompt,
};

/// One mouse press, bound to the control's target and client-space geometry.
#[derive(Debug)]
pub struct SettingsPointerCapture {
    control: SettingsControl,
    bounds: SettingsRect,
    target: PointerTarget,
}

#[derive(Debug, Eq, PartialEq)]
enum PointerTarget {
    Control,
    Application(String),
    Font(String),
    Update(SettingsUpdatePrompt),
}

impl SettingsScene {
    pub fn capture_pointer(&self, x: u32, y: u32) -> Option<SettingsPointerCapture> {
        let control = self.hit_test(x, y)?;
        Some(SettingsPointerCapture {
            control,
            bounds: self.pointer_control_bounds(control)?,
            target: self.pointer_target(control)?,
        })
    }

    pub fn release_pointer(
        &mut self,
        capture: SettingsPointerCapture,
        x: u32,
        y: u32,
    ) -> SettingsAction {
        if self.hit_test(x, y) != Some(capture.control)
            || self.pointer_control_bounds(capture.control) != Some(capture.bounds)
            || self.pointer_target(capture.control) != Some(capture.target)
        {
            return SettingsAction::None;
        }
        self.pointer_activate(x, y)
    }

    fn pointer_control_bounds(&self, control: SettingsControl) -> Option<SettingsRect> {
        if let Some(picker) = &self.font_picker {
            picker
                .controls(self)
                .into_iter()
                .find(|(candidate, _)| *candidate == control)
                .map(|(_, bounds)| bounds)
        } else {
            self.layout().bounds(control)
        }
    }

    fn pointer_target(&self, control: SettingsControl) -> Option<PointerTarget> {
        Some(match control {
            SettingsControl::ApplicationRow(index)
            | SettingsControl::ChooseApplicationIcon(index)
            | SettingsControl::ResetApplicationIcon(index) => PointerTarget::Application(
                self.applications.get(index)?.id.to_ascii_lowercase(),
            ),
            SettingsControl::FontRow(index) => PointerTarget::Font(
                self.font_picker
                    .as_ref()?
                    .fonts()
                    .get(index)?
                    .to_lowercase(),
            ),
            SettingsControl::AcceptUpdate
            | SettingsControl::CancelUpdate
            | SettingsControl::ViewUpdateNotes => {
                PointerTarget::Update(self.update_prompt.clone()?)
            }
            _ => PointerTarget::Control,
        })
    }
}
