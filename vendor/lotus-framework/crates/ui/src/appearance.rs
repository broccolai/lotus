//! Shared Appearance page and color picker.

mod color_picker;
mod percentage;
mod theme_editor;

pub use color_picker::ColorPosition;
use iced::widget::{Space, column, container, responsive, row, tooltip};
use iced::{Center, Element, Fill};
use lotus_framework_core::theme::metrics::UNIT;
pub use percentage::{Percentage, PercentageDraft, PercentageEvent, percentage};
pub use theme_editor::{ThemeEdit, ThemeEditor};

use crate::fields::{self, EntryKind, EntryWidth};
use crate::icons::Icon;
use crate::popup::{self, Panel};
use crate::theme::{self, CustomTheme, Palette, Preferences, Preset, Rgb};
pub use crate::theme::{ThemeChoice, ThemeSelection};
use crate::{controls, layout, settings, surfaces};

pub const PRESETS: [Preset; 4] = [
    Preset::Smoked,
    Preset::GraphiteRose,
    Preset::Slate,
    Preset::Charcoal,
];
const COLORS: [ThemeColor; 2] = [ThemeColor::Background, ThemeColor::Accent];
const ACCENTS: [Rgb; 4] = [
    Rgb::from_hex(0x00f5_a5a5),
    Rgb::from_hex(0x00a2_bfe4),
    Rgb::from_hex(0x00c5_b5e5),
    Rgb::from_hex(0x00e6_b89c),
];

pub struct ColorDraft {
    text: String,
    position: ColorPosition,
}

pub type AccentDraft = ColorDraft;

impl ColorDraft {
    pub fn new(color: Rgb) -> Self {
        Self {
            text: hex(color),
            position: ColorPosition::from_rgb(color, 0.0),
        }
    }

    pub fn set_hex(&mut self, text: String) {
        self.text = text;
        if let Some(color) = self.color() {
            self.position = ColorPosition::from_rgb(color, self.position.hue);
        }
    }

    pub fn set_position(&mut self, position: ColorPosition) {
        self.position = position;
        self.text = hex(position.rgb());
    }

    pub fn resolved_color(&self, role: ColorUse) -> Option<Rgb> {
        let color = self.color()?;
        Some(match role {
            ColorUse::Accent => theme::readable_accent(color),
            ColorUse::Surface | ColorUse::Foreground => color,
        })
    }

