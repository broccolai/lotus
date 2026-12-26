use lotus_media::{MediaHitTarget, MediaSessionId, MediaWidgetAction};

use super::{DockAnchor, DockHitTarget, DockLayout, DockScene, DockSize, PixelRect};

#[derive(Clone, Copy, Debug, PartialEq)]
enum HitBounds {
    Single(PixelRect),
    Metadata { artwork: PixelRect, text: PixelRect },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct HitRegion {
    target: DockHitTarget,
    bounds: HitBounds,
}

impl HitRegion {
    fn single(target: DockHitTarget, rect: PixelRect) -> Self {
        Self {
            target,
            bounds: HitBounds::Single(rect),
        }
    }

    fn contains(&self, x: u32, y: u32) -> bool {
        match self.bounds {
            HitBounds::Single(rect) => rect.contains(x, y),
            HitBounds::Metadata { artwork, text } => {
                artwork.contains(x, y) || text.contains(x, y)
            }
        }
    }
}

impl<Asset> DockLayout<Asset> {
    // Keep the same priority as drawing, skipping items in their exit animation.
    pub(super) fn hit_regions(&self) -> Vec<HitRegion> {
        let mut regions =
            Vec::with_capacity(self.items.len() + self.status_items.len() + 6);
        if self.launcher_button_visible {
            regions.push(HitRegion::single(
                DockHitTarget::Jirachi,
                self.jirachi_hit_bounds,
            ));
        }
        if let Some(media) = &self.media {
            regions.push(HitRegion {
                target: DockHitTarget::Media(MediaHitTarget::Metadata),
                bounds: HitBounds::Metadata {
                    artwork: media.artwork.bounds,
                    text: media.metadata,
                },
            });
            for control in &media.controls {
                regions.push(HitRegion::single(
                    DockHitTarget::Media(control.target),
                    control.bounds,
                ));
            }
        }
        for item in &self.status_items {
            regions.push(HitRegion::single(
                DockHitTarget::SystemStatus(item.kind),
                item.hit_bounds,
            ));
        }
        if let Some(rect) = self.show_desktop {
            regions.push(HitRegion::single(DockHitTarget::ShowDesktop, rect));
        }
        for item in self.items.iter().rev() {
            if !item.exiting && item.hit_bounds.width != 0 {
                regions.push(HitRegion::single(
                    DockHitTarget::Item(item.source_index),
                    item.hit_bounds,
                ));
            }
        }
        regions
    }
}

#[derive(PartialEq)]
pub(super) struct PointerTarget {
    dpi: u32,
    anchor: DockAnchor,
    size: DockSize,
    bounds: HitBounds,
    media: Option<(MediaSessionId, String, MediaWidgetAction)>,
}

impl<Asset: Clone> DockScene<Asset> {
    // Only a presented frame may publish targets. An invalidated scene has
    // no clickable items until its next successful paint.
    fn hit_regions(&self) -> std::cell::Ref<'_, [HitRegion]> {
        std::cell::Ref::map(self.hit_regions.borrow(), |regions| {
            regions.as_deref().unwrap_or_default()
        })
    }

    pub fn commit_frame(&self, hits: super::FrameHits) {
        self.hit_regions.replace(Some(hits.0));
    }

    pub fn painted_buttons(&self, mut visit: impl FnMut(usize, PixelRect)) {
        if let Some(regions) = self.hit_regions.borrow().as_ref() {
            for region in regions {
                if let (DockHitTarget::Item(index), HitBounds::Single(bounds)) =
                    (region.target, region.bounds)
                {
                    visit(index, bounds);
                }
            }
        }
    }

    pub(super) fn painted_icon_left(&self, source: usize) -> Option<u32> {
        let region = self
            .hit_regions()
            .iter()
            .find(|region| region.target == DockHitTarget::Item(source))
            .copied()?;
        let HitBounds::Single(bounds) = region.bounds else {
            return None;
        };
        Some(
            bounds
                .left
                .saturating_add(bounds.width.saturating_sub(self.icon_size_pixels()) / 2),
        )
    }

    pub fn hit_test(&self, x: u32, y: u32) -> Option<DockHitTarget> {
        self.hit_regions()
            .iter()
            .find(|r| r.contains(x, y))
            .map(|r| r.target)
    }

    pub fn popup_target(&self, x: u32, y: u32) -> Option<(DockHitTarget, u32)> {
        let region = self
            .hit_regions()
            .iter()
            .find(|r| r.contains(x, y))
            .copied()?;
        let HitBounds::Single(rect) = region.bounds else {
            return None;
        };
        match region.target {
            DockHitTarget::Jirachi | DockHitTarget::Item(_) => {
                Some((region.target, rect.left.saturating_add(rect.width / 2)))
            }
            _ => None,
        }
    }

    /// Preserve pointer state across visual refreshes with stable geometry and actions.
    /// Callers must reconcile application identity before retaining indexed items.
    pub fn retain_interaction_from(&mut self, previous: &Self) {
        self.interaction = previous.interaction;
        self.reconcile_pointer_targets(&previous.pointer_targets());
        self.drag = previous.drag.filter(|drag| {
            self.interaction.pressed == Some(DockHitTarget::Item(drag.source_index))
        });
    }

    pub(super) fn pointer_targets(&self) -> [Option<PointerTarget>; 2] {
        let state = self.interaction;
        if state.hovered.is_none() && state.pressed.is_none() {
            return [None, None];
        }
        // Compare model slots across a refresh. The previous frame may have a
        // lifted icon or moving neighbours, while the new scene has yet to paint.
        let size = self.desired_size();
        let slots = self.layout(size.width(), size.height()).hit_regions();
        [state.hovered, state.pressed]
            .map(|target| target.and_then(|target| self.pointer_target(target, &slots)))
    }

    pub(super) fn reconcile_pointer_targets(
        &mut self,
        previous: &[Option<PointerTarget>; 2],
    ) -> bool {
        let current = self.pointer_targets();
        let [hovered, pressed] = std::array::from_fn(|index| {
            previous[index].is_some() && previous[index] == current[index]
        });
        let mut changed = false;
        if !hovered {
            changed |= self.set_hovered(None);
        }
        if !pressed {
            changed |= self.set_pressed(None);
        }
        changed
    }

    fn pointer_target(
        &self,
        target: DockHitTarget,
        slots: &[HitRegion],
    ) -> Option<PointerTarget> {
        let bounds = slots.iter().find(|r| r.target == target)?.bounds;
        let media = if let DockHitTarget::Media(target) = target {
            let media = self.media.as_ref()?;
            let action = match target {
                MediaHitTarget::Metadata if !media.source_id.is_empty() => {
                    MediaWidgetAction::FocusSource
                }
                _ => media.controls.action(media.playback, target)?,
            };
            Some((media.session, media.source_id.clone(), action))
        } else {
            None
        };
        Some(PointerTarget {
            dpi: self.dpi(),
            anchor: self.anchor(),
            size: self.desired_size(),
            bounds,
            media,
        })
    }
}
