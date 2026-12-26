use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use lotus_core::window::TrackedWindowKey;
use lotus_ui::geometry::{
    DpiScale, NonZeroPhysicalSize, PhysicalRect, PhysicalUnsignedPoint, physical_rect,
};
use lotus_ui::icon::Icon;
use lotus_ui::motion::Motion;
use lotus_ui::presentation::{
    FontWeight, HorizontalAlignment, ImageSampling, Presentation, PresentationPrimitive,
    PresentationRect, TextStyle, VerticalAlignment,
};
use lotus_ui::theme::Theme;

const MAX_VISIBLE_ITEMS: usize = 7;
const PADDING_DIP: u32 = 12;
const ITEM_WIDTH_DIP: u32 = 112;
const ITEM_HEIGHT_DIP: u32 = 100;
const ITEM_GAP_DIP: u32 = 8;
const CLOSE_SIZE_DIP: u32 = 24;
const CLOSE_INSET_DIP: u32 = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SwitcherHitTarget {
    Item(TrackedWindowKey),
    Close(TrackedWindowKey),
}

#[derive(Clone)]
pub struct SwitcherItem<Asset> {
    pub key: TrackedWindowKey,
    pub title: String,
    pub icon: Option<Asset>,
}

pub struct SwitcherScene<Asset> {
    dpi: DpiScale,
    items: Vec<SwitcherItem<Asset>>,
    selected: usize,
    hovered: Option<SwitcherHitTarget>,
    pressed: Option<PressedClose>,
    theme: Theme,
    available_size: Option<NonZeroPhysicalSize>,
}

#[derive(Clone, Copy)]
struct PressedClose {
    window: TrackedWindowKey,
    bounds: PhysicalRect,
    dpi: DpiScale,
    surface_size: NonZeroPhysicalSize,
}

impl<Asset> SwitcherScene<Asset> {
    pub fn new(dpi: u32, items: Vec<SwitcherItem<Asset>>, selected: usize) -> Option<Self> {
        let dpi = DpiScale::new(dpi)?;
        (selected < items.len()).then_some(Self {
            dpi,
            items,
            selected,
            hovered: None,
            pressed: None,
            theme: Theme::default(),
            available_size: None,
        })
    }

    pub const fn dpi(&self) -> u32 {
        self.dpi.dpi()
    }

    pub const fn selected(&self) -> usize {
        self.selected
    }

    pub const fn theme(&self) -> &Theme {
        &self.theme
    }

    pub const fn hovered(&self) -> Option<SwitcherHitTarget> {
        self.hovered
    }

    pub const fn available_size(&self) -> Option<NonZeroPhysicalSize> {
        self.available_size
    }

    pub fn set_available_size(&mut self, size: Option<NonZeroPhysicalSize>) -> bool {
        if self.available_size == size {
            return false;
        }
        self.available_size = size;
        self.hovered = None;
        self.pressed = None;
        true
    }

    pub fn set_theme(&mut self, theme: Theme) -> bool {
        if self.theme == theme {
            return false;
        }
        self.theme = theme;
        true
    }

    pub fn set_selected(&mut self, selected: usize) -> bool {
        if selected >= self.items.len() || selected == self.selected {
            return false;
        }
        let previous_range = self.visible_range();
        self.selected = selected;
        if self.visible_range() != previous_range {
            self.hovered = None;
            self.pressed = None;
        }
        true
    }

    /// Retain pointer state and report whether queued input has identical targets.
    pub fn preserve_pointer_state_from(&mut self, previous: &Self) -> bool {
        self.hovered = previous.hovered.filter(|target| {
            self.dpi == previous.dpi
                && previous.hit_bounds(*target).is_some()
                && self.hit_bounds(*target) == previous.hit_bounds(*target)
        });
        self.pressed = previous.pressed.filter(|pressed| {
            self.dpi == pressed.dpi
                && self.desired_size() == pressed.surface_size
                && self.hit_bounds(SwitcherHitTarget::Close(pressed.window))
                    == Some(pressed.bounds)
        });
        self.dpi == previous.dpi
            && self.available_size == previous.available_size
            && self.visible_range() == previous.visible_range()
            && self
                .items
                .iter()
                .map(|item| item.key)
                .eq(previous.items.iter().map(|item| item.key))
    }