    fn color(&self) -> Option<Rgb> {
        let text = self.text.trim();
        let text = text.strip_prefix('#').unwrap_or(text);
        if text.len() == 6 && text.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            u32::from_str_radix(text, 16).ok().map(Rgb::from_hex)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorUse {
    Accent,
    Surface,
    Foreground,
}

#[derive(Clone, Debug)]
pub enum ColorEvent {
    Choose(Rgb),
    Edit,
    Hex(String),
    Position(ColorPosition),
    Apply(Rgb),
    Cancel,
}

pub fn preview(mut preferences: Preferences, draft: Option<&AccentDraft>) -> Preferences {
    if let Some(accent) = draft.and_then(AccentDraft::color) {
        preferences.custom_accent = Some(accent);
    }
    preferences
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeColor {
    Background,
    Accent,
}

#[derive(Clone, Debug)]
pub enum CustomEvent {
    Select(ThemeColor),
    Hex(ThemeColor, String),
    Position(ThemeColor, ColorPosition),
    Swatch(Rgb),
    Apply,
    Cancel,
}

/// The editor owns transient input. Applications own the durable pair.
pub struct ThemeDraft {
    background: ColorDraft,
    accent: ColorDraft,
    active: ThemeColor,
    preview: CustomTheme,
}

impl ThemeDraft {
    pub fn new(seed: Palette) -> Self {
        Self {
            background: ColorDraft::new(seed.background),
            accent: ColorDraft::new(seed.accent),
            active: ThemeColor::Background,
            preview: CustomTheme::new(seed.background, seed.accent),
        }
    }

    pub fn edit(&mut self, event: CustomEvent) {
        match event {
            CustomEvent::Select(color) => self.active = color,
            CustomEvent::Hex(color, text) => self.field_mut(color).set_hex(text),
            CustomEvent::Position(color, position) => {
                self.field_mut(color).set_position(position);
            }
            CustomEvent::Swatch(color) => self.accent = ColorDraft::new(color),
            CustomEvent::Apply | CustomEvent::Cancel => return,
        }
        self.preview =
            CustomTheme::new(self.background.position.rgb(), self.accent.position.rgb());
    }

    /// Keep the last valid color visible while its hex field is incomplete.
    pub const fn preview(&self) -> CustomTheme {
        self.preview
    }

    /// A valid pair is required before applying.
    pub fn resolved(&self) -> Option<CustomTheme> {
        self.background.color()?;
        self.accent.color()?;
        Some(self.preview)
    }

    fn field(&self, color: ThemeColor) -> &ColorDraft {
        match color {
            ThemeColor::Background => &self.background,
            ThemeColor::Accent => &self.accent,
        }
    }

    fn field_mut(&mut self, color: ThemeColor) -> &mut ColorDraft {
        match color {
            ThemeColor::Background => &mut self.background,
            ThemeColor::Accent => &mut self.accent,
        }
    }
}

pub struct View<'a> {
    pub presets: &'static [Preset],
    pub theme: ThemeChoice,
    pub custom: Option<CustomTheme>,
    pub editor: ColorPopover,
    pub window: Option<Window<'a>>,
    pub overlay: Option<Percentage<'a>>,
}

impl View<'_> {
    /// A theme page with a standard editor. Apps add their optional settings.
    pub fn new(themes: ThemeSelection, editor: &ThemeEditor, anchor: &'static str) -> Self {
        Self {
            presets: &PRESETS,
            theme: themes.choice(),
            custom: editor.preview().or(themes.saved_custom()),
            editor: editor.popover(anchor),
            window: None,
            overlay: None,
        }
    }
}

/// Anchor a custom color editor in the application's existing popup host.
#[derive(Clone, Copy)]
pub struct ColorPopover {
    pub anchor: &'static str,
    pub open: bool,
}

pub struct Window<'a> {
    pub material: Material,
    pub translucency_available: bool,
    pub opacity: Percentage<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Material {
    Translucent,
    Solid,
}

impl std::fmt::Display for Material {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Translucent => "Translucent",
            Self::Solid => "Solid",
        })
    }
}

/// Use the standard material choices wherever a surface supports translucency.
pub fn material_choice<'a, M: Clone + 'a>(
    material: Material,
    on_change: impl Fn(Material) -> M + 'a,
) -> Element<'a, M> {
    fields::choice(
        &[Material::Translucent, Material::Solid],
        Some(material),
        on_change,
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Surface {
    Window,
    Overlay,
}

#[derive(Clone, Debug)]
pub enum Event {
    Theme(ThemeChoice),
    EditCustom,
    Custom(CustomEvent),
    Material(Material),
    Opacity(Surface, f32),
    OpacityText(Surface, String),
    CommitOpacity(Surface),
    CancelOpacity(Surface),
    RestoreDefaults,
}

/// Standard Appearance page with preset cards, a custom theme editor and optional behavior rows.
pub fn view<M: Clone + 'static>(
    view: View<'_>,
    map: impl Fn(Event) -> M + Copy + 'static,
    behavior: impl IntoIterator<Item = Element<'static, M>>,
) -> Element<'static, M> {
    let restore = controls::link("Restore defaults", Some(map(Event::RestoreDefaults)));
    let heading = crate::workspace::heading("Theme", None, Some(restore));
    let gallery = palette(view.presets, view.theme, view.custom, view.editor).map(map);
    let mut groups = vec![column![heading, gallery].spacing(theme::GAP).into()];
    if view.window.is_some() || view.overlay.is_some() {
        groups.push(settings::preference_group(
            backgrounds(view.window, view.overlay)
                .into_iter()
                .map(|row| row.map(map)),
        ));
    }
    let mut behavior = behavior.into_iter().peekable();
    if behavior.peek().is_some() {
        groups.push(settings::preference_group(behavior));
    }
    settings::preferences(groups)
}

