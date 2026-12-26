//! General preferences and the dock image controls.

use iced::Element;
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::icons::{Icon, Phosphor};
use lotus_framework_ui::{layout, settings};
use lotus_settings_protocol::{GeneralOptions, MascotSelection, UpdateChannel};

use super::workspace::{section, switch};

#[derive(Clone, Copy, Debug)]
pub enum Edit {
    UnpinnedApps(bool),
    AltTab(bool),
    Prerelease(bool),

    ChooseImage,
    RestoreImage,
}

pub fn view(general: GeneralOptions, mascot: MascotSelection) -> Element<'static, Edit> {
    let custom = matches!(mascot, MascotSelection::Custom(_));
    let label = if custom {
        "Change…"
    } else {
        "Choose…"
    };
    let choose_image = Button::new(label, Edit::ChooseImage).view();
    let restore = custom.then(|| Button::new("Restore default", Edit::RestoreImage).view());
    let images = layout::actions(restore.into_iter().chain([choose_image]));

    settings::preferences([
        section(
            "Dock",
            [
                settings::preference_line(
                    Phosphor::FlowerLotus.into(),
                    "Dock image",
                    images,
                ),
                switch(
                    Icon::Layers,
                    "Show unpinned running apps",
                    general.show_unpinned_running_apps,
                    Edit::UnpinnedApps,
                ),
            ],
        ),
        section(
            "System",
            [
                switch(
                    Icon::Overlay,
                    "Use Lotus for Alt+Tab",
                    general.alt_tab_enabled,
                    Edit::AltTab,
                ),
                switch(
                    Icon::Update,
                    "Prerelease updates",
                    general.update_channel == UpdateChannel::Alpha,
                    Edit::Prerelease,
                ),
            ],
        ),
    ])
}
