//! Shared interface glyphs, including Lucide, Phosphor and Tabler assets.

use iced::widget::svg;
use iced::{Color, Element, Theme};

use crate::theme;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icon {
    Svg(&'static [u8]),
    Add,
    Palette,
    Database,
    Info,
    Dimming,
    Gem,
    Pickaxe,
    Shell,
    TreePine,
    Carrot,
    Apple,
    Droplet,
    Bell,
    BellFilled,
    BellOff,
    BookOpen,
    Cat,
    Check,
    ChevronDown,
    ChevronRight,
    Clock,
    Coin,
    Crystal,
    Layers,
    PriceTag,
    Wallet,
    Refresh,
    Close,
    Edit,
    ExternalLink,
    Flame,
    Fit,
    Import,
    Monitor,
    Wrench,
    Heart,
    HeartFilled,
    Location,
    Minimize,
    Options,
    Overlay,
    Phosphor(Phosphor),
    Tabler(Tabler),
    Profile,
    Return,
    Search,
    Sidebar,
    Settings,
    ShoppingBag,
    Sprout,
    Trophy,
    Update,
    Warning,
}

pub const PHOSPHOR_LICENSE: &str = include_str!("../assets/phosphor/LICENSE");

pub const TABLER_LICENSE: &str = include_str!("../assets/tabler/LICENSE");

/// Tabler Outline symbols with an even 1.5-unit stroke at 24 units.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tabler {
    Map,
    CalendarEvent,
    Book,
    Stack,
    User,
    PictureInPicture,
    Settings,
}

impl From<Tabler> for Icon {
    fn from(icon: Tabler) -> Self {
        Self::Tabler(icon)
    }
}

/// Bundled Phosphor Regular glyphs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phosphor {
    BookOpen,
    FlowerLotus,
    CalendarCheck,
    CardsThree,
    GearSix,
    MapTrifold,
    PictureInPicture,
    User,
}