    fn hit_bounds(&self, target: SwitcherHitTarget) -> Option<PhysicalRect> {
        self.layout()
            .items
            .into_iter()
            .find_map(|item| match target {
                SwitcherHitTarget::Item(key) if key == item.item.key => Some(item.bounds),
                SwitcherHitTarget::Close(key) if key == item.item.key => Some(item.close),
                _ => None,
            })
    }

    pub fn set_icon(&mut self, window: TrackedWindowKey, icon: Option<Asset>) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == window) else {
            return false;
        };
        if item.icon.is_none() && icon.is_none() {
            return false;
        }

        item.icon = icon;
        true
    }

    pub fn set_dpi(&mut self, dpi: u32) -> bool {
        let Some(dpi) = DpiScale::new(dpi) else {
            return false;
        };
        if self.dpi == dpi {
            return false;
        }
        self.dpi = dpi;
        self.hovered = None;
        self.pressed = None;
        true
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> bool {
        let hovered = self.hit_test(x, y);
        if self.hovered == hovered {
            return false;
        }
        self.hovered = hovered;
        true
    }

    pub fn pointer_left(&mut self) -> bool {
        if self.hovered.take().is_none() {
            return false;
        }
        true
    }

    fn item_is_hovered(&self, key: TrackedWindowKey) -> bool {
        matches!(
            self.hovered(),
            Some(SwitcherHitTarget::Item(hovered) | SwitcherHitTarget::Close(hovered))
                if hovered == key
        )
    }

    fn close_visible(&self, key: TrackedWindowKey) -> bool {
        self.items[self.selected].key == key || self.item_is_hovered(key)
    }

    pub fn pointer_press(&mut self, x: i32, y: i32) {
        self.pressed = match self.hit_test(x, y) {
            Some(SwitcherHitTarget::Close(window)) if self.close_visible(window) => self
                .hit_bounds(SwitcherHitTarget::Close(window))
                .map(|bounds| PressedClose {
                    window,
                    bounds,
                    dpi: self.dpi,
                    surface_size: self.desired_size(),
                }),
            _ => None,
        };
    }

    pub fn cancel_pointer_press(&mut self) {
        self.pressed = None;
    }

    pub fn pointer_release(&mut self, x: i32, y: i32) -> Option<TrackedWindowKey> {
        let pressed = self.pressed.take()?;
        (self.dpi == pressed.dpi
            && self.desired_size() == pressed.surface_size
            && self.hit_bounds(SwitcherHitTarget::Close(pressed.window))
                == Some(pressed.bounds)
            && self.hit_test(x, y) == Some(SwitcherHitTarget::Close(pressed.window)))
        .then_some(pressed.window)
    }

    pub fn hit_test(&self, x: i32, y: i32) -> Option<SwitcherHitTarget> {
        let point =
            PhysicalUnsignedPoint::new(u32::try_from(x).ok()?, u32::try_from(y).ok()?);
        self.layout().items.into_iter().find_map(|item| {
            if item.close.contains(point) {
                Some(SwitcherHitTarget::Close(item.item.key))
            } else {
                item.bounds
                    .contains(point)
                    .then_some(SwitcherHitTarget::Item(item.item.key))
            }
        })
    }

    pub fn desired_size(&self) -> NonZeroPhysicalSize {
        let metrics = self.metrics();
        let count = u32::try_from(self.visible_range().len()).unwrap_or(u32::MAX);
        let width = metrics
            .padding_x
            .saturating_mul(2)
            .saturating_add(metrics.width.saturating_mul(count))
            .saturating_add(metrics.gap.saturating_mul(count.saturating_sub(1)));
        NonZeroPhysicalSize::new(
            width,
            metrics
                .padding_y
                .saturating_mul(2)
                .saturating_add(metrics.height),
        )
        .expect("switcher dimensions are nonzero")
    }

    pub fn layout(&self) -> SwitcherLayout<'_, Asset> {
        let range = self.visible_range();
        let metrics = self.metrics();
        let width = metrics.width;
        let height = metrics.height;
        let gap = metrics.gap;
        let close_size = self.dpi.physical(CLOSE_SIZE_DIP).min(width).min(height);
        let close_inset = self
            .dpi
            .physical(CLOSE_INSET_DIP)
            .min(width.saturating_sub(close_size) / 2)
            .min(height.saturating_sub(close_size) / 2);
        let items = self.items[range.clone()]
            .iter()
            .enumerate()
            .map(|(offset, item)| {
                let offset = u32::try_from(offset).unwrap_or(u32::MAX);
                let bounds = physical_rect(
                    metrics
                        .padding_x
                        .saturating_add(offset.saturating_mul(width.saturating_add(gap))),
                    metrics.padding_y,
                    width,
                    height,
                );
                LaidOutItem {
                    source_index: range.start
                        + usize::try_from(offset).unwrap_or(usize::MAX),
                    item,
                    bounds,
                    close: physical_rect(
                        bounds
                            .max_x()
                            .saturating_sub(close_inset)
                            .saturating_sub(close_size),
                        bounds.min_y().saturating_add(close_inset),
                        close_size,
                        close_size,
                    ),
                }
            })
            .collect();
        SwitcherLayout { items }
    }

    pub fn visible_range_with_margin(&self, margin: usize) -> std::ops::Range<usize> {
        let visible = self.visible_range();
        let start = visible.start.saturating_sub(margin);
        let end = visible.end.saturating_add(margin).min(self.items.len());
        start..end
    }

    fn visible_range(&self) -> std::ops::Range<usize> {
        let metrics = self.metrics();
        let capacity = self.available_size.map_or(MAX_VISIBLE_ITEMS, |size| {
            let content_width = size
                .width()
                .saturating_sub(metrics.padding_x.saturating_mul(2));
            let count = content_width.saturating_add(metrics.gap)
                / metrics.width.saturating_add(metrics.gap);
            usize::try_from(count)
                .unwrap_or(MAX_VISIBLE_ITEMS)
                .clamp(1, MAX_VISIBLE_ITEMS)
        });
        let visible = self.items.len().min(capacity);
        let start = self
            .selected
            .saturating_sub(visible / 2)
            .min(self.items.len() - visible);
        start..start + visible
    }

    fn metrics(&self) -> LayoutMetrics {
        let padding = self.dpi.physical(PADDING_DIP);
        let mut metrics = LayoutMetrics {
            padding_x: padding,
            padding_y: padding,
            width: self.dpi.physical(ITEM_WIDTH_DIP).max(1),
            height: self.dpi.physical(ITEM_HEIGHT_DIP).max(1),
            gap: self.dpi.physical(ITEM_GAP_DIP),
        };
        if let Some(size) = self.available_size {
            metrics.padding_x = padding.min(size.width().saturating_sub(1) / 2);
            metrics.padding_y = padding.min(size.height().saturating_sub(1) / 2);
            metrics.width = metrics.width.min(size.width() - metrics.padding_x * 2);
            metrics.height = metrics.height.min(size.height() - metrics.padding_y * 2);
        }
        metrics
    }
}

