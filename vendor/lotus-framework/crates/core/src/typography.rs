//! Bundled desktop typography shared by Iced and native hosts.

pub const FAMILY: &str = "Instrument Sans";
pub const FONT_LICENSE: &str = include_str!("../assets/fonts/InstrumentSans-OFL.txt");

/// Derived from Instrument Sans by scripts/tabular.py under the same OFL.
pub const FIGURE_FAMILY: &str = "Lotus Figures";

/// Register the text and tabular faces together before layout.
pub const fn font_faces() -> &'static [&'static [u8]] {
    &[
        include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf"),
        include_bytes!("../assets/fonts/InstrumentSans-SemiBold.ttf"),
        include_bytes!("../assets/fonts/InstrumentSans-Bold.ttf"),
        include_bytes!("../assets/fonts/LotusFigures-Regular.ttf"),
        include_bytes!("../assets/fonts/LotusFigures-SemiBold.ttf"),
    ]
}
