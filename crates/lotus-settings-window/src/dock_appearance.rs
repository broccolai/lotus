use std::sync::OnceLock;

use iced::advanced::graphics::text::font_system;
use iced::widget::{button, container, row, text};
use iced::{Center, Element, Fill, Font, Task, Theme};
use lotus_framework_ui::appearance::{
    self, ColorDraft, ColorEvent, ColorUse, Event, Material, PercentageDraft,
    PercentageEvent, ThemeChoice, ThemeEditor, ThemeSelection,
};
use lotus_framework_ui::icons::Icon;
use lotus_framework_ui::theme::{self, CustomTheme, Preset, Rgb};
use lotus_framework_ui::{fields, picker, popup, settings, surfaces};
use lotus_settings_protocol::{Appearance, Color, InterfaceFont};

const FONT_TRIGGER: &str = "dock-interface-font";
const OPACITY_MIN: f32 = 8.0;
const OPACITY_MAX: f32 = 95.0;
const RADIUS_MAX: u16 = 48;
const THEME_TRIGGER: &str = "dock-custom-theme";
const FOREGROUNDS: [(u32, &str); 2] = [(0xf7_f8fb, "Light"), (0x1d_2026, "Dark")];

#[derive(Clone, Debug)]
pub enum Edit {
    Foreground(ColorEvent),
    Appearance(Event),
    Radius(f32),
    RadiusInput(String),
    OpenFont,
    CloseEditor,
    Font(picker::Event<&'static str>),
}

pub struct Draft {
    pub value: Appearance,
    color: Option<ColorDraft>,
    selection: ThemeSelection,
    editor: ThemeEditor,
    font: Option<picker::State<&'static str>>,
    opacity: PercentageDraft<()>,
    radius_input: Option<String>,
}

impl Draft {
    pub fn new(value: Appearance) -> Self {
        Self {
            selection: selection(&value),
            editor: ThemeEditor::default(),
            value,
            color: None,
            font: None,
            opacity: PercentageDraft::new(),
            radius_input: None,
        }
    }

    pub const fn editing_color(&self) -> bool {
        self.color.is_some() || self.editor.is_open()
    }

    pub fn close_editors(&mut self) {
        self.editor.dismiss();
        self.color = None;
        self.font = None;
        self.radius_input = None;
        self.opacity.clear();
    }

    pub fn edit(&mut self, event: Edit) -> Task<Edit> {
        match event {
            Edit::Foreground(event) => self.edit_foreground(event),
            Edit::Appearance(event) => self.edit_appearance(event),
            Edit::RadiusInput(text) => {
                if text.is_empty() {
                    self.radius_input = Some(text);
                } else if text.len() <= 2
                    && let Ok(radius) = text.parse::<u16>()
                {
                    self.value.corner_radius = u32::from(radius.min(RADIUS_MAX));
                    self.radius_input = None;
                }
            }
            Edit::Radius(dips) if dips.is_finite() => {
                self.radius_input = None;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let radius = dips.round().clamp(0.0, f32::from(RADIUS_MAX)) as u32;
                self.value.corner_radius = radius;
            }
            Edit::OpenFont => {
                self.close_editors();
                let selected = font_names()
                    .iter()
                    .find(|font| font.eq_ignore_ascii_case(&self.value.font));
                self.font = Some(picker::State::new(
                    "dock-font-results",
                    selected.map(String::as_str),
                ));
            }
            Edit::CloseEditor => self.close_editors(),
            Edit::Font(event) => {
                if let Some(font) = &mut self.font {
                    let (choice, task) = font.update(event, &font_entries());
                    if let Some(picker::Selection::Choose(font)) = choice {
                        self.value.font = font.to_owned();
                        self.font = None;
                    }
                    return task.map(Edit::Font);
                }
            }
            Edit::Radius(_) => {}
        }
        Task::none()
    }

    fn edit_appearance(&mut self, event: Event) {
        let opacity = match event {
            Event::RestoreDefaults => {
                *self = Self::new(Appearance::default());
                return;
            }
            Event::Material(material) => {
                self.opacity.clear();
                self.value.acrylic = material == Material::Translucent;
                return;
            }
            Event::Opacity(_, value) => PercentageEvent::Change(value),
            Event::OpacityText(_, text) => PercentageEvent::Edit(text),
            Event::CommitOpacity(_) => PercentageEvent::Commit,
            Event::CancelOpacity(_) => PercentageEvent::Cancel,
            Event::EditCustom | Event::Custom(_) | Event::Theme(_) => {
                self.color = None;
                self.font = None;
                if let Some(next) = self.editor.edit_selection(self.selection, event)
                    && next != self.selection
                {
                    self.selection = next;
                    let palette = next.resolve(None).palette();
                    self.value.background = color(palette.background);
                    self.value.accent = color(palette.accent);
                }
                return;
            }
        };
        if let Some(percent) =
            self.opacity
                .update((), opacity, OPACITY_MIN..=OPACITY_MAX, self.value.acrylic)
        {
            self.value.opacity = f64::from(percent.round()) / 100.0;
        }
    }

