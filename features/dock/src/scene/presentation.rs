use std::time::{Duration, Instant};

use lotus_ui::icon::Icon;
use lotus_ui::motion::Motion;
use lotus_ui::presentation::{
    FontFamily, FontWeight, HorizontalAlignment, ImageSampling, Presentation,
    PresentationPrimitive, PresentationRect, TextStyle, VerticalAlignment,
};
use lotus_ui::theme::Color;

use super::{
    DockAnchor, DockHitTarget, DockInteractionState, DockItemIdentity, DockLayout,
    DockScene, EXIT_DURATION, LaidOutItem, LaidOutMedia, LaidOutStatusItem, PixelRect,
    SystemStatusKind,
};

const HOVER_DURATION: Duration = Duration::from_millis(145);
const PRESS_DURATION: Duration = Duration::from_millis(80);

#[derive(Default)]
pub struct DockPresenter {
    geometry: Option<(u32, u32, DockAnchor, u32)>,
    items: Vec<ItemMotion>,
    mascot: Feedback,
    chrome: Option<Motion>,
}

impl DockPresenter {
    pub fn present<Asset: Clone>(
        &mut self,
        scene: &DockScene<Asset>,
        width: u32,
        height: u32,
    ) -> (Presentation<Asset>, bool) {
        self.present_at(scene, width, height, Instant::now())
    }

    pub fn present_at<Asset: Clone>(
        &mut self,
        scene: &DockScene<Asset>,
        width: u32,
        height: u32,
        now: Instant,
    ) -> (Presentation<Asset>, bool) {
        // Changing DPI or adding a media/status segment replaces the coordinate
        // system. Only changes to the app strip share the previous window anchor.
        let (fixed_width, full_width) = scene.strip_widths();
        let geometry = (scene.dpi(), height, scene.anchor(), fixed_width);
        if self.geometry != Some(geometry) {
            *self = Self {
                geometry: Some(geometry),
                ..Self::default()
            };
        }
        let mut frame = Frame {
            now,
            reduced: scene.reduced_motion,
            animating: false,
        };
        let target_width = as_f32(full_width);
        let initial = self.chrome.is_none();
        let chrome = self
            .chrome
            .get_or_insert_with(|| Motion::new(target_width, EXIT_DURATION));
        let chrome_width = frame.sample(chrome, target_width).clamp(0.0, as_f32(width));
        let mut layout = scene.frame_layout(width, height, Some(pixel(chrome_width)));
        let visuals = self.animate_items(scene, &mut layout, &mut frame, initial, width);
        let mascot_visual = self
            .mascot
            .sample(&mut frame, scene, DockHitTarget::Jirachi);
        scene.cache_frame(&layout);
        let mut output = Presentation::new(scene.theme().canvas.with_alpha(0.0));

        output.push(fill(
            anchored_rect(width, height, chrome_width, scene.anchor()),
            scaled(scene.theme().radii.window, scene.dpi()),
            scene.theme().chrome_overlay,
        ));
        present_items(&mut output, scene, &layout.items, visuals, height);
        present_divider(
            &mut output,
            layout.launcher_button_visible,
            layout.divider,
            scene,
        );
        if let Some(bounds) = layout.media_divider {
            present_divider(&mut output, true, bounds, scene);
        }
        present_media(&mut output, layout.media.as_ref(), scene);
        if let Some(bounds) = layout.status_divider {
            present_divider(&mut output, true, bounds, scene);
        }
        present_status(&mut output, &layout.status_items, scene);
        present_show_desktop(&mut output, layout.show_desktop, scene);
        if layout.launcher_button_visible {
            let bounds = transformed(
                layout.jirachi,
                mascot_visual.scale,
                0.0,
                scaled(mascot_visual.translate_y, scene.dpi()),
            );
            output.push(PresentationPrimitive::Icon {
                icon: scene.mascot().clone(),
                bounds: fit_icon(scene.mascot(), bounds),
                tint: scene.theme().text,
                opacity: mascot_visual.opacity,
                sampling: icon_sampling(scene.mascot(), layout.jirachi.width),
                radius: 0.0,
            });
        }

        (
            output.with_interface_font(scene.theme().interface_font.clone()),
            frame.animating,
        )
    }

