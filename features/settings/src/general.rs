//! General preferences and the dock image controls.

use iced::Element;
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::icons::{Icon, Phosphor};
use lotus_framework_ui::{layout, settings};
use lotus_settings_protocol::{GeneralOptions, MascotSelection, UpdateChannel};

use super::shell_settings::dimension;
use super::workspace::{section, switch};

#[derive(Clone, Copy, Debug)]
pub enum Edit {
    UnpinnedApps(bool),
    AltTab(bool),
    Tiling(bool),
    Gap(u32),
    Margin(u32),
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
    let mut tiling = vec![switch(
        Icon::Layers,
        "Replace Windows Snap at next sign-in",
        general.tiling_enabled,
        Edit::Tiling,
    )];
    if general.tiling_enabled {
        tiling.extend([
            dimension(
                Icon::Sidebar,
                "Between windows",
                general.tile_gap,
                GeneralOptions::TILE_SPACING,
                Edit::Gap,
            ),
            dimension(
                Icon::Fit,
                "Around the layout",
                general.tile_margin,
                GeneralOptions::TILE_SPACING,
                Edit::Margin,
            ),
        ]);
    }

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
        section("Window tiling", tiling),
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