struct LayoutMetrics {
    padding_x: u32,
    padding_y: u32,
    width: u32,
    height: u32,
    gap: u32,
}

pub struct SwitcherMotion {
    opening: Motion,
    fills: BTreeMap<TrackedWindowKey, Motion>,
}

impl Default for SwitcherMotion {
    fn default() -> Self {
        Self {
            opening: Motion::new(0.0, Duration::from_millis(100)),
            fills: BTreeMap::new(),
        }
    }
}

impl SwitcherMotion {
    pub fn present_at<Asset: Clone>(
        &mut self,
        scene: &SwitcherScene<Icon<Asset>>,
        dismiss: Asset,
        now: Instant,
        reduced_motion: bool,
    ) -> (Presentation<Asset>, bool) {
        self.opening.retarget(1.0, now, reduced_motion);
        let offset = (scene.scaled(3.0) * (1.0 - self.opening.sample(now))).round();
        let mut animating = offset > 0.0;
        // The viewport can shift or wrap on every keystroke. Only retain
        // highlights for the same window instances still on screen.
        let visible = &scene.items[scene.visible_range()];
        self.fills
            .retain(|key, _| visible.iter().any(|item| item.key == *key));
        let presentation = scene.present(dismiss, offset, |key, selected| {
            let target = if selected {
                1.0
            } else {
                0.0
            };
            let fill = self
                .fills
                .entry(key)
                .or_insert_with(|| Motion::new(target, Duration::from_millis(85)));
            fill.retarget(target, now, reduced_motion);
            animating |= fill.animating(now);
            // Give the new selection the stronger fill on the first frame,
            // even while the previous selection is still fading.
            target * 0.6 + fill.sample(now) * 0.4
        });
        (presentation, animating)
    }
}