impl From<Phosphor> for Icon {
    fn from(icon: Phosphor) -> Self {
        Self::Phosphor(icon)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GlyphSize {
    Small,
    #[default]
    Standard,
    Large,
}

impl GlyphSize {
    pub(crate) const fn dips(self) -> f32 {
        match self {
            Self::Small => 14.0,
            Self::Standard => 16.0,
            Self::Large => 20.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GlyphTone {
    #[default]
    Text,
    Muted,
    Accent,
    Success,
    Attention,
}

impl GlyphTone {
    /// Resolve a semantic tone for custom drawing alongside framework glyphs.
    pub fn color(self, theme: &Theme) -> Color {
        let palette = theme.palette();
        match self {
            Self::Text => palette.text,
            Self::Muted if !theme.extended_palette().is_dark => {
                palette.text.scale_alpha(0.82)
            }
            Self::Muted => theme::MUTED_TEXT,
            Self::Accent => palette.primary,
            Self::Success => palette.success,
            Self::Attention => palette.warning,
        }
    }
}

type IconSource = fn(Icon) -> Option<&'static [u8]>;
static SOURCE: std::sync::OnceLock<IconSource> = std::sync::OnceLock::new();

/// Install the application's icon family before constructing any views.
pub fn set_icon_source(source: IconSource) {
    let _ = SOURCE.set(source);
}

impl Icon {
    pub fn glyph<'a, M: 'a>(self) -> Element<'a, M> {
        self.glyph_with(GlyphSize::Standard, GlyphTone::Text)
    }

    /// Display a glyph at one of the framework sizes using a semantic tint.
    pub fn glyph_with<'a, M: 'a>(self, size: GlyphSize, tone: GlyphTone) -> Element<'a, M> {
        self.styled(size, tone, true).into()
    }

    pub(crate) fn styled<'a>(
        self,
        size: GlyphSize,
        tone: GlyphTone,
        enabled: bool,
    ) -> svg::Svg<'a> {
        if enabled {
            self.tinted(size.dips(), move |theme| tone.color(theme))
        } else {
            self.disabled(size.dips())
        }
    }

    pub(crate) fn disabled<'a>(self, size: f32) -> svg::Svg<'a> {
        // SVG tint alpha is ignored by some renderers. Fade the image itself.
        self.view(size).opacity(crate::theme::DISABLED_INK)
    }

    pub(crate) fn view<'a>(self, size: f32) -> svg::Svg<'a> {
        self.tinted(size, |theme| theme.palette().text)
    }

    pub(crate) fn tinted<'a>(
        self,
        size: f32,
        color: impl Fn(&Theme) -> Color + 'a,
    ) -> svg::Svg<'a> {
        svg(self.handle())
            .width(size)
            .height(size)
            .style(move |theme, _| svg::Style {
                color: Some(color(theme)),
            })
    }

    /// Reuse a library glyph in a native brand or illustration slot.
    pub fn handle(self) -> svg::Handle {
        svg::Handle::from_memory(
            SOURCE
                .get()
                .and_then(|source| source(self))
                .unwrap_or_else(|| self.bytes()),
        )
    }

    // Optical corrections live in SVG viewBoxes. Keep the declared slot fixed
    // across sizes and states, including the outline and filled variants.
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Svg(bytes) => bytes,
            Self::Palette => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><path d="M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1.5-3.4 2 2 0 0 1 1.5-3.4h2a3 3 0 0 0 3-3C21 6.8 17 3 12 3Z"/><path stroke-width="3" d="M7.5 12h.01M10 8h.01M15 8h.01"/></svg>"#,
            Self::Database => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><ellipse cx="12" cy="5.5" rx="8" ry="3"/><path d="M4 5.5v13c0 4 16 4 16 0v-13M4 12c0 4 16 4 16 0"/></svg>"#,
            Self::Info => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><circle cx="12" cy="12" r="9"/><path d="M12 16v-5m0-3.5h.01"/></svg>"#,
            Self::Dimming => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><circle cx="12" cy="12" r="9"/><path d="M12 3a9 9 0 0 0 0 18Z" fill="black"/></svg>"#,
            Self::Gem => include_bytes!("../assets/lucide/gem.svg"),
            Self::Pickaxe => include_bytes!("../assets/lucide/pickaxe.svg"),
            Self::Shell => include_bytes!("../assets/lucide/shell.svg"),
            Self::TreePine => include_bytes!("../assets/lucide/tree-pine.svg"),
            Self::Carrot => include_bytes!("../assets/lucide/carrot.svg"),
            Self::Apple => include_bytes!("../assets/lucide/apple.svg"),
            Self::Droplet => include_bytes!("../assets/lucide/droplet.svg"),
            Self::Add => include_bytes!("../assets/lucide/plus.svg"),
            Self::Monitor => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round"><rect x="2" y="4" width="20" height="13" rx="2"/><path d="M12 17v4m-4 0h8"/></svg>"#,
            Self::Wrench => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"><path d="M21 6a6 6 0 0 1-7.8 7.6l-7 7a2 2 0 0 1-2.8-2.8l7-7A6 6 0 0 1 18 3l-4 4 3 3z"/></svg>"#,
            Self::Import => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 1.5 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m-5-5 5 5 5-5M4 15v4q0 2 2 2h12q2 0 2-2v-4"/></svg>"#,
            Self::Fit => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M8 4H5Q4 4 4 5V8M16 4H19Q20 4 20 5V8M20 16V19Q20 20 19 20H16M8 20H5Q4 20 4 19V16"/><circle cx="12" cy="12" r="2"/></svg>"#,
            Self::Bell => include_bytes!("../assets/lucide/bell.svg"),
            Self::BellFilled => include_bytes!("../assets/lucide/bell-filled.svg"),
            Self::BellOff => include_bytes!("../assets/lucide/bell-off.svg"),
            Self::BookOpen => include_bytes!("../assets/book-open.svg"),
            Self::Cat => include_bytes!("../assets/lucide/cat.svg"),
            Self::Check => include_bytes!("../assets/lucide/check.svg"),
            Self::ChevronDown => include_bytes!("../assets/lucide/chevron-down.svg"),
            Self::ChevronRight => include_bytes!("../assets/lucide/chevron-right.svg"),
            Self::Coin => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8"><circle cx="12" cy="12" r="10"/><path fill="black" stroke="none" d="M12 5 17 12 12 19 7 12Z"/></svg>"#,
            Self::Refresh => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8"><path d="M20 10a8.2 8.2 0 1 0-.5 6M20 4v6h-6"/></svg>"#,
            Self::Clock => include_bytes!("../assets/lucide/clock.svg"),
            Self::Crystal => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.25" stroke-linejoin="round"><path d="M8 1.25 13 5v6L8 14.75 3 11V5Z"/><path d="m3 5 5 2.5L13 5M8 7.5v7.25M8 1.25 6 6.5"/></svg>"#,
            Self::Layers => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="black" stroke-width="1.35" stroke-linejoin="round" stroke-linecap="round"><path d="m1.75 5 6.25-3.25L14.25 5 8 8.25Z" fill="black" fill-opacity=".2"/><path d="M1.75 8 8 11.25 14.25 8M1.75 11 8 14.25 14.25 11"/></svg>"#,
            Self::PriceTag => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-0.25 -0.25 16 16" fill="none" stroke="black" stroke-width="1.35" stroke-linejoin="round"><path d="M2 3.25A1.25 1.25 0 0 1 3.25 2h4.1a1.5 1.5 0 0 1 1.06.44l5.25 5.25a1.5 1.5 0 0 1 0 2.12l-3.85 3.85a1.5 1.5 0 0 1-2.12 0L2.44 8.41A1.5 1.5 0 0 1 2 7.35Z"/><circle cx="5.25" cy="5.25" r="1.1" fill="black" stroke="none"/></svg>"#,
            Self::Wallet => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -0.5 16 16" fill="none" stroke="black" stroke-width="1.35" stroke-linejoin="round"><path d="M1.75 5V4a1.5 1.5 0 0 1 1.3-1.5l8-1a1 1 0 0 1 1.2 1v2M2 4.5h10.75a1.5 1.5 0 0 1 1.5 1.5v6a1.5 1.5 0 0 1-1.5 1.5h-9.5a1.5 1.5 0 0 1-1.5-1.5V4.5Z"/><path d="M14 7.5h-2.75a1.5 1.5 0 0 0 0 3H14" fill="black" fill-opacity=".2"/></svg>"#,
            Self::Close => include_bytes!("../assets/lucide/x.svg"),
            Self::Edit => include_bytes!("../assets/lucide/pencil.svg"),
            Self::ExternalLink => include_bytes!("../assets/lucide/arrow-up-right.svg"),
            Self::Flame => include_bytes!("../assets/lucide/flame.svg"),
            Self::Heart => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -0.75 24 24" fill="none" stroke="black" stroke-width="2" stroke-linejoin="round"><path d="M12 21 3.8 13C-2 6.8 6.2 -1 12 6 17.8 -1 26 6.8 20.2 13Z"/></svg>"#,
            Self::HeartFilled => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -0.75 24 24" stroke="black" stroke-width="2" stroke-linejoin="round"><path d="M12 21 3.8 13C-2 6.8 6.2 -1 12 6 17.8 -1 26 6.8 20.2 13Z"/></svg>"#,
            Self::Location => include_bytes!("../assets/lucide/map-pin.svg"),
            Self::Minimize => include_bytes!("../assets/lucide/minus.svg"),
            Self::Options => include_bytes!("../assets/lucide/sliders-horizontal.svg"),
            Self::Overlay => include_bytes!("../assets/lucide/picture-in-picture-2.svg"),
            Self::Tabler(icon) => match icon {
                Tabler::Map => include_bytes!("../assets/tabler/map.svg"),
                Tabler::CalendarEvent => include_bytes!("../assets/tabler/calendar-event.svg"),
                Tabler::Book => include_bytes!("../assets/tabler/book.svg"),
                Tabler::Stack => include_bytes!("../assets/tabler/stack-2.svg"),
                Tabler::User => include_bytes!("../assets/tabler/user.svg"),
                Tabler::PictureInPicture => include_bytes!("../assets/tabler/picture-in-picture.svg"),
                Tabler::Settings => include_bytes!("../assets/tabler/settings.svg"),
            },
            Self::Phosphor(icon) => match icon {
                Phosphor::BookOpen => include_bytes!("../assets/phosphor/book-open.svg"),
                Phosphor::FlowerLotus => include_bytes!("../assets/phosphor/flower-lotus.svg"),
                Phosphor::CalendarCheck => {
                    include_bytes!("../assets/phosphor/calendar-check.svg")
                }
                Phosphor::CardsThree => {
                    include_bytes!("../assets/phosphor/cards-three.svg")
                }
                Phosphor::GearSix => include_bytes!("../assets/phosphor/gear-six.svg"),
                Phosphor::MapTrifold => {
                    include_bytes!("../assets/phosphor/map-trifold.svg")
                }
                Phosphor::PictureInPicture => {
                    include_bytes!("../assets/phosphor/picture-in-picture.svg")
                }
                Phosphor::User => include_bytes!("../assets/phosphor/user.svg"),
            },
            Self::Profile => include_bytes!("../assets/lucide/user-round.svg"),
            Self::Return => include_bytes!("../assets/lucide/corner-down-left.svg"),
            Self::Sidebar => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M10 4v16"/></svg>"#,
            Self::Search => include_bytes!("../assets/lucide/search.svg"),
            Self::Settings => include_bytes!("../assets/lucide/settings.svg"),
            Self::ShoppingBag => include_bytes!("../assets/lucide/shopping-bag.svg"),
            Self::Sprout => include_bytes!("../assets/lucide/sprout.svg"),
            Self::Trophy => include_bytes!("../assets/lucide/trophy.svg"),
            Self::Update => include_bytes!("../assets/lucide/circle-arrow-up.svg"),
            Self::Warning => include_bytes!("../assets/lucide/triangle-alert.svg"),
        }
    }
}
