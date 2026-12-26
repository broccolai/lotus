use lotus_ui::icon::Icon;
use lotus_ui::presentation::{
    EditableText, FontWeight, HorizontalAlignment, ImageSampling, Presentation,
    PresentationPrimitive, PresentationRect, TextStyle, VerticalAlignment,
};

use super::{LauncherResultKind, LauncherScene, PixelRect};
use crate::controller::SearchMode;

impl<Asset: Clone> LauncherScene<Asset> {
    pub fn render_presentation(&self, search_asset: Asset) -> Presentation<Asset> {
        let theme = self.theme();
        let layout = self.layout();
        let mut presentation = Presentation::new(theme.canvas.with_alpha(0.0));
        presentation.push(fill(
            PresentationRect::new(
                0.0,
                0.0,
                as_f32(layout.size.width()),
                as_f32(layout.size.height()),
            ),
            self.scale_length(theme.radii.panel),
            theme.chrome_overlay,
        ));

        let query = rect(layout.query);
        let radius = self.control_radius();
        presentation.push(fill(query, radius, theme.control));
        presentation.push(PresentationPrimitive::StrokeRoundedRect {
            bounds: inset(query, self.scale_length(0.5)),
            radius: (radius - self.scale_length(0.5)).max(0.0),
            width: self.scale_length(1.0),
            color: theme.border,
        });
        self.present_search_mode(&mut presentation, query, search_asset);
        self.present_query(&mut presentation, query);
        self.present_row_states(&mut presentation, &layout);
        let results = presentation.primitives.len();
        self.present_results(&mut presentation, &layout);
        if self.results_offset != 0.0 {
            presentation.translate_y_from(results, self.scale_length(self.results_offset));
        }
        self.present_footer(&mut presentation, &layout);
        presentation.with_interface_font(theme.interface_font.clone())
    }

    fn present_search_mode(
        &self,
        presentation: &mut Presentation<Asset>,
        query: PresentationRect,
        search_asset: Asset,
    ) {
        let bounds = search_glyph_rect(query);
        if self.mode() == SearchMode::Applications {
            presentation.push(PresentationPrimitive::Icon {
                icon: Icon::Embedded(search_asset),
                bounds,
                tint: self.theme().text,
                opacity: self.theme().text_muted.alpha,
                sampling: ImageSampling::Smooth,
                radius: 0.0,
            });
            return;
        }
        // The command trigger is part of the editable query, even when typed alone.
        if self.mode() == SearchMode::Commands
            && let Some(selection) = &self.query_cursor.selection
            && let Some(trigger) = self.query().chars().position(|c| c == '>')
            && selection.contains(&trigger)
        {
            presentation.push(fill(bounds, 0.0, self.theme().accent_soft));
        }
        presentation.push(PresentationPrimitive::Text {
            value: match self.mode() {
                SearchMode::Commands => ">",
                SearchMode::Calculator => "#",
                SearchMode::Applications => "",
            }
            .to_owned(),
            bounds,
            style: self.text_style(17.0, FontWeight::Semibold, HorizontalAlignment::Center),
            color: self.theme().text_muted,
        });
    }

    fn present_query(
        &self,
        presentation: &mut Presentation<Asset>,
        query: PresentationRect,
    ) {
        let bounds = search_text_rect(query);
        let style = self.text_style(18.0, FontWeight::Normal, HorizontalAlignment::Leading);
        if self.mode() == SearchMode::Applications && self.query().is_empty() {
            presentation.push(PresentationPrimitive::Text {
                value: "Search apps and files or type > for actions".to_owned(),
                bounds,
                style,
                color: self.theme().text_muted,
            });
        }
        let cursor = self.display_cursor();
        presentation.push(PresentationPrimitive::EditableText(EditableText {
            value: self.display_query().to_owned(),
            cursor: cursor.position,
            selection: cursor.selection,
            bounds,
            style,
            text_color: self.theme().text,
            selection_color: self.theme().accent_soft,
            caret_color: self.theme().accent,
            caret_inset: self.scale_length(13.0).min(bounds.height() / 2.0),
            caret_width: self.scale_length(1.0).min(bounds.width()),
        }));
    }

    fn present_row_states(
        &self,
        presentation: &mut Presentation<Asset>,
        layout: &super::LauncherLayout,
    ) {
        let radius = self.control_radius();
        if let Some(hovered) = layout
            .hovered
            .filter(|hovered| Some(*hovered) != layout.selected)
            .and_then(|index| layout.row_surfaces.get(index))
        {
            presentation.push(fill(rect(*hovered), radius, self.theme().control_hover));
        }
        if let Some(selected) = layout
            .selected
            .and_then(|index| layout.row_surfaces.get(index))
        {
            let bounds = rect(*selected);
            presentation.push(fill(bounds, radius, self.theme().control_selected));
            presentation.push(PresentationPrimitive::StrokeRoundedRect {
                bounds: inset(bounds, self.scale_length(0.5)),
                radius: (radius - self.scale_length(0.5)).max(0.0),
                width: self.scale_length(1.0),
                color: self.theme().border_strong,
            });
        }
    }