    fn animate_items<Asset: Clone>(
        &mut self,
        scene: &DockScene<Asset>,
        layout: &mut DockLayout<Asset>,
        frame: &mut Frame,
        initial: bool,
        width: u32,
    ) -> Vec<ItemVisual> {
        let placement = scene.drag().and_then(|drag| drag.placement(&layout.items));
        let anchor = match scene.anchor() {
            DockAnchor::Left => 0.0,
            DockAnchor::Center => as_f32(width / 2),
            DockAnchor::Right => as_f32(width),
        };
        // Reuse tracks in model order on ordinary frames. Consume equal identities
        // in occurrence order when an insertion or removal shifts their indices.
        let mut visuals = Vec::with_capacity(layout.items.len());
        let mut lifted = None;
        for (index, item) in layout.items.iter_mut().enumerate() {
            let slot = as_f32(item.bounds.left) - anchor;
            let held = placement.as_ref().is_some_and(|drag| index == drag.source);
            match self.items[index..]
                .iter()
                .position(|old| old.identity == item.identity)
            {
                Some(0) => {}
                Some(offset) => self.items[index..=index + offset].rotate_right(1),
                None => self
                    .items
                    .insert(index, ItemMotion::new(item, slot, initial)),
            }
            let motion = &mut self.items[index];
            let target = match &placement {
                Some(drag) if held => as_f32(drag.left) - anchor,
                Some(drag) if index > drag.source && index <= drag.destination => {
                    slot - as_f32(item.hit_bounds.width)
                }
                Some(drag) if index >= drag.destination && index < drag.source => {
                    slot + as_f32(item.hit_bounds.width)
                }
                _ => slot,
            };
            let left = if held {
                motion.left.snap(target);
                motion.lifted = true;
                target
            } else if item.exiting {
                // The old artwork fades in place and never takes a live slot.
                let left = motion.left.sample(frame.now);
                motion.left.snap(left);
                motion.lifted = false;
                left
            } else {
                let left = frame.sample(&mut motion.left, target);
                motion.lifted &= placement.is_none() && motion.left.animating(frame.now);
                left
            };
            let spacing = item.bounds.left.saturating_sub(item.hit_bounds.left);
            item.bounds.left = pixel(left + anchor);
            item.hit_bounds.left = item.bounds.left.saturating_sub(spacing);
            let mut visual = motion.feedback.sample(
                frame,
                scene,
                DockHitTarget::Item(item.source_index),
            );
            let opacity = frame
                .sample(&mut motion.opacity, f32::from(!item.exiting))
                .clamp(0.0, 1.0);
            // Keep incoming artwork faint until its neighbours have made room.
            let opacity = opacity * opacity;
            visual.opacity *= opacity;
            if opacity < 0.5 {
                item.hit_bounds.width = 0;
            }
            if motion.lifted {
                lifted = Some(index);
            }
            visuals.push(visual);
        }
        self.items.truncate(layout.items.len());
        // Draw and hit-test the grabbed item above its neighbours through release.
        if let Some(index) = lifted {
            let item = layout.items.remove(index);
            layout.items.push(item);
            let visual = visuals.remove(index);
            visuals.push(visual);
        }
        visuals
    }
}