    fn edit_foreground(&mut self, event: ColorEvent) {
        let next = match event {
            ColorEvent::Choose(next) => Some(next),
            ColorEvent::Edit => {
                let open = self.color.is_some();
                self.close_editors();
                if !open {
                    self.color = Some(ColorDraft::new(rgb(self.value.foreground)));
                }
                None
            }
            ColorEvent::Cancel => {
                self.color = None;
                None
            }
            ColorEvent::Hex(text) => {
                if let Some(draft) = &mut self.color {
                    draft.set_hex(text);
                }
                None
            }
            ColorEvent::Position(position) => {
                if let Some(draft) = &mut self.color {
                    draft.set_position(position);
                }
                None
            }
            ColorEvent::Apply(_) => self
                .color
                .as_ref()
                .and_then(|draft| draft.resolved_color(ColorUse::Foreground)),
        };
        if let Some(value) = next {
            self.value.foreground = color(value);
            self.color = None;
        }
    }

    pub fn accent(&self) -> Rgb {
        self.selection
            .resolve(self.editor.preview())
            .palette()
            .accent
    }

    pub fn theme(&self, material: theme::WindowMaterial, setup: bool) -> Theme {
        if setup {
            return theme::custom_appearance(
                CustomTheme::new(rgb(self.value.background), rgb(self.value.accent)),
                material,
            );
        }
        theme::framed_appearance(self.selection.resolve(self.editor.preview()), material)
    }

    pub fn view(&self, backdrop: bool) -> Element<'static, Edit> {
        let font = popup::picker_trigger(
            FONT_TRIGGER,
            self.value.font.clone(),
            self.font.is_some(),
            popup::PickerWidth::Fill,
            Edit::OpenFont,
        );
        let window = appearance::Window {
            material: if self.value.acrylic {
                Material::Translucent
            } else {
                Material::Solid
            },
            translucency_available: backdrop,
            opacity: self.opacity.view(
                (),
                opacity_percent(self.value.opacity),
                OPACITY_MIN..=OPACITY_MAX,
            ),
        };
        let view = appearance::View {
            window: Some(window),
            ..appearance::View::new(self.selection, &self.editor, THEME_TRIGGER)
        };
        appearance::view(
            view,
            Edit::Appearance,
            [
                settings::preference_line(
                    Icon::Palette,
                    "Text & icons",
                    settings::preference_control(self.foreground_choices()),
                ),
                settings::preference_line(
                    Icon::Edit,
                    "Interface font",
                    settings::preference_control(font),
                ),
                settings::preference_line(
                    Icon::Fit,
                    "Corner radius",
                    self.radius_control(),
                ),
            ],
        )
    }

    fn foreground_choices(&self) -> Element<'static, Edit> {
        let current = self
            .color
            .as_ref()
            .and_then(|draft| draft.resolved_color(ColorUse::Foreground))
            .unwrap_or_else(|| rgb(self.value.foreground));
        let choices = FOREGROUNDS;
        let custom = !choices
            .iter()
            .any(|(raw, _)| Rgb::from_hex(*raw) == current);
        let options = choices.map(|(raw, name)| {
            let value = Rgb::from_hex(raw);
            let choose = Edit::Foreground(ColorEvent::Choose(value));
            let control = swatch(value, current == value, false, choose);
            container(surfaces::help(
                control,
                name.to_owned(),
                iced::widget::tooltip::Position::Top,
            ))
            .center_x(Fill)
            .into()
        });
        let edit = Edit::Foreground(ColorEvent::Edit);
        let plus = swatch(current, custom || self.color.is_some(), true, edit.clone());
        let trigger = popup::trigger_control("dock-text-color", plus, edit);
        let hint = surfaces::help(
            trigger,
            "Custom color",
            iced::widget::tooltip::Position::Top,
        );
        row(options)
            .push(container(hint).center_x(Fill))
            .width(Fill)
            .align_y(Center)
            .into()
    }

    fn radius_control(&self) -> Element<'static, Edit> {
        let radius = u16::try_from(self.value.corner_radius).unwrap_or(RADIUS_MAX);
        let slider = fields::range(
            0.0..=f32::from(RADIUS_MAX),
            f32::from(radius),
            1.0,
            Some(Edit::Radius),
        );
        let current = radius.to_string();
        let input = fields::Input::new(
            fields::EntryKind::Number,
            &current,
            self.radius_input.as_deref().unwrap_or(&current),
        )
        .on_edit(Edit::RadiusInput)
        .on_submit(Edit::Radius(f32::from(radius)))
        .view();
        settings::range_value(slider, input)
    }

    pub fn panel<M: Clone + 'static>(
        &self,
        map: fn(Edit) -> M,
    ) -> Option<popup::Panel<'static, M>> {
        if let Some(panel) = self.editor.panel(THEME_TRIGGER, move |event| {
            map(Edit::Appearance(Event::Custom(event)))
        }) {
            return Some(panel);
        }
        if let Some(draft) = &self.color {
            return Some(appearance::color_panel(
                "dock-text-color",
                draft,
                ColorUse::Foreground,
                move |event| map(Edit::Foreground(event)),
            ));
        }
        let font = self.font.as_ref()?;
        Some(popup::selection_dialog(
            FONT_TRIGGER,
            "Interface font",
            picker::view(font, &font_entries()).map(move |event| map(Edit::Font(event))),
            map(Edit::CloseEditor),
        ))
    }
}

