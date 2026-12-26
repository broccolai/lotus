//! The taskbar, status and search pages use the shared Settings geometry.

use iced::Element;
use lotus_framework_ui::icons::{Icon, Tabler};
use lotus_framework_ui::{fields, layout, settings, theme};
use lotus_settings_protocol::{DockZone, SearchOptions, StatusOptions, TaskbarOptions};

use super::workspace::{section, switch};

#[derive(Clone, Copy, Debug)]
pub enum TaskbarEdit {
    ShowDock(bool),
    HideFullscreen(bool),
    AutoHide(bool),
    AllMonitors(bool),
    DesktopButton(bool),
    RunningIndicators(bool),
    OtherDisplayIndicators(bool),
    AppBadges(bool),
    Position(DockZone),
    IconSize(u32),
    ItemSpacing(u32),
    HorizontalPadding(u32),
    VerticalPadding(u32),
    BottomOffset(u32),
    ScreenEdgeInset(u32),
}

impl TaskbarEdit {
    pub fn apply(self, value: &mut TaskbarOptions) {
        match self {
            Self::ShowDock(next) => value.show_app_dock = next,
            Self::HideFullscreen(next) => value.hide_when_fullscreen = next,
            Self::AutoHide(next) => value.auto_hide_dock = next,
            Self::AllMonitors(next) => value.show_on_all_monitors = next,
            Self::DesktopButton(next) => value.show_desktop_button = next,
            Self::OtherDisplayIndicators(next) => {
                value.show_other_display_indicators = next;
            }
            Self::RunningIndicators(next) => value.show_running_indicators = next,
            Self::AppBadges(next) => value.show_app_badges = next,
            Self::Position(next) => value.dock_zone = next,
            Self::IconSize(next) => value.icon_size = next,
            Self::ItemSpacing(next) => value.item_spacing = next,
            Self::HorizontalPadding(next) => value.horizontal_padding = next,
            Self::VerticalPadding(next) => value.vertical_padding = next,
            Self::BottomOffset(next) => value.bottom_offset = next,
            Self::ScreenEdgeInset(next) => value.screen_edge_inset = next,
        }
    }
}

pub fn taskbar(value: TaskbarOptions) -> Element<'static, TaskbarEdit> {
    use TaskbarEdit as Edit;

    settings::preferences([
        section(
            "Visibility",
            [
                switch(
                    Icon::Layers,
                    "Show dock",
                    value.show_app_dock,
                    Edit::ShowDock,
                ),
                switch(
                    Icon::Fit,
                    "Hide in fullscreen",
                    value.hide_when_fullscreen,
                    Edit::HideFullscreen,
                ),
                switch(
                    Icon::Minimize,
                    "Auto-hide",
                    value.auto_hide_dock,
                    Edit::AutoHide,
                ),
                switch(
                    Icon::Monitor,
                    "Show on all monitors",
                    value.show_on_all_monitors,
                    Edit::AllMonitors,
                ),
            ],
        ),
        section(
            "Layout",
            [
                position(value.dock_zone, Edit::Position),
                switch(
                    Icon::Sidebar,
                    "Show desktop button",
                    value.show_desktop_button,
                    Edit::DesktopButton,
                ),
                switch(
                    Icon::Dimming,
                    "Running indicators",
                    value.show_running_indicators,
                    Edit::RunningIndicators,
                ),
                switch(
                    Icon::Sidebar,
                    "Distinguish apps on other displays",
                    value.show_other_display_indicators,
                    Edit::OtherDisplayIndicators,
                ),
                switch(
                    Icon::Bell,
                    "App icon badges",
                    value.show_app_badges,
                    Edit::AppBadges,
                ),
            ],
        ),
        section(
            "Size and spacing",
            [
                dimension(
                    Icon::Fit,
                    "Icon size",
                    value.icon_size,
                    TaskbarOptions::ICON_SIZE,
                    Edit::IconSize,
                ),
                dimension(
                    Icon::Layers,
                    "Item spacing",
                    value.item_spacing,
                    TaskbarOptions::ITEM_SPACING,
                    Edit::ItemSpacing,
                ),
                dimension(
                    Icon::Sidebar,
                    "Horizontal padding",
                    value.horizontal_padding,
                    TaskbarOptions::HORIZONTAL_PADDING,
                    Edit::HorizontalPadding,
                ),
                dimension(
                    Icon::Overlay,
                    "Vertical padding",
                    value.vertical_padding,
                    TaskbarOptions::VERTICAL_PADDING,
                    Edit::VerticalPadding,
                ),
                dimension(
                    Icon::Minimize,
                    "Bottom offset",
                    value.bottom_offset,
                    TaskbarOptions::EDGE_OFFSET,
                    Edit::BottomOffset,
                ),
                dimension(
                    Icon::Monitor,
                    "Screen edge inset",
                    value.screen_edge_inset,
                    TaskbarOptions::EDGE_OFFSET,
                    Edit::ScreenEdgeInset,
                ),
            ],
        ),
    ])
}

#[derive(Clone, Copy, Debug)]
pub enum StatusEdit {
    ShowStatus(bool),
    StatusPosition(DockZone),
    Volume(bool),
    Hdr(bool),
    Network(bool),
    BackgroundApps(bool),
    Clock(bool),
    Date(bool),
    Use24HourTime(bool),
    ShowMedia(bool),
    MediaPosition(DockZone),
    MediaMetadata(bool),
}

