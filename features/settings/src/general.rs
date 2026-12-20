//! General preferences and the dock image controls.

use iced::Element;
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::layout;
use lotus_settings_protocol::{GeneralOptions, MascotSelection, UpdateChannel};

use super::workspace;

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
        "Change image"
    } else {
        "Choose image"
    };
    let choose_image = Button::new(label, Edit::ChooseImage).view();
    let restore =
        custom.then(|| Button::new("Restore Lotus icon", Edit::RestoreImage).view());
    let images = layout::actions([choose_image].into_iter().chain(restore));

    workspace::rows([
        toggle(
            "Show unpinned running applications",
            general.show_unpinned_running_apps,
            Edit::UnpinnedApps,
        ),
        toggle(
            "Replace Alt+Tab with lotus",
            general.alt_tab_enabled,
            Edit::AltTab,
        ),
        workspace::line("Dock image", images),
        toggle(
            "Prerelease updates",
            general.update_channel == UpdateChannel::Alpha,
            Edit::Prerelease,
        ),
    ])
}

fn toggle(label: &str, value: bool, on_toggle: fn(bool) -> Edit) -> Element<'static, Edit> {
    lotus_framework_ui::ui::switch(label, value, on_toggle(!value)).view()
}
