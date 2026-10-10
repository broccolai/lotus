use lotus_media::{MediaHitTarget, MediaSessionId, MediaWidgetAction};

use super::{DockAnchor, DockHitTarget, DockLayout, DockScene, DockSize, PixelRect};

#[derive(PartialEq)]
enum HitBounds {
    Single(PixelRect),
    Metadata { artwork: PixelRect, text: PixelRect },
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
    /// Preserve pointer state across visual refreshes with stable geometry and actions.
    /// Callers must reconcile application identity before retaining indexed items.
    pub fn retain_interaction_from(&mut self, previous: &Self) {
        self.interaction = previous.interaction;
        self.reconcile_pointer_targets(&previous.pointer_targets());
    }

    pub(super) fn pointer_targets(&self) -> [Option<PointerTarget>; 2] {
        let state = self.interaction;
        if state.hovered.is_none() && state.pressed.is_none() {
            return [None, None];
        }
        let size = self.desired_size();
        let layout = self.layout(size.width(), size.height());
        [state.hovered, state.pressed]
            .map(|target| target.and_then(|target| self.pointer_target(&layout, target)))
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
        layout: &DockLayout<Asset>,
        target: DockHitTarget,
    ) -> Option<PointerTarget> {
        let bounds = match target {
            DockHitTarget::Item(index) => HitBounds::Single(
                layout
                    .items
                    .iter()
                    .find(|item| item.source_index == index)?
                    .hit_bounds,
            ),
            DockHitTarget::Jirachi if layout.launcher_button_visible => {
                HitBounds::Single(layout.jirachi_hit_bounds)
            }
            DockHitTarget::Media(MediaHitTarget::Metadata) => {
                let media = layout.media.as_ref()?;
                HitBounds::Metadata {
                    artwork: media.artwork.bounds,
                    text: media.metadata,
                }
            }
            DockHitTarget::Media(target) => HitBounds::Single(
                layout
                    .media
                    .as_ref()?
                    .controls
                    .iter()
                    .find(|control| control.target == target)?
                    .bounds,
            ),
            DockHitTarget::SystemStatus(kind) => HitBounds::Single(
                layout
                    .status_items
                    .iter()
                    .find(|item| item.kind == kind)?
                    .hit_bounds,
            ),
            DockHitTarget::ShowDesktop => HitBounds::Single(layout.show_desktop?),
            DockHitTarget::Jirachi => return None,
        };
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