impl StatusEdit {
    pub fn apply(self, value: &mut StatusOptions) {
        match self {
            Self::ShowStatus(next) => value.show_system_status = next,
            Self::StatusPosition(next) => value.system_status_zone = next,
            Self::Volume(next) => value.show_volume_status = next,
            Self::Hdr(next) => value.show_hdr_status = next,
            Self::Network(next) => value.show_network_status = next,
            Self::BackgroundApps(next) => value.show_background_apps_status = next,
            Self::Clock(next) => value.show_date_time_status = next,
            Self::Date(next) => value.show_date_in_status = next,
            Self::Use24HourTime(next) => value.use_24_hour_time = next,
            Self::ShowMedia(next) => value.show_media_controls = next,
            Self::MediaPosition(next) => value.media_zone = next,
            Self::MediaMetadata(next) => value.show_media_metadata = next,
        }
    }
}

pub fn status(value: StatusOptions) -> Element<'static, StatusEdit> {
    use StatusEdit as Edit;

    settings::preferences([
        section(
            "System status",
            [
                switch(
                    Icon::Options,
                    "Show status",
                    value.show_system_status,
                    Edit::ShowStatus,
                ),
                position(value.system_status_zone, Edit::StatusPosition),
                switch(Icon::Bell, "Volume", value.show_volume_status, Edit::Volume),
                switch(Icon::Dimming, "HDR", value.show_hdr_status, Edit::Hdr),
                switch(
                    Icon::Monitor,
                    "Network",
                    value.show_network_status,
                    Edit::Network,
                ),
                switch(
                    Icon::Layers,
                    "Background apps",
                    value.show_background_apps_status,
                    Edit::BackgroundApps,
                ),
            ],
        ),
        section(
            "Date and time",
            [
                switch(
                    Icon::Clock,
                    "Clock",
                    value.show_date_time_status,
                    Edit::Clock,
                ),
                switch(
                    Icon::Tabler(Tabler::CalendarEvent),
                    "Show date",
                    value.show_date_in_status,
                    Edit::Date,
                ),
                switch(
                    Icon::Clock,
                    "24-hour time",
                    value.use_24_hour_time,
                    Edit::Use24HourTime,
                ),
            ],
        ),
        section(
            "Media",
            [
                switch(
                    Icon::Overlay,
                    "Show media controls",
                    value.show_media_controls,
                    Edit::ShowMedia,
                ),
                position(value.media_zone, Edit::MediaPosition),
                switch(
                    Icon::Info,
                    "Track details",
                    value.show_media_metadata,
                    Edit::MediaMetadata,
                ),
            ],
        ),
    ])
}

#[derive(Clone, Copy, Debug)]
pub enum SearchEdit {
    Enabled(bool),
    WindowsKey(bool),
    ResultLimit(u32),
}

impl SearchEdit {
    pub const fn apply(self, value: &mut SearchOptions) {
        match self {
            Self::Enabled(next) => value.search_enabled = next,
            Self::WindowsKey(next) => value.search_open_with_windows_key = next,
            Self::ResultLimit(next) => value.search_result_limit = next,
        }
    }
}

pub fn search(
    value: SearchOptions,
    mode: lotus_settings_protocol::DesktopMode,
) -> Element<'static, SearchEdit> {
    use SearchEdit as Edit;

    let mut rows = Vec::new();
    if mode != lotus_settings_protocol::DesktopMode::Shell {
        rows.extend([
            switch(
                Icon::Search,
                "Enable search",
                value.search_enabled,
                Edit::Enabled,
            ),
            switch(
                Icon::Shell,
                "Open with the Windows key",
                value.search_open_with_windows_key,
                Edit::WindowsKey,
            ),
        ]);
    }
    rows.push(integer(
        Icon::Search,
        "Result limit",
        value.search_result_limit,
        SearchOptions::RESULT_LIMIT,
        "",
        Edit::ResultLimit,
    ));
    settings::preferences([section("Search", rows)])
}

fn position<M: Clone + 'static>(
    value: DockZone,
    on_select: fn(DockZone) -> M,
) -> Element<'static, M> {
    flexible_row(
        Icon::Location,
        "Position",
        104,
        settings::segmented_choice(
            [
                (DockZone::Left, "Left"),
                (DockZone::Center, "Center"),
                (DockZone::Right, "Right"),
            ],
            value,
            on_select,
        ),
    )
}

fn dimension<M: Clone + 'static>(
    icon: Icon,
    label: &str,
    value: u32,
    bounds: (u32, u32),
    on_change: fn(u32) -> M,
) -> Element<'static, M> {
    integer(icon, label, value, bounds, " DIP", on_change)
}

fn integer<M: Clone + 'static>(
    icon: Icon,
    label: &str,
    value: u32,
    (minimum, maximum): (u32, u32),
    unit: &str,
    on_change: fn(u32) -> M,
) -> Element<'static, M> {
    let dip = |value| f32::from(u16::try_from(value).expect("setting bounds fit u16"));
    let value = value.clamp(minimum, maximum);
    let slider = fields::range(
        dip(minimum)..=dip(maximum),
        dip(value),
        1.0,
        Some(move |number: f32| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the range supplies finite, nonnegative integer steps"
            )]
            let step = number.round() as u32;
            on_change(step)
        }),
    );
    let readout = settings::range_readout(slider, format!("{value}{unit}"));
    flexible_row(icon, label, 160, readout)
}

// Keep labels readable at minimum window width. The trailing control can
// shrink below its preferred width without moving its right edge.
fn flexible_row<M: 'static>(
    icon: Icon,
    label: &str,
    label_width: u32,
    control: Element<'static, M>,
) -> Element<'static, M> {
    layout::control_row(
        iced::widget::row![
            iced::widget::container(layout::icon_label(icon, theme::body(label)))
                .width(label_width),
            iced::widget::container(control)
                .width(iced::Fill)
                .align_x(iced::Right),
        ]
        .align_y(iced::Center)
        .spacing(8),
    )
}