fn present_items<Asset: Clone>(
    output: &mut Presentation<Asset>,
    scene: &DockScene<Asset>,
    items: &[LaidOutItem<Asset>],
    visuals: Vec<ItemVisual>,
    height: u32,
) {
    let draws = items
        .iter()
        .zip(visuals)
        .map(|(item, visual)| {
            let bounds = transformed(
                item.bounds,
                visual.scale,
                0.0,
                scaled(visual.translate_y, scene.dpi()),
            );
            (item, visual, bounds)
        })
        .collect::<Vec<_>>();

    for (item, visual, bounds) in &draws {
        output.push(PresentationPrimitive::Icon {
            icon: item.icon.clone(),
            bounds: *bounds,
            tint: scene.theme().text,
            opacity: visual.opacity,
            sampling: icon_sampling(&item.icon, item.bounds.width),
            radius: 0.0,
        });
    }
    for (item, visual, bounds) in &draws {
        let opacity = visual.opacity;
        let dpi = scene.dpi();
        let accent = scene.theme().accent;
        if let Some((_, icon)) = &item.activity.overlay {
            let size = (bounds.width() * 0.48).round();
            output.push(PresentationPrimitive::Icon {
                icon: Icon::Raster(icon.clone()),
                bounds: PresentationRect::new(
                    bounds.right - size,
                    bounds.bottom - size,
                    bounds.right,
                    bounds.bottom,
                ),
                tint: scene.theme().text,
                opacity,
                sampling: ImageSampling::Smooth,
                radius: 0.0,
            });
        }

        // Share one baseline with the running mark. Progress never changes
        // layout or the hit target, even while the icon is being dragged.
        let mut line = running_indicator(*bounds, height, dpi);
        let radius = line.height() * 0.5;
        if let Some(progress) = item.activity.progress {
            use crate::activity::State;
            let color = match progress.state {
                State::Error => Color::rgb(246, 123, 128),
                State::Paused => Color::rgb(241, 190, 112),
                State::Indeterminate | State::Normal => accent,
            };
            line.left = bounds.left;
            line.right = bounds.right;
            output.push(fill(
                line,
                radius,
                scene.theme().text.with_alpha(opacity * 0.22),
            ));
            if progress.state == State::Indeterminate {
                let inset = line.width() / 3.0;
                line.left += inset;
                line.right -= inset;
            } else {
                let fraction = f32::from(progress.fraction) / f32::from(u16::MAX);
                line.right = line.left + (line.width() * fraction).max(line.height());
            }
            output.push(fill(line, radius, color.with_alpha(opacity)));
        } else if item.running && item.running_elsewhere && !item.activity.attention {
            super::display_indicator::present(
                output,
                line,
                accent.with_alpha(opacity * 0.72),
            );
        } else if item.activity.attention || item.running {
            if item.activity.attention {
                line.left -= scaled(4.0, dpi);
                line.right += scaled(4.0, dpi);
            }
            let strength = if item.activity.attention {
                1.0
            } else {
                0.72
            };
            output.push(fill(line, radius, accent.with_alpha(opacity * strength)));
        }
    }
}

fn present_divider<Asset: Clone>(
    output: &mut Presentation<Asset>,
    visible: bool,
    bounds: PixelRect,
    scene: &DockScene<Asset>,
) {
    if visible {
        output.push(fill(
            rect(bounds),
            scaled(1.0, scene.dpi()),
            scene.theme().divider,
        ));
    }
}

fn present_media<Asset: Clone>(
    output: &mut Presentation<Asset>,
    media: Option<&LaidOutMedia<Asset>>,
    scene: &DockScene<Asset>,
) {
    let Some(media) = media else {
        return;
    };
    let metadata_opacity = target_opacity(
        scene.interaction(),
        DockHitTarget::Media(lotus_media::MediaHitTarget::Metadata),
    );
    output.push(PresentationPrimitive::Icon {
        icon: media.artwork.icon.clone(),
        bounds: rect(media.artwork.bounds),
        tint: scene.theme().text,
        opacity: metadata_opacity,
        sampling: ImageSampling::Smooth,
        radius: scaled(scene.theme().radii.control, scene.dpi()),
    });
    let midpoint = media
        .metadata
        .top
        .saturating_add(media.metadata.height.saturating_mul(11) / 20);
    let title = PixelRect {
        left: media.metadata.left,
        top: media.metadata.top,
        width: media.metadata.width,
        height: midpoint.saturating_sub(media.metadata.top),
    };
    let artist = PixelRect {
        left: media.metadata.left,
        top: midpoint,
        width: media.metadata.width,
        height: media
            .metadata
            .top
            .saturating_add(media.metadata.height)
            .saturating_sub(midpoint),
    };
    output.push(PresentationPrimitive::Text {
        value: media.title.clone(),
        bounds: rect(title),
        style: text_style(scaled(12.5, scene.dpi()), FontWeight::Normal),
        color: scene.theme().text.with_alpha(metadata_opacity),
    });
    output.push(PresentationPrimitive::Text {
        value: media.artist.clone(),
        bounds: rect(artist),
        style: text_style(scaled(10.5, scene.dpi()), FontWeight::Normal),
        color: scene.theme().text_muted.with_alpha(metadata_opacity),
    });
    for control in &media.controls {
        let opacity = if control.enabled {
            target_opacity(scene.interaction(), DockHitTarget::Media(control.target))
        } else {
            0.34
        };
        output.push(PresentationPrimitive::Icon {
            icon: control.icon.clone(),
            bounds: rect(inset(control.bounds, 5)),
            tint: scene.theme().text,
            opacity,
            sampling: ImageSampling::Smooth,
            radius: 0.0,
        });
    }
}