    fn present_results(
        &self,
        presentation: &mut Presentation<Asset>,
        layout: &super::LauncherLayout,
    ) {
        for (index, entry) in self.results().iter().enumerate() {
            if let Some(icon) = &entry.icon
                && let Some(bounds) = layout.row_icons[index]
            {
                presentation.push(PresentationPrimitive::Icon {
                    icon: icon.clone(),
                    bounds: rect(bounds),
                    tint: self.theme().text,
                    opacity: 1.0,
                    sampling: ImageSampling::Smooth,
                    radius: 0.0,
                });
            } else {
                presentation.push(PresentationPrimitive::Text {
                    value: entry.initial(),
                    bounds: rect(layout.row_icon_cells[index]),
                    style: self.text_style(
                        15.0,
                        FontWeight::Semibold,
                        HorizontalAlignment::Center,
                    ),
                    color: self.theme().text,
                });
            }
            presentation.push(PresentationPrimitive::Text {
                value: entry.title.clone(),
                bounds: rect(layout.row_texts[index]),
                style: self.text_style(
                    14.5,
                    FontWeight::Normal,
                    HorizontalAlignment::Leading,
                ),
                color: self.theme().text,
            });
            if let Some(badge) = layout.action_badges[index] {
                let badge = rect(badge);
                presentation.push(fill(
                    badge,
                    self.scale_length(self.theme().radii.compact),
                    self.theme().control_selected,
                ));
                presentation.push(PresentationPrimitive::Text {
                    value: match entry.kind {
                        LauncherResultKind::File => "FILE",
                        LauncherResultKind::Command => "RUN",
                        LauncherResultKind::Calculator => "COPY",
                        LauncherResultKind::Application => "",
                    }
                    .to_owned(),
                    bounds: badge,
                    style: self.text_style(
                        10.5,
                        FontWeight::Semibold,
                        HorizontalAlignment::Center,
                    ),
                    color: self.theme().accent,
                });
            }
        }
        if let Some(empty) = layout.empty_state {
            presentation.push(PresentationPrimitive::Text {
                value: if self.is_command_mode() {
                    "No matching actions"
                } else {
                    "No results found"
                }
                .to_owned(),
                bounds: rect(empty),
                style: self.text_style(
                    14.0,
                    FontWeight::Normal,
                    HorizontalAlignment::Center,
                ),
                color: self.theme().text_muted,
            });
        }
    }

    fn present_footer(
        &self,
        presentation: &mut Presentation<Asset>,
        layout: &super::LauncherLayout,
    ) {
        if let Some(thumb) = layout.scrollbar_thumb {
            presentation.push(fill(
                rect(thumb),
                as_f32(thumb.width) / 2.0,
                self.theme().text_muted,
            ));
        }
        let footer = presentation.primitives.len();
        presentation.push(fill(
            rect(layout.footer_separator),
            0.0,
            self.theme().border,
        ));
        presentation.push(PresentationPrimitive::Text {
            value: if self.is_command_mode() {
                "lotus Actions"
            } else if self.is_calculator_mode() {
                "lotus Calculator"
            } else {
                "lotus"
            }
            .to_owned(),
            bounds: rect(layout.footer_label),
            style: TextStyle {
                family: lotus_ui::presentation::FontFamily::Brand,
                ..self.text_style(12.5, FontWeight::Semibold, HorizontalAlignment::Leading)
            },
            color: self.theme().accent,
        });
        presentation.push(PresentationPrimitive::Text {
            value: self.footer_time().to_owned(),
            bounds: rect(layout.footer_time),
            style: self.text_style(12.5, FontWeight::Normal, HorizontalAlignment::Trailing),
            color: self.theme().text_muted,
        });
        if self.footer_offset != 0.0 {
            presentation.translate_y_from(footer, self.scale_length(self.footer_offset));
        }
    }

    fn control_radius(&self) -> f32 {
        self.scale_length(self.theme().radii.control)
    }

    fn text_style(
        &self,
        size: f32,
        weight: FontWeight,
        horizontal: HorizontalAlignment,
    ) -> TextStyle {
        TextStyle {
            size: self.scale_length(size),
            family: lotus_ui::presentation::FontFamily::Interface,
            weight,
            horizontal,
            vertical: VerticalAlignment::Center,
        }
    }

    fn scale_length(&self, dips: f32) -> f32 {
        dips * (as_f32(self.dpi()) / 96.0)
    }
}

fn fill<Asset>(
    bounds: PresentationRect,
    radius: f32,
    color: lotus_ui::theme::Color,
) -> PresentationPrimitive<Asset> {
    PresentationPrimitive::FillRoundedRect {
        bounds,
        radius,
        color,
    }
}

fn rect(value: PixelRect) -> PresentationRect {
    PresentationRect::new(
        as_f32(value.left),
        as_f32(value.top),
        as_f32(value.left.saturating_add(value.width)),
        as_f32(value.top.saturating_add(value.height)),
    )
}

fn inset(mut rect: PresentationRect, amount: f32) -> PresentationRect {
    let horizontal = amount.min(rect.width() / 2.0);
    let vertical = amount.min(rect.height() / 2.0);
    rect.left += horizontal;
    rect.top += vertical;
    rect.right -= horizontal;
    rect.bottom -= vertical;
    rect
}

fn search_text_rect(query: PresentationRect) -> PresentationRect {
    let scale = query.height() / 50.0;
    let left = (query.left + 44.0 * scale).min(query.right);
    PresentationRect::new(
        left,
        query.top,
        (query.right - 14.0 * scale).max(left),
        query.bottom,
    )
}

fn search_glyph_rect(query: PresentationRect) -> PresentationRect {
    let scale = query.height() / 50.0;
    let size = (17.0 * scale).min(query.width());
    let left = (query.left + 14.0 * scale).min(query.right - size);
    let top = query.top + (query.height() - size) / 2.0;
    PresentationRect::new(left, top, left + size, top + size)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "launcher dimensions remain below f32 exact range"
)]
const fn as_f32(value: u32) -> f32 {
    value as f32
}