impl<Asset: Clone> SwitcherScene<Icon<Asset>> {
    pub fn presentation(&self, dismiss: Asset) -> Presentation<Asset> {
        self.present(dismiss, 0.0, |_, selected| {
            if selected {
                1.0
            } else {
                0.0
            }
        })
    }

    fn present(
        &self,
        dismiss: Asset,
        offset: f32,
        mut highlight: impl FnMut(TrackedWindowKey, bool) -> f32,
    ) -> Presentation<Asset> {
        let theme = self.theme();
        let size = self.desired_size();
        let mut presentation = Presentation::new(theme.canvas.with_alpha(0.0));
        presentation.push(PresentationPrimitive::FillRoundedRect {
            bounds: PresentationRect::new(
                0.5,
                0.5,
                as_f32(size.width()) - 0.5,
                as_f32(size.height()) - 0.5,
            ),
            radius: self.scaled(theme.radii.panel),
            color: theme.chrome_overlay,
        });
        for item in self.layout().items {
            let fill = highlight(item.item.key, item.source_index == self.selected);
            self.present_item(&mut presentation, &item, dismiss.clone(), offset, fill);
        }
        presentation.with_interface_font(theme.interface_font.clone())
    }

    fn present_item(
        &self,
        presentation: &mut Presentation<Asset>,
        item: &LaidOutItem<'_, Icon<Asset>>,
        dismiss: Asset,
        offset: f32,
        fill: f32,
    ) {
        let theme = self.theme();
        let bounds = presentation_rect(item.bounds);
        let selected = item.source_index == self.selected();
        let hovered = !selected && self.item_is_hovered(item.item.key);
        if fill > 0.0 || hovered {
            let base = if hovered {
                theme.control_hover
            } else {
                theme.control_selected.with_alpha(0.0)
            };
            presentation.push(PresentationPrimitive::FillRoundedRect {
                bounds,
                radius: self.scaled(theme.radii.control),
                color: base.blend(theme.control_selected, fill),
            });
        }
        // The focus outline and close target always follow the actual selection.
        if selected {
            let inset = self.scaled(0.5);
            presentation.push(PresentationPrimitive::StrokeRoundedRect {
                bounds: PresentationRect::new(
                    bounds.left + inset,
                    bounds.top + inset,
                    bounds.right - inset,
                    bounds.bottom - inset,
                ),
                radius: self.scaled((theme.radii.control - 0.5).max(1.0)),
                width: self.scaled(1.0),
                color: theme.border_strong,
            });
        }

        let icon_bounds = PresentationRect::new(
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.top + bounds.height() * 0.62,
        );
        let content_start = presentation.primitives.len();
        self.present_artwork(presentation, item, icon_bounds);
        let label_inset = self.scaled(6.0).min(bounds.width() * 0.5);
        presentation.push(PresentationPrimitive::Text {
            value: item.item.title.clone(),
            bounds: PresentationRect::new(
                bounds.left + label_inset,
                icon_bounds.bottom - self.scaled(4.0),
                bounds.right - label_inset,
                bounds.bottom,
            ),
            style: centered_text(self.scaled(13.0), FontWeight::Normal),
            color: theme.text,
        });
        presentation.translate_y_from(content_start, offset);
        self.present_close(presentation, item, dismiss);
    }

