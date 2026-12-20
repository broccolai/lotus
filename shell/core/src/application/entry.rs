use super::{ApplicationIdentity, LaunchSpec, trimmed_value};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationEntry {
    pub name: String,
    pub launch_target: String,
    pub arguments: Option<String>,
    arguments_embedded_in_target: bool,
    pub icon_source: String,
    pub app_user_model_id: Option<String>,
    pub source: ApplicationSource,
    pub hidden_until_search: bool,
}

/// A launcher owned by one application in the same immutable installed catalog.
/// Several launchers can share an application without duplicating runtime groups.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstalledLauncher {
    pub application_index: usize,
    pub entry: ApplicationEntry,
    /// Equivalent invocations for this launcher, including its resolved target
    /// and shortcut aliases. Other profiles of the same application stay separate.
    pub launch_aliases: Vec<LaunchSpec>,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum ApplicationSource {
    Running,
    #[default]
    Installed,
    Pinned,
}

impl ApplicationEntry {
    pub fn new(
        name: impl Into<String>,
        launch_target: impl Into<String>,
        icon_source: Option<String>,
    ) -> Self {
        let launch_target = launch_target.into();
        Self {
            name: name.into(),
            icon_source: icon_source
                .filter(|source| !source.trim().is_empty())
                .unwrap_or_else(|| launch_target.clone()),
            launch_target,
            arguments: None,
            arguments_embedded_in_target: false,
            app_user_model_id: None,
            source: ApplicationSource::default(),
            hidden_until_search: false,
        }
    }

    #[must_use]
    pub fn with_arguments(mut self, arguments: Option<&str>) -> Self {
        self.arguments = arguments.and_then(trimmed_value);
        self
    }

    #[must_use]
    pub fn with_embedded_arguments(mut self, arguments: Option<&str>) -> Self {
        self = self.with_arguments(arguments);
        self.arguments_embedded_in_target = self.arguments.is_some();
        self
    }

    #[must_use]
    pub fn invocation_arguments(&self) -> Option<&str> {
        (!self.arguments_embedded_in_target)
            .then_some(self.arguments.as_deref())
            .flatten()
    }

    #[must_use]
    pub fn with_app_user_model_id(mut self, app_user_model_id: impl Into<String>) -> Self {
        let app_user_model_id = app_user_model_id.into();
        self.app_user_model_id =
            (!app_user_model_id.trim().is_empty()).then_some(app_user_model_id);
        self
    }

    #[must_use]
    pub const fn with_source(mut self, source: ApplicationSource) -> Self {
        self.source = source;
        self
    }

    #[must_use]
    pub const fn hidden_until_search(mut self) -> Self {
        self.hidden_until_search = true;
        self
    }

    #[must_use]
    pub fn application_identity(&self) -> ApplicationIdentity {
        ApplicationIdentity::new(
            self.app_user_model_id.as_deref(),
            Some(&self.launch_target),
            None,
            std::iter::empty(),
        )
    }
}