fn present_status<Asset: Clone>(
    output: &mut Presentation<Asset>,
    items: &[LaidOutStatusItem<Asset>],
    scene: &DockScene<Asset>,
) {
    for item in items {
        let opacity =
            target_opacity(scene.interaction(), DockHitTarget::SystemStatus(item.kind));
        if let Some(icon) = &item.icon {
            if item.kind == SystemStatusKind::BackgroundApps {
                present_tray_button(output, icon.bounds, scene, opacity);
                continue;
            }
            output.push(PresentationPrimitive::Icon {
                icon: icon.icon.clone(),
                bounds: rect(icon.bounds),
                tint: scene.theme().text,
                opacity,
                sampling: ImageSampling::Smooth,
                radius: 0.0,
            });
        } else if item.kind == SystemStatusKind::DateTime {
            present_clock(output, item, scene, opacity);
        } else if item.kind == SystemStatusKind::AdvancedColor {
            output.push(PresentationPrimitive::Text {
                value: item.primary_text.clone(),
                bounds: rect(item.hit_bounds),
                style: text_style(scaled(10.5, scene.dpi()), FontWeight::Semibold),
                color: scene.theme().text.with_alpha(opacity),
            });
        } else {
            output.push(PresentationPrimitive::Text {
                value: item.primary_text.clone(),
                bounds: rect(item.hit_bounds),
                style: TextStyle {
                    size: scaled(18.0, scene.dpi()),
                    family: FontFamily::SystemSymbols,
                    weight: FontWeight::Normal,
                    horizontal: HorizontalAlignment::Center,
                    vertical: VerticalAlignment::Center,
                },
                color: scene.theme().text.with_alpha(opacity),
            });
        }
    }
}

fn present_tray_button<Asset: Clone>(
    output: &mut Presentation<Asset>,
    bounds: PixelRect,
    scene: &DockScene<Asset>,
    opacity: f32,
) {
    let target = DockHitTarget::SystemStatus(SystemStatusKind::BackgroundApps);
    let pressed = scene.interaction().pressed == Some(target);
    let theme = scene.theme();
    let area = rect(bounds);
    let cx = f32::midpoint(area.left, area.right);
    let cy = f32::midpoint(area.top, area.bottom);
    if pressed || scene.interaction().hovered == Some(target) {
        let half = scaled(14.0, scene.dpi());
        output.push(fill(
            PresentationRect::new(cx - half, cy - half, cx + half, cy + half),
            scaled(theme.radii.control, scene.dpi()),
            theme.text.with_alpha(if pressed {
                0.16
            } else {
                0.10
            }),
        ));
    }
    // Echo the panel grid at status-icon weight, snapped to physical pixels.
    let edge = scaled(5.5, scene.dpi()).round();
    let gap = scaled(2.0, scene.dpi()).round();
    for dx in [-edge - gap / 2.0, gap / 2.0] {
        for dy in [-edge - gap / 2.0, gap / 2.0] {
            let x = (cx + dx).round();
            let y = (cy + dy).round();
            output.push(fill(
                PresentationRect::new(x, y, x + edge, y + edge),
                edge * 0.32,
                theme.text.with_alpha(opacity),
            ));
        }
    }
}

