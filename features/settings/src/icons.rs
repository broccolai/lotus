use lotus_framework_ui::icons::{Icon, Phosphor, Tabler};

macro_rules! solid {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../presentation/assets/iconaut/",
            $name,
            ".svg"
        ))
    };
}

pub const WINDOWS: Icon = Icon::Svg(solid!("windows"));
pub const VOLUME: Icon = Icon::Svg(solid!("volume"));
pub const NETWORK: Icon = Icon::Svg(solid!("wifi"));
pub const TRAY: Icon = Icon::Svg(solid!("layout-grid"));
pub const MEDIA: Icon = Icon::Svg(solid!("music"));

pub fn source(icon: Icon) -> Option<&'static [u8]> {
    Some(match icon {
        Icon::Add => solid!("plus"),
        Icon::Palette => solid!("palette"),
        Icon::Database => solid!("database"),
        Icon::Info => solid!("info-circle"),
        Icon::Dimming => solid!("contrast"),
        Icon::Bell => solid!("bell"),
        Icon::BookOpen => solid!("book-open"),
        Icon::Check => solid!("check"),
        Icon::ChevronDown => solid!("chevron-down"),
        Icon::ChevronRight => solid!("chevron-right"),
        Icon::Clock => solid!("clock"),
        Icon::Layers => solid!("layers"),
        Icon::Refresh => solid!("refresh"),
        Icon::Close => solid!("close"),
        Icon::Edit => solid!("edit"),
        Icon::ExternalLink => solid!("external-link"),
        Icon::Fit => solid!("expand"),
        Icon::Import => solid!("download"),
        Icon::Monitor => solid!("desktop"),
        Icon::Wrench => solid!("wrench"),
        Icon::Heart | Icon::HeartFilled => solid!("heart"),
        Icon::Location => solid!("map-pin"),
        Icon::Minimize => solid!("minus"),
        Icon::Options => solid!("sliders"),
        Icon::Overlay => solid!("picture-in-picture"),
        Icon::Profile => solid!("user"),
        Icon::Return => solid!("arrow-left"),
        Icon::Search => solid!("search"),
        Icon::Sidebar => solid!("sidebar"),
        Icon::Settings => solid!("settings"),
        Icon::Shell => solid!("shell"),
        Icon::Update => solid!("arrow-down-to-line"),
        Icon::Warning => solid!("triangle-alert"),
        Icon::Tabler(Tabler::CalendarEvent) => solid!("calendar"),
        Icon::Phosphor(Phosphor::FlowerLotus) => solid!("flower"),
        _ => return None,
    })
}
