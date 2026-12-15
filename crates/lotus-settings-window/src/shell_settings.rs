//! The taskbar, status and search pages use the shared Settings geometry.

use iced::Element;
use lotus_framework_ui::{fields, settings};
use lotus_settings_protocol::{DockZone, SearchOptions, StatusOptions, TaskbarOptions};

#[derive(Clone, Copy, Debug)]
pub enum TaskbarEdit {
    ShowDock(bool),
    HideFullscreen(bool),
    AutoHide(bool),
    AllMonitors(bool),
    DesktopButton(bool),
    RunningIndicators(bool),
    Position(DockZone),
    IconSize(u32),
    ItemSpacing(u32),
    HorizontalPadding(u32),
    VerticalPadding(u32),
    BottomOffset(u32),
    ScreenEdgeInset(u32),
    Replacement(bool),
}

impl TaskbarEdit {
    pub fn apply(self, value: &mut TaskbarOptions) {
        match self {
            Self::ShowDock(next) => value.show_app_dock = next,
            Self::HideFullscreen(next) => value.hide_when_fullscreen = next,
            Self::AutoHide(next) => value.auto_hide_dock = next,
            Self::AllMonitors(next) => value.show_on_all_monitors = next,
            Self::DesktopButton(next) => value.show_desktop_button = next,
            Self::RunningIndicators(next) => value.show_running_indicators = next,
            Self::Position(next) => value.dock_zone = next,
            Self::IconSize(next) => value.icon_size = next,
            Self::ItemSpacing(next) => value.item_spacing = next,
            Self::HorizontalPadding(next) => value.horizontal_padding = next,
            Self::VerticalPadding(next) => value.vertical_padding = next,
            Self::BottomOffset(next) => value.bottom_offset = next,
            Self::ScreenEdgeInset(next) => value.screen_edge_inset = next,
            Self::Replacement(next) => value.set_replacement(next),
        }
    }
}

pub fn taskbar(
    value: TaskbarOptions,
    mode: lotus_settings_protocol::DesktopMode,
) -> Element<'static, TaskbarEdit> {
    use TaskbarEdit as Edit;

    let mut sections = vec![
        super::workspace::section(
            "Visibility",
            [
                switch("Application dock", value.show_app_dock, Edit::ShowDock),
                switch(
                    "Hide in fullscreen",
                    value.hide_when_fullscreen,
                    Edit::HideFullscreen,
                ),
                switch("Auto-hide", value.auto_hide_dock, Edit::AutoHide),
                switch(
                    "All monitors",
                    value.show_on_all_monitors,
                    Edit::AllMonitors,
                ),
            ],
        ),
        super::workspace::section(
            "Layout",
            [
                position("Dock position", value.dock_zone, Edit::Position),
                switch(
                    "Desktop button",
                    value.show_desktop_button,
                    Edit::DesktopButton,
                ),
                switch(
                    "Running indicators",
                    value.show_running_indicators,
                    Edit::RunningIndicators,
                ),
                dimension(
                    "Icon size",
                    value.icon_size,
                    TaskbarOptions::ICON_SIZE,
                    Edit::IconSize,
                ),
                dimension(
                    "Item spacing",
                    value.item_spacing,
                    TaskbarOptions::ITEM_SPACING,
                    Edit::ItemSpacing,
                ),
                dimension(
                    "Horizontal padding",
                    value.horizontal_padding,
                    TaskbarOptions::HORIZONTAL_PADDING,
                    Edit::HorizontalPadding,
                ),
                dimension(
                    "Vertical padding",
                    value.vertical_padding,
                    TaskbarOptions::VERTICAL_PADDING,
                    Edit::VerticalPadding,
                ),
                dimension(
                    "Bottom offset",
                    value.bottom_offset,
                    TaskbarOptions::EDGE_OFFSET,
                    Edit::BottomOffset,
                ),
                dimension(
                    "Screen edge inset",
                    value.screen_edge_inset,
                    TaskbarOptions::EDGE_OFFSET,
                    Edit::ScreenEdgeInset,
                ),
            ],
        ),
    ];
    if mode != lotus_settings_protocol::DesktopMode::Standalone {
        sections.push(super::workspace::section(
            "Windows integration",
            [switch(
                "Replace taskbar",
                value.replace_windows_taskbar,
                Edit::Replacement,
            )],
        ));
    }
    settings::groups(sections)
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

    settings::groups([
        super::workspace::section(
            "System status",
            [
                switch("Show status", value.show_system_status, Edit::ShowStatus),
                position(
                    "Status position",
                    value.system_status_zone,
                    Edit::StatusPosition,
                ),
                switch("Volume", value.show_volume_status, Edit::Volume),
                switch("HDR", value.show_hdr_status, Edit::Hdr),
                switch("Network", value.show_network_status, Edit::Network),
                switch(
                    "Background apps",
                    value.show_background_apps_status,
                    Edit::BackgroundApps,
                ),
                switch("Clock", value.show_date_time_status, Edit::Clock),
                dependent("Show date", value.show_date_in_status, Edit::Date),
                dependent("24-hour time", value.use_24_hour_time, Edit::Use24HourTime),
            ],
        ),
        super::workspace::section(
            "Media",
            [
                switch("Media controls", value.show_media_controls, Edit::ShowMedia),
                position("Media position", value.media_zone, Edit::MediaPosition),
                dependent(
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
    if mode != lotus_settings_protocol::DesktopMode::Standalone {
        rows.extend([
            switch("Enable search", value.search_enabled, Edit::Enabled),
            dependent(
                "Open search with the Windows key",
                value.search_open_with_windows_key,
                Edit::WindowsKey,
            ),
        ]);
    }
    rows.push(integer(
        "Result limit",
        value.search_result_limit,
        SearchOptions::RESULT_LIMIT,
        "",
        Edit::ResultLimit,
    ));
    super::workspace::rows(rows)
}

fn switch<M: Clone + 'static>(
    label: &str,
    value: bool,
    on_toggle: fn(bool) -> M,
) -> Element<'static, M> {
    lotus_framework_ui::ui::switch(label, value, on_toggle(!value)).view()
}

fn dependent<M: Clone + 'static>(
    label: &str,
    value: bool,
    on_toggle: fn(bool) -> M,
) -> Element<'static, M> {
    iced::widget::container(switch(label, value, on_toggle))
        .padding(iced::Padding::ZERO.left(16))
        .width(iced::Fill)
        .into()
}

fn position<M: Clone + 'static>(
    label: &str,
    value: DockZone,
    on_select: fn(DockZone) -> M,
) -> Element<'static, M> {
    super::workspace::line(
        label,
        fields::choice(&DockZone::ALL, Some(value), on_select),
    )
}

fn dimension<M: Clone + 'static>(
    label: &str,
    value: u32,
    bounds: (u32, u32),
    on_change: fn(u32) -> M,
) -> Element<'static, M> {
    integer(label, value, bounds, " DIP", on_change)
}

fn integer<M: Clone + 'static>(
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
    super::workspace::range(label, slider, format!("{value}{unit}"))
}