fn palette(
    presets: &[Preset],
    selected: ThemeChoice,
    custom: Option<CustomTheme>,
    editor: ColorPopover,
) -> Element<'static, Event> {
    let cards = presets.iter().copied().map(|preset| {
        let choice = ThemeChoice::Stock(preset);
        ThemeCard {
            label: preset.name(),
            palette: preset.palette(),
            selected: selected == choice,
            select: Event::Theme(choice),
        }
    });
    let seed = match selected {
        ThemeChoice::Stock(preset) => preset.palette(),
        ThemeChoice::Custom => Preset::GraphiteRose.palette(),
    };
    theme_card_grid(
        cards,
        CustomThemeCard {
            palette: custom.map_or(seed, CustomTheme::palette),
            selected: selected == ThemeChoice::Custom,
            editor,
            select: custom.map(|_| Event::Theme(ThemeChoice::Custom)),
            edit: Event::EditCustom,
        },
    )
}

#[derive(Clone)]
pub struct ThemeCard<M> {
    pub label: &'static str,
    pub palette: Palette,
    pub selected: bool,
    pub select: M,
}

#[derive(Clone)]
pub struct CustomThemeCard<M> {
    pub palette: Palette,
    pub selected: bool,
    pub editor: ColorPopover,
    /// When there is no saved custom choice, pressing the card opens its editor.
    pub select: Option<M>,
    pub edit: M,
}

/// Three presets and a persistent Custom card with a separately focusable pencil.
pub fn theme_cards<M: Clone + 'static>(
    presets: [ThemeCard<M>; 3],
    custom: CustomThemeCard<M>,
) -> Element<'static, M> {
    theme_card_grid(presets, custom)
}

fn theme_card_grid<M: Clone + 'static>(
    presets: impl IntoIterator<Item = ThemeCard<M>>,
    custom: CustomThemeCard<M>,
) -> Element<'static, M> {
    let presets: Vec<_> = presets.into_iter().collect();
    responsive(move |space| {
        let columns = if space.width < 340.0 {
            2
        } else if space.width < 460.0 {
            3
        } else if space.width < 580.0 {
            4
        } else {
            5
        }
        .min(presets.len() + 1);
        let mut cards = theme_card_elements(presets.clone(), custom.clone()).into_iter();
        let mut grid = column![].spacing(UNIT);
        while cards.len() > 0 {
            let occupied = cards.len().min(columns);
            let empty = (occupied..columns).map(|_| Space::new().width(Fill).into());
            let line = row(cards.by_ref().take(occupied).chain(empty)).spacing(UNIT);
            grid = grid.push(line);
        }
        grid.width(Fill).into()
    })
    .height(iced::Shrink)
    .into()
}

fn theme_card_elements<M: Clone + 'static>(
    presets: Vec<ThemeCard<M>>,
    custom: CustomThemeCard<M>,
) -> Vec<Element<'static, M>> {
    let mut cards: Vec<_> = presets
        .into_iter()
        .map(|preset| {
            settings::palette_choice(
                preset.label,
                preset.palette,
                preset.selected && !custom.editor.open,
                Some(preset.select),
            )
        })
        .collect();
    let pencil = surfaces::help(
        settings::palette_edit(custom.edit.clone()),
        "Edit custom theme",
        tooltip::Position::Top,
    );
    let card = settings::palette_choice_with_action(
        "Custom",
        custom.palette,
        custom.selected || custom.editor.open,
        Some(custom.select.unwrap_or_else(|| custom.edit.clone())),
        Some(popup::trigger_control(
            custom.editor.anchor,
            pencil,
            custom.edit,
        )),
    );
    cards.push(card);
    cards
}

