use super::{LaunchSpec, WindowApplicationFacts};

/// A failed property read carries no evidence that the previous value changed.
/// `Value(None)` for an optional property explicitly observes its removal.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum ObservedProperty<T> {
    #[default]
    Unavailable,
    Value(T),
}

impl<T> ObservedProperty<T> {
    fn apply_to(self, target: &mut T) {
        if let Self::Value(value) = self {
            *target = value;
        }
    }
}

/// Independently observed window properties. Process identity comes from process
/// enumeration and is deliberately outside this update.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WindowApplicationFactsObservation {
    pub window_app_user_model_id: ObservedProperty<Option<String>>,
    pub relaunch: ObservedProperty<Option<LaunchSpec>>,
    pub display_name: ObservedProperty<Option<String>>,
    pub icon_resource: ObservedProperty<Option<String>>,
    pub prevent_pinning: ObservedProperty<bool>,
}

impl WindowApplicationFactsObservation {
    pub fn apply_to(self, facts: &mut WindowApplicationFacts) {
        self.window_app_user_model_id
            .apply_to(&mut facts.window_app_user_model_id);
        self.relaunch.apply_to(&mut facts.relaunch);
        self.display_name.apply_to(&mut facts.display_name);
        self.icon_resource.apply_to(&mut facts.icon_resource);
        self.prevent_pinning.apply_to(&mut facts.prevent_pinning);
    }
}
