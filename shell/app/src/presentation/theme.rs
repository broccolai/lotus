use lotus_core::settings::DockSettings;
use lotus_ui::theme::{InterfaceFont, Theme};

pub(crate) fn theme_for(settings: &DockSettings) -> Theme {
    let theme = Theme::new(
        &settings.background_color,
        &settings.accent_color,
        &settings.foreground_color,
        settings.corner_radius,
    );

    #[allow(clippy::cast_possible_truncation)]
    let opacity = if settings.use_acrylic {
        settings.background_opacity as f32
    } else {
        1.0
    };
    theme.with_material_opacity(opacity).with_interface_font(
        match &settings.interface_font {
            lotus_core::settings::InterfaceFont::InstrumentSans => {
                InterfaceFont::InstrumentSans
            }
            lotus_core::settings::InterfaceFont::System(name) => {
                InterfaceFont::System(name.clone().into())
            }
        },
    )
}