/// Preset swatches followed by the trigger for the standard color picker.
pub fn color_choices(
    choices: impl IntoIterator<Item = (Rgb, String)>,
    selected: Rgb,
    popover: ColorPopover,
) -> Element<'static, ColorEvent> {
    let mut has_selected_swatch = false;
    let mut swatches: Vec<_> = choices
        .into_iter()
        .map(|(color, label)| {
            has_selected_swatch |= color == selected;
            surfaces::help(
                settings::swatch(color, color == selected, Some(ColorEvent::Choose(color))),
                label,
                tooltip::Position::Top,
            )
        })
        .collect();
    let button = if has_selected_swatch {
        controls::disclosure_button("Custom color", popover.open)
    } else {
        let content =
            layout::actions([settings::color_chip(selected), theme::body("Custom").into()]);
        controls::disclosure_content(content, true)
    };
    swatches.push(popup::trigger_control(
        popover.anchor,
        button.on_press(ColorEvent::Edit),
        ColorEvent::Edit,
    ));
    row(swatches)
        .align_y(Center)
        .spacing(theme::GAP)
        .wrap()
        .vertical_spacing(theme::GAP)
        .into()
}

fn custom_panel<M: Clone + 'static>(
    anchor: &'static str,
    draft: &ThemeDraft,
    map: impl Fn(CustomEvent) -> M + 'static,
) -> Panel<'static, M> {
    use surfaces::{Alignment, PanelWidth};

    let active = draft.active;
    let field = draft.field(active);
    let tabs = crate::ui::menu_segments(COLORS.map(|color| {
        let label = match color {
            ThemeColor::Background => "Background color",
            ThemeColor::Accent => "Accent color",
        };
        controls::Segment::new(label, active == color, Some(CustomEvent::Select(color)))
    }));
    let fields = picker_fields(
        field,
        move |value| CustomEvent::Hex(active, value),
        move |position| CustomEvent::Position(active, position),
    );
    let mut editor = column![tabs, fields].spacing(theme::GAP);
    if active == ThemeColor::Accent {
        editor = editor.push(layout::actions(ACCENTS.map(|color| {
            surfaces::help(
                settings::swatch(
                    color,
                    field.color() == Some(color),
                    Some(CustomEvent::Swatch(color)),
                ),
                hex(color),
                tooltip::Position::Top,
            )
        })));
    }
    if field.color().is_none() {
        editor = editor.push(theme::caption("Use six hexadecimal digits"));
    } else if draft.resolved().is_none() {
        editor = editor.push(theme::caption("Complete both hex colors to apply"));
    } else {
        let palette = draft.preview().palette();
        let applied = match active {
            ThemeColor::Background => palette.background,
            ThemeColor::Accent => palette.accent,
        };
        if field.color() != Some(applied) {
            editor = editor.push(theme::caption(format!(
                "Adjusted to {} for contrast",
                hex(applied)
            )));
        }
    }
    let footer = editor_actions(
        "Apply",
        CustomEvent::Cancel,
        draft.resolved().map(|_| CustomEvent::Apply),
    );
    let content: Element<'static, CustomEvent> = editor.push(footer).into();
    Panel::popover(
        anchor,
        PanelWidth::Editor,
        Alignment::Leading,
        content.map(map),
    )
}

