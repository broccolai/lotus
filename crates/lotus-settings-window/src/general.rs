//! General preferences and the dock image controls.

use iced::Element;
use lotus_framework_ui::controls::Button;
use lotus_framework_ui::{layout, settings};
use lotus_settings_protocol::{
    GeneralOptions, MascotSelection, NotificationBadgeStyle, UpdateChannel,
};

use super::workspace;

#[derive(Clone, Copy, Debug)]
pub enum Edit {
    StartWithWindows(bool),
    UnpinnedApps(bool),
    AltTab(bool),
    Badges(NotificationBadgeStyle),
    Channel(UpdateChannel),
    ChooseImage,
    RestoreImage,
}

pub fn view(
    general: GeneralOptions,
    mascot: MascotSelection,
    mode: lotus_settings_protocol::DesktopMode,
) -> Element<'static, Edit> {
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

    let standalone = mode == lotus_settings_protocol::DesktopMode::Standalone;
    let mut rows = Vec::new();
    if !standalone {
        rows.push(toggle(
            "Start lotus when you sign in",
            general.start_with_windows,
            Edit::StartWithWindows,
        ));
    }
    rows.extend([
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
    ]);
    if !standalone {
        rows.extend([
            workspace::line(
                "Notification badges",
                settings::segmented_choice(
                    NotificationBadgeStyle::ALL.map(|style| (style, style.label())),
                    general.notification_badge_style,
                    Edit::Badges,
                ),
            ),
            workspace::line(
                "Update channel",
                settings::segmented_choice(
                    UpdateChannel::ALL.map(|channel| (channel, channel.label())),
                    general.update_channel,
                    Edit::Channel,
                ),
            ),
        ]);
    }
    rows.push(workspace::line("Dock image", images));
    workspace::rows(rows)
}

fn toggle(label: &str, value: bool, on_toggle: fn(bool) -> Edit) -> Element<'static, Edit> {
    lotus_framework_ui::ui::switch(label, value, on_toggle(!value)).view()
}
