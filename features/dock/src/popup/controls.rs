use lotus_ui::presentation::{
    FontFamily, FontWeight, HorizontalAlignment, Presentation, PresentationPrimitive,
    PresentationRect, TextStyle, VerticalAlignment,
};

use super::{
    DockPopup, NonZeroPhysicalSize, PopupAction, PopupEntry, PopupIcon, PopupKind,
    PopupSymbol, physical_rect,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VolumeAction {
    Lower,
    Mute,
    Raise,
    Set(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Volume(VolumeAction),
    Mixer,
}

#[derive(Default)]
pub(super) struct Panel {
    level: Option<f32>,
    muted: bool,
    drag: Option<u8>,
}

pub(super) const CONTROLS: [(Control, &str); 2] = [
    (Control::Volume(VolumeAction::Mute), "Mute"),
    (Control::Mixer, "Volume mixer"),
];

fn control_style() -> TextStyle {
    TextStyle {
        size: 13.,
        family: FontFamily::Interface,
        weight: FontWeight::Normal,
        horizontal: HorizontalAlignment::Leading,
        vertical: VerticalAlignment::Center,
    }
}
const TRACK_START: u32 = 54;
const TRACK_END: u32 = 208;

impl<Asset: Clone> DockPopup<Asset> {
    pub fn controls(dpi: u32) -> Option<Self> {
        let mut scene = Self::system(dpi)?;
        scene.kind = PopupKind::Controls(Panel::default());
        Some(scene)
    }

    pub fn update_volume(&mut self, value: Option<(f32, bool)>) {
        if let PopupKind::Controls(panel) = &mut self.kind {
            panel.muted = value.is_some_and(|(_, muted)| muted);
            panel.level = value.map(|(v, _)| v.clamp(0., 1.));
        }
    }

    // Preview while captured. Send just the final value to the audio worker.
    pub fn begin_volume_drag(&mut self, x: i32, y: i32) -> bool {
        if !matches!(self.kind, PopupKind::Controls(_)) {
            return false;
        }
        let px = |n| self.scale.physical_i32(n);
        if !(px(44)..px(218)).contains(&x) || !(px(8)..px(44)).contains(&y) {
            return false;
        }
        if let PopupKind::Controls(panel) = &mut self.kind {
            panel.drag = Some(0);
        }
        self.pointer_left();
        self.drag_volume(x);
        true
    }

    pub fn drag_volume(&mut self, x: i32) -> bool {
        let PopupKind::Controls(panel) = &mut self.kind else {
            return false;
        };
        let Some(current) = &mut panel.drag else {
            return false;
        };
        let start = self.scale.physical_i32(TRACK_START);
        let end = self.scale.physical_i32(TRACK_END);
        let span = i64::from((end - start).max(1));
        let offset = i64::from(x.clamp(start, end) - start);
        *current = u8::try_from((offset * 100 + span / 2) / span).unwrap_or(100);
        true
    }

    pub fn end_volume_drag(&mut self, release: Option<i32>) -> Option<PopupAction> {
        if let Some(x) = release {
            self.drag_volume(x);
        }
        let PopupKind::Controls(panel) = &mut self.kind else {
            return None;
        };
        let value = panel.drag.take()?;
        release?;
        panel.level = Some(f32::from(value) / 100.);
        Some(PopupAction::Control(Control::Volume(VolumeAction::Set(
            value,
        ))))
    }

    pub(super) fn controls_size(&self) -> NonZeroPhysicalSize {
        NonZeroPhysicalSize::new(self.scale.physical(308), self.scale.physical(52))
            .expect("nonzero volume flyout")
    }

    pub(super) fn control_entries(&self, panel: &Panel) -> Vec<PopupEntry<Asset>> {
        CONTROLS
            .into_iter()
            .enumerate()
            .map(|(i, (action, label))| {
                let (x, y, w, h) = match action {
                    Control::Volume(_) => (8, 8, 36, 36),
                    Control::Mixer => (264, 8, 36, 36),
                };
                let px = |n| self.scale.physical(n);
                let label = if action == Control::Volume(VolumeAction::Mute) && panel.muted
                {
                    "Unmute"
                } else {
                    label
                };
                PopupEntry {
                    action: PopupAction::Control(action),
                    label: label.into(),
                    icon: PopupIcon::Symbol(match action {
                        Control::Mixer => PopupSymbol::Mixer,
                        Control::Volume(_) if panel.muted => PopupSymbol::Muted,
                        Control::Volume(_) => PopupSymbol::Volume,
                    }),
                    bounds: physical_rect(
                        px(x),
                        px(y),
                        px(x + w) - px(x),
                        px(y + h) - px(y),
                    ),
                    preview: None,
                    close: None,
                    active: false,
                    highlighted: self.highlighted(i),
                    close_highlighted: false,
                }
            })
            .collect()
    }

    pub(super) fn present_volume(&self, out: &mut Presentation<Asset>, panel: &Panel) {
        let s = |n| self.scale_f32(n);
        let t = self.theme();
        let level = panel.drag.map(|v| f32::from(v) / 100.).or(panel.level);
        let left = super::presentation::as_f32(self.scale.physical(TRACK_START));
        let right = super::presentation::as_f32(self.scale.physical(TRACK_END));
        let fill = |end, color| PresentationPrimitive::FillRoundedRect {
            bounds: PresentationRect::new(left, s(23.), end, s(29.)),
            radius: s(3.),
            color,
        };
        out.push(fill(right, t.border_strong));
        if let Some(v) = level {
            let end = left + v * (right - left);
            let color = if panel.muted {
                t.text_muted
            } else {
                t.accent
            };
            if v > 0. {
                out.push(fill(end, color));
            }
            out.push(PresentationPrimitive::FillRoundedRect {
                bounds: PresentationRect::new(end - s(7.), s(19.), end + s(7.), s(33.)),
                radius: s(7.),
                color: t.text,
            });
        }
        out.push(PresentationPrimitive::Text {
            value: level.map_or_else(|| "—".into(), |v| format!("{:.0}%", v * 100.)),
            bounds: PresentationRect::new(s(218.), s(8.), s(258.), s(44.)),
            style: TextStyle {
                size: s(13.),
                weight: FontWeight::Normal,
                horizontal: HorizontalAlignment::Center,
                ..control_style()
            },
            color: if panel.muted {
                t.text_muted
            } else {
                t.text
            },
        });
    }

    pub fn volume_step(&self, up: bool) -> Option<PopupAction> {
        let PopupKind::Controls(panel) = &self.kind else {
            return None;
        };
        let step = if up {
            VolumeAction::Raise
        } else {
            VolumeAction::Lower
        };
        panel
            .drag
            .is_none()
            .then_some(PopupAction::Control(Control::Volume(step)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_uses_release_position_and_discards_cancelled_drags() {
        for dpi in [96, 120, 144, 168, 192] {
            let mut scene = DockPopup::<()>::controls(dpi).unwrap();
            let px = |n| scene.scale.physical_i32(n);
            let (x, y) = (px(131), px(26));
            assert!(scene.begin_volume_drag(x, y));
            assert!(scene.drag_volume(0));
            assert!(scene.volume_step(true).is_none());
            assert_eq!(scene.end_volume_drag(None), None);
            assert_eq!(scene.end_volume_drag(Some(x)), None);
            assert_eq!(
                scene.volume_step(true),
                Some(PopupAction::Control(Control::Volume(VolumeAction::Raise)))
            );
            for (end, expected) in [(-1, 0), (x, 50), (1000, 100)] {
                assert!(scene.begin_volume_drag(x, y));
                assert_eq!(
                    scene.end_volume_drag(Some(end)),
                    Some(PopupAction::Control(Control::Volume(VolumeAction::Set(
                        expected
                    ))))
                );
            }
        }
    }

    #[test]
    fn control_targets_match_keyboard_order_and_fit_at_fractional_dpi() {
        for dpi in [96, 120, 144, 168, 192] {
            let mut scene = DockPopup::<()>::controls(dpi).unwrap();
            scene.update_volume(Some((0.5, true)));
            assert_eq!(scene.entries()[0].label, "Unmute");
            assert!(scene.selected_action().is_none());
            let size = scene.desired_size();
            for entry in scene.entries() {
                let rect = entry.bounds;
                assert!(rect.max_x() <= size.width() && rect.max_y() <= size.height());
                scene.move_selection(true);
                assert_eq!(scene.selected_action(), Some(entry.action.clone()));
                assert_eq!(
                    scene.pointer_action(
                        i32::try_from(rect.min_x() + 1).unwrap(),
                        i32::try_from(rect.min_y() + 1).unwrap()
                    ),
                    Some(entry.action)
                );
            }
            let _ = scene.presentation(|_| ());
        }
    }
}