    fn present_artwork(
        &self,
        presentation: &mut Presentation<Asset>,
        item: &LaidOutItem<'_, Icon<Asset>>,
        bounds: PresentationRect,
    ) {
        let Some(icon) = &item.item.icon else {
            presentation.push(PresentationPrimitive::Text {
                value: item
                    .item
                    .title
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
                bounds,
                style: centered_text(self.scaled(26.0), FontWeight::Semibold),
                color: self.theme().accent,
            });
            return;
        };

        let size = self.dpi.physical(38);
        let width = as_f32(size);
        let center = bounds.left.midpoint(bounds.right);
        let left = match icon {
            Icon::Raster(_) => (center - width / 2.0).round(),
            Icon::Embedded(_) => center - width / 2.0,
        };
        let top = bounds.top + self.scaled(12.0);
        let sampling = match icon {
            Icon::Raster(raster) if raster.width() == size && raster.height() == size => {
                ImageSampling::PixelAligned
            }
            Icon::Embedded(_) | Icon::Raster(_) => ImageSampling::Smooth,
        };
        presentation.push(PresentationPrimitive::Icon {
            icon: icon.clone(),
            bounds: PresentationRect::new(left, top, left + width, top + width),
            tint: self.theme().text,
            opacity: 1.0,
            sampling,
            radius: 0.0,
        });
    }

    fn present_close(
        &self,
        presentation: &mut Presentation<Asset>,
        item: &LaidOutItem<'_, Icon<Asset>>,
        dismiss: Asset,
    ) {
        if !self.close_visible(item.item.key) {
            return;
        }

        let bounds = presentation_rect(item.close);
        if self.hovered() == Some(SwitcherHitTarget::Close(item.item.key)) {
            presentation.push(PresentationPrimitive::FillRoundedRect {
                bounds,
                radius: self.scaled(self.theme().radii.compact),
                color: self.theme().control_hover,
            });
        }
        let icon_size = self.dpi.physical(14);
        presentation.push(PresentationPrimitive::Icon {
            icon: Icon::Embedded(dismiss),
            bounds: centered_rect(bounds, as_f32(icon_size)),
            tint: self.theme().text,
            opacity: 1.0,
            sampling: ImageSampling::Smooth,
            radius: 0.0,
        });
    }

    fn scaled(&self, dips: f32) -> f32 {
        as_f32(self.dpi()) * dips / 96.0
    }
}

pub struct SwitcherLayout<'a, Asset> {
    pub items: Vec<LaidOutItem<'a, Asset>>,
}

pub struct LaidOutItem<'a, Asset> {
    pub source_index: usize,
    pub item: &'a SwitcherItem<Asset>,
    pub bounds: PhysicalRect,
    pub close: PhysicalRect,
}

fn centered_text(size: f32, weight: FontWeight) -> TextStyle {
    TextStyle {
        size,
        family: lotus_ui::presentation::FontFamily::Interface,
        weight,
        horizontal: HorizontalAlignment::Center,
        vertical: VerticalAlignment::Center,
    }
}

fn presentation_rect(bounds: PhysicalRect) -> PresentationRect {
    PresentationRect::new(
        as_f32(bounds.min_x()),
        as_f32(bounds.min_y()),
        as_f32(bounds.max_x()),
        as_f32(bounds.max_y()),
    )
}

fn centered_rect(bounds: PresentationRect, size: f32) -> PresentationRect {
    let center_x = bounds.left.midpoint(bounds.right);
    let center_y = bounds.top.midpoint(bounds.bottom);
    let half = size / 2.0;
    PresentationRect::new(
        center_x - half,
        center_y - half,
        center_x + half,
        center_y + half,
    )
}

#[allow(
    clippy::cast_precision_loss,
    reason = "switcher dimensions remain below f32 exact range"
)]
const fn as_f32(value: u32) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests {
    use lotus_core::window::WindowId;

    use super::*;

    #[test]
    fn stationary_press_cannot_close_an_unrevealed_window() {
        let item = |id| SwitcherItem::<()> {
            key: TrackedWindowKey {
                id: WindowId::new(id),
                process_id: 1,
                incarnation: id,
            },
            title: String::new(),
            icon: None,
        };
        let other = item(2);
        let key = other.key;
        let mut scene = SwitcherScene::new(96, vec![item(1), other], 0).unwrap();
        let bounds = scene.hit_bounds(SwitcherHitTarget::Close(key)).unwrap();
        let x = i32::try_from(bounds.min_x() + 1).unwrap();
        let y = i32::try_from(bounds.min_y() + 1).unwrap();
        scene.pointer_press(x, y);
        scene.pointer_move(x, y);
        assert_eq!(scene.pointer_release(x, y), None);
        scene.pointer_press(x, y);
        assert_eq!(scene.pointer_release(x, y), Some(key));
    }
}