/// Display the standard picker using the validation rule for the color's role.
pub fn color_panel<M: Clone + 'static>(
    anchor: &'static str,
    draft: &ColorDraft,
    role: ColorUse,
    map: impl Fn(ColorEvent) -> M + 'static,
) -> Panel<'static, M> {
    use surfaces::{Alignment, PanelWidth};

    let resolved = draft.resolved_color(role);
    let mut editor = picker_fields(draft, ColorEvent::Hex, ColorEvent::Position);
    if resolved.is_none() {
        editor = editor.push(theme::caption("Use six hexadecimal digits"));
    } else if resolved != draft.color() {
        editor = editor.push(theme::caption("Adjusted for readable contrast"));
    }
    let footer = editor_actions(
        "Use color",
        ColorEvent::Cancel,
        resolved.map(ColorEvent::Apply),
    );
    let editor: Element<'static, ColorEvent> = editor.push(footer).into();
    Panel::popover(
        anchor,
        PanelWidth::Standard,
        Alignment::Leading,
        editor.map(map),
    )
}

fn picker_fields<M: Clone + 'static>(
    draft: &ColorDraft,
    on_hex: impl Fn(String) -> M + 'static,
    on_position: impl Fn(ColorPosition) -> M + Copy + 'static,
) -> iced::widget::Column<'static, M> {
    let position = draft.position;
    let hex = fields::Input::new(EntryKind::Text, "#RRGGBB", &draft.text)
        .width(EntryWidth::Compact)
        .on_edit(on_hex)
        .view();
    let field = |label, control| {
        layout::actions([container(theme::body(label)).width(40).into(), control])
    };
    column![
        color_picker::plane(position).map(on_position),
        field("Hue", color_picker::hue(position).map(on_position)),
        field("Hex", hex),
    ]
    .spacing(theme::GAP)
}

fn editor_actions<M: Clone + 'static>(
    label: &str,
    cancel: M,
    apply: Option<M>,
) -> Element<'static, M> {
    container(layout::actions([
        controls::Button::new("Cancel", cancel).view(),
        controls::Button::new(label, apply).primary().view(),
    ]))
    .width(Fill)
    .align_x(iced::Right)
    .into()
}

fn backgrounds(
    window: Option<Window<'_>>,
    overlay: Option<Percentage<'_>>,
) -> Vec<Element<'static, Event>> {
    let mut rows = Vec::new();
    if let Some(window) = window {
        let enabled =
            window.translucency_available && window.material == Material::Translucent;
        let choice = settings::paired_choice(
            [
                (Material::Translucent, "Translucent"),
                (Material::Solid, "Solid"),
            ],
            window.material,
            Event::Material,
        );
        rows.push(settings::flexible_row(
            Icon::Layers,
            "Material",
            144,
            choice,
        ));
        rows.push(opacity_row(Surface::Window, window.opacity, enabled));
        if !window.translucency_available {
            rows.push(
                container(theme::caption("Translucency is unavailable"))
                    .padding(
                        iced::Padding::ZERO.left(
                            theme::GAP * 2.0 + crate::icons::GlyphSize::Standard.dips(),
                        ),
                    )
                    .into(),
            );
        }
    }
    if let Some(overlay) = overlay {
        rows.push(opacity_row(Surface::Overlay, overlay, true));
    }
    rows
}

fn opacity_row(
    surface: Surface,
    opacity: Percentage<'_>,
    enabled: bool,
) -> Element<'static, Event> {
    let (label, id) = match surface {
        Surface::Window => ("Window opacity", "appearance-window-opacity"),
        Surface::Overlay => ("Overlay opacity", "appearance-overlay-opacity"),
    };
    let controls = percentage(id, opacity, enabled).map(move |event| match event {
        PercentageEvent::Change(value) => Event::Opacity(surface, value),
        PercentageEvent::Edit(text) => Event::OpacityText(surface, text),
        PercentageEvent::Commit => Event::CommitOpacity(surface),
        PercentageEvent::Cancel => Event::CancelOpacity(surface),
    });
    let icon = match surface {
        Surface::Window => Icon::Sidebar,
        Surface::Overlay => Icon::Overlay,
    };
    settings::flexible_row(icon, label, 144, controls)
}

fn hex(Rgb(red, green, blue): Rgb) -> String {
    format!("#{red:02X}{green:02X}{blue:02X}")
}