fn present_clock<Asset: Clone>(
    output: &mut Presentation<Asset>,
    item: &LaidOutStatusItem<Asset>,
    scene: &DockScene<Asset>,
    opacity: f32,
) {
    if item.secondary_text.is_empty() {
        output.push(PresentationPrimitive::Text {
            value: item.primary_text.clone(),
            bounds: rect(item.hit_bounds),
            style: text_style(scaled(12.5, scene.dpi()), FontWeight::Normal),
            color: scene.theme().text.with_alpha(opacity),
        });
        return;
    }
    let stack_height = item.hit_bounds.height.saturating_mul(3) / 5;
    let top = item
        .hit_bounds
        .top
        .saturating_add(item.hit_bounds.height.saturating_sub(stack_height) / 2);
    let midpoint = top.saturating_add(stack_height / 2);
    output.push(PresentationPrimitive::Text {
        value: item.primary_text.clone(),
        bounds: rect(PixelRect {
            left: item.hit_bounds.left,
            top,
            width: item.hit_bounds.width,
            height: midpoint.saturating_sub(top),
        }),
        style: text_style(scaled(12.5, scene.dpi()), FontWeight::Normal),
        color: scene.theme().text.with_alpha(opacity),
    });
    output.push(PresentationPrimitive::Text {
        value: item.secondary_text.clone(),
        bounds: rect(PixelRect {
            left: item.hit_bounds.left,
            top: midpoint,
            width: item.hit_bounds.width,
            height: top.saturating_add(stack_height).saturating_sub(midpoint),
        }),
        style: text_style(scaled(10.5, scene.dpi()), FontWeight::Normal),
        color: scene.theme().text_muted.with_alpha(opacity),
    });
}

fn present_show_desktop<Asset: Clone>(
    output: &mut Presentation<Asset>,
    bounds: Option<PixelRect>,
    scene: &DockScene<Asset>,
) {
    let Some(bounds) = bounds else {
        return;
    };
    let opacity = if scene.interaction().pressed == Some(DockHitTarget::ShowDesktop) {
        1.0
    } else if scene.interaction().hovered == Some(DockHitTarget::ShowDesktop) {
        0.7
    } else {
        0.0
    };
    output.push(fill(
        rect(bounds),
        scaled(1.0, scene.dpi()),
        scene.theme().control_hover.with_alpha(opacity),
    ));
}

fn target_opacity(interaction: DockInteractionState, target: DockHitTarget) -> f32 {
    if interaction.pressed == Some(target) {
        0.62
    } else if interaction.hovered == Some(target) {
        1.0
    } else {
        0.78
    }
}

fn text_style(size: f32, weight: FontWeight) -> TextStyle {
    TextStyle {
        size,
        family: FontFamily::Interface,
        weight,
        horizontal: HorizontalAlignment::Center,
        vertical: VerticalAlignment::Center,
    }
}