fn selection(value: &Appearance) -> ThemeSelection {
    let background = rgb(value.background);
    let accent = rgb(value.accent);
    // Lotus's original dock background uses the Smoked settings surface.
    // Opening the page never rewrites the underlying dock colour.
    for preset in appearance::PRESETS {
        let palette = preset.palette();
        let legacy =
            preset == Preset::Smoked && background == Preset::Lotus.palette().background;
        if (legacy || background == palette.background) && accent == palette.accent {
            return ThemeSelection::new(ThemeChoice::Stock(preset), None);
        }
    }
    ThemeSelection::apply_custom(CustomTheme::new(background, accent))
}

fn paint(Rgb(r, g, b): Rgb) -> iced::Color {
    iced::Color::from_rgb8(r, g, b)
}

fn ink(Rgb(r, g, b): Rgb) -> iced::Color {
    let brightness = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
    if brightness > 145_000 {
        iced::Color::from_rgb8(24, 26, 32)
    } else {
        iced::Color::WHITE
    }
}

fn swatch(
    value: Rgb,
    selected: bool,
    custom: bool,
    action: Edit,
) -> Element<'static, Edit> {
    let mark = text(if custom {
        "+"
    } else {
        ""
    })
    .size(13)
    .color(ink(value));
    let dot = container(mark).center(18).style(move |_| {
        container::Style::default()
            .background(paint(value))
            .border(iced::border::rounded(9))
    });
    let ring = container(dot).center(26).style(move |theme: &Theme| {
        let stroke = if selected {
            theme.palette().text
        } else {
            iced::Color::TRANSPARENT
        };
        container::Style::default().border(iced::border::rounded(13).width(1).color(stroke))
    });
    button(container(ring).center(32))
        .padding(0)
        .on_press(action)
        .style(|theme, state| {
            let tint = match state {
                button::Status::Hovered => 0.09,
                button::Status::Pressed => 0.14,
                _ => 0.0,
            };
            button::Style {
                background: Some(theme.palette().text.scale_alpha(tint).into()),
                border: iced::border::rounded(16),
                ..Default::default()
            }
        })
        .into()
}

const fn color(Rgb(red, green, blue): Rgb) -> Color {
    Color::rgb(red, green, blue)
}

const fn rgb(Color([red, green, blue, _]): Color) -> Rgb {
    Rgb(red, green, blue)
}

fn opacity_percent(opacity: f64) -> f32 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "opacity percentage is bounded by the dock"
    )]
    let percent = (opacity * 100.0).round() as f32;
    percent
}

fn font_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = Vec::new();
        if let Ok(mut fonts) = font_system().write() {
            names.extend(fonts.raw().db().faces().filter_map(|face| {
                let (name, _) = face.families.first()?;
                if name.starts_with("Iced-") {
                    return None;
                }
                match InterfaceFont::system(name) {
                    InterfaceFont::System(name) => Some(name),
                    InterfaceFont::InstrumentSans => None,
                }
            }));
        }
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup_by(|left, right| left.eq_ignore_ascii_case(right));
        names.insert(0, InterfaceFont::default().label().to_owned());
        names
    })
}

fn font_entries() -> Vec<picker::Entry<'static, &'static str>> {
    let default_font = InterfaceFont::default();
    font_names()
        .iter()
        .map(|name| {
            let name = name.as_str();
            picker::Entry {
                id: name,
                label: name,
                detail: (name == default_font.label()).then_some("Recommended"),
                preview: Some(picker::Preview::Font(Font::with_name(name))),
                secondary: None,
            }
        })
        .collect()
}