fn fill<Asset>(
    bounds: PresentationRect,
    radius: f32,
    color: Color,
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

fn inset(mut value: PixelRect, numerator: u32) -> PixelRect {
    let amount = value.width.saturating_mul(numerator) / 28;
    value.left = value.left.saturating_add(amount);
    value.top = value.top.saturating_add(amount);
    value.width = value.width.saturating_sub(amount.saturating_mul(2));
    value.height = value.height.saturating_sub(amount.saturating_mul(2));
    value
}

fn transformed(value: PixelRect, scale: f32, x: f32, y: f32) -> PresentationRect {
    let source = rect(value);
    let center_x = f32::midpoint(source.left, source.right);
    let center_y = f32::midpoint(source.top, source.bottom);
    let half_width = source.width() * 0.5 * scale;
    let half_height = source.height() * 0.5 * scale;
    PresentationRect::new(
        center_x - half_width + x,
        center_y - half_height + y,
        center_x + half_width + x,
        center_y + half_height + y,
    )
}

fn running_indicator(icon: PresentationRect, height: u32, dpi: u32) -> PresentationRect {
    let width = scaled(8.0, dpi);
    let line_height = scaled(2.0, dpi);
    let center = f32::midpoint(icon.left, icon.right);
    let bottom = as_f32(height);
    PresentationRect::new(
        center - width * 0.5,
        bottom - line_height,
        center + width * 0.5,
        bottom,
    )
}

fn fit_icon<Asset>(icon: &Icon<Asset>, bounds: PresentationRect) -> PresentationRect {
    let Icon::Raster(raster) = icon else {
        return bounds;
    };
    let aspect = as_f32(raster.width()) / as_f32(raster.height());
    let (width, height) = if bounds.width() / bounds.height() > aspect {
        (bounds.height() * aspect, bounds.height())
    } else {
        (bounds.width(), bounds.width() / aspect)
    };
    let center_x = f32::midpoint(bounds.left, bounds.right);
    let center_y = f32::midpoint(bounds.top, bounds.bottom);
    PresentationRect::new(
        center_x - width * 0.5,
        center_y - height * 0.5,
        center_x + width * 0.5,
        center_y + height * 0.5,
    )
}

fn icon_sampling<Asset>(icon: &Icon<Asset>, target: u32) -> ImageSampling {
    match icon {
        Icon::Raster(raster) if raster.width() != target || raster.height() != target => {
            ImageSampling::Smooth
        }
        Icon::Embedded(_) | Icon::Raster(_) => ImageSampling::PixelAligned,
    }
}

fn anchored_rect(
    width: u32,
    height: u32,
    chrome: f32,
    anchor: DockAnchor,
) -> PresentationRect {
    let left = match anchor {
        DockAnchor::Left => 0.0,
        DockAnchor::Center => (as_f32(width) - chrome) * 0.5,
        DockAnchor::Right => as_f32(width) - chrome,
    };
    PresentationRect::new(left, 0.0, left + chrome, as_f32(height))
}

fn scaled(value: f32, dpi: u32) -> f32 {
    value * scale_factor(dpi)
}

fn scale_factor(dpi: u32) -> f32 {
    f32::from(u16::try_from(dpi).unwrap_or(u16::MAX)) / 96.0
}

#[allow(
    clippy::cast_precision_loss,
    reason = "dock dimensions and pointer coordinates remain below f32 exact range"
)]
fn as_f32(value: u32) -> f32 {
    value as f32
}

#[derive(Clone, Copy)]
struct ItemVisual {
    scale: f32,
    translate_y: f32,
    opacity: f32,
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded physical positions saturate at the surface origin"
)]
fn pixel(value: f32) -> u32 {
    value.round() as u32
}

struct Frame {
    now: Instant,
    reduced: bool,
    animating: bool,
}

impl Frame {
    fn sample(&mut self, motion: &mut Motion, target: f32) -> f32 {
        motion.retarget(target, self.now, self.reduced);
        self.animating |= motion.animating(self.now);
        motion.sample(self.now)
    }
}

struct ItemMotion {
    identity: DockItemIdentity,
    left: Motion,
    opacity: Motion,
    feedback: Feedback,
    lifted: bool,
}

impl ItemMotion {
    fn new<Asset>(item: &LaidOutItem<Asset>, slot: f32, initial: bool) -> Self {
        Self {
            identity: item.identity.clone(),
            left: Motion::new(slot, EXIT_DURATION),
            opacity: Motion::new(f32::from(initial && !item.exiting), EXIT_DURATION),
            feedback: Feedback::default(),
            lifted: false,
        }
    }
}

struct Feedback {
    hover: Motion,
    press: Motion,
}

impl Default for Feedback {
    fn default() -> Self {
        Self {
            hover: Motion::new(0.0, HOVER_DURATION),
            press: Motion::new(0.0, PRESS_DURATION),
        }
    }
}

impl Feedback {
    fn sample<Asset: Clone>(
        &mut self,
        frame: &mut Frame,
        scene: &DockScene<Asset>,
        target: DockHitTarget,
    ) -> ItemVisual {
        let state = if scene.drag().is_some() {
            *self = Self::default();
            DockInteractionState::default()
        } else {
            scene.interaction()
        };
        let hover = frame
            .sample(&mut self.hover, f32::from(state.hovered == Some(target)))
            .clamp(0.0, 1.0);
        let press = frame
            .sample(&mut self.press, f32::from(state.pressed == Some(target)))
            .clamp(0.0, 1.0);
        let hover_y = hover * -2.5;
        ItemVisual {
            scale: 1.0 - 0.05 * press,
            translate_y: hover_y + (1.0 - hover_y) * press,
            opacity: 1.0 - press * 0.1,
        }
    }
}
