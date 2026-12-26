//! One layout picker handles both keyboard activation and passive caption hover.
use lotus_core::settings::DockSettings;
use lotus_core::tiling::Zone;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

use super::board::{Boards, Frame, Monitor, Plan, Target};
use super::preview::{self, Palette, Picker, ZONES};
use super::{Tiling, WindowTracker, drag, hover, with_live_tracked_window};
use crate::window::interaction::{
    NativeMessage, activate_exact_window, claim_keyboard_focus,
};

#[derive(Clone, Copy)]
pub(super) enum PickerEvent {
    Dismiss,
    Choose(Zone),
}

pub(super) struct LayoutPicker {
    source: Frame,
    panel: Picker,
    press: Option<usize>,
    cursor: usize,
    plan: Option<Plan>,
    preview: Option<preview::Overlay>,
    palette: Palette,
    anchor: Option<hover::Anchor>,
}

impl LayoutPicker {
    pub(super) fn open(
        source: Frame,
        palette: Palette,
        boards: &Boards,
        gaps: (u32, u32),
        anchor: Option<hover::Anchor>,
    ) -> Option<Self> {
        let display = source.display;
        let panel = Picker::at(
            display.work_area,
            display.dpi().ok()?,
            palette,
            true,
            anchor.as_ref().map(|a| a.point),
        )?;
        let first = if panel.portrait() {
            2
        } else {
            0
        };
        let mut picker = Self {
            source,
            panel,
            press: None,
            cursor: first,
            anchor,
            plan: None,
            preview: None,
            palette,
        };
        if picker.anchor.is_some() {
            return Some(picker);
        }
        picker.select(Some(first), boards, gaps)?;
        claim_keyboard_focus(picker.panel.overlay.hwnd)
            .is_owned()
            .then_some(picker)
    }

    fn select(
        &mut self,
        index: Option<usize>,
        boards: &Boards,
        gaps: (u32, u32),
    ) -> Option<()> {
        if self.panel.selected == index {
            return Some(());
        }
        if let Some(index) = index {
            self.cursor = index;
        }
        let display = self.source.display;
        self.plan = index.and_then(|i| {
            boards.plan(
                self.source,
                Monitor::new(display, gaps)?,
                Target::Fixed(ZONES[i]),
            )
        });
        if let Some(plan) = &self.plan {
            let mut preview = self
                .preview
                .take()
                .or_else(|| preview::Overlay::create(false))?;
            preview.show(plan.area.into(), display.dpi().ok()?, self.palette, None)?;
            self.preview = Some(preview);
            self.panel.raise();
            self.panel.select(index)
        } else {
            self.preview = None;
            self.panel.select(None)
        }
    }

    pub(super) fn input(
        &mut self,
        message: &NativeMessage,
        boards: &Boards,
        gaps: (u32, u32),
    ) -> Option<PickerEvent> {
        let hwnd = self.panel.overlay.hwnd;
        if unsafe { GetForegroundWindow() } != hwnd
            && (self.anchor.is_none() || !self.source.foreground())
        {
            return Some(PickerEvent::Dismiss);
        }
        if message
            .target_window()
            .is_none_or(|target| target.raw() != hwnd)
        {
            return None;
        }
        let current = self.cursor;
        let hit = || self.panel.hit(message.screen_point());
        let next = match message.id() {
            WM_KEYDOWN => match message.parameter() {
                0x1b => return Some(PickerEvent::Dismiss),
                0x0d | 0x20 => {
                    return self.panel.selected.map(|i| PickerEvent::Choose(ZONES[i]));
                }
                // Left and right travel along a row. Up and down stay
                // in the same diagram, and Tab visits all eight cells.
                0x25 if self.panel.portrait() => Some([2, 0, 5, 7, 1, 4, 1, 6][current]),
                0x27 if self.panel.portrait() => Some([1, 4, 0, 0, 5, 2, 7, 3][current]),
                0x25 => Some([5, 0, 1, 1, 2, 4, 3, 6][current]),
                0x27 => Some([1, 2, 4, 6, 5, 0, 7, 0][current]),
                0x26 | 0x28 => Some([1, 0, 3, 2, 6, 7, 4, 5][current]),
                0x09 => {
                    let backwards =
                        drag::down(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT);
                    let order = if self.panel.portrait() {
                        [2, 3, 0, 1, 4, 5, 6, 7]
                    } else {
                        [0, 1, 2, 3, 4, 5, 6, 7]
                    };
                    let index = order.iter().position(|&cell| cell == current)?;
                    Some(
                        order[(index
                            + if backwards {
                                7
                            } else {
                                1
                            })
                            % order.len()],
                    )
                }
                _ => return None,
            },
            WM_MOUSEMOVE => hit(),
            WM_LBUTTONDOWN => {
                self.press = hit();
                self.press
            }
            WM_LBUTTONUP => {
                let pressed = self.press.take();
                return hit()
                    .filter(|&i| pressed == Some(i) && self.panel.selected == pressed)
                    .map(|i| PickerEvent::Choose(ZONES[i]));
            }
            _ => return None,
        };
        self.select(next, boards, gaps)
            .is_none()
            .then_some(PickerEvent::Dismiss)
    }
}

impl Tiling {
    pub(super) fn sample_hover(
        &mut self,
        tracker: &WindowTracker,
        settings: &DockSettings,
    ) {
        if let Some(picker) = &mut self.picker {
            if let Some(anchor) = &mut picker.anchor
                && (anchor.expired(&picker.panel)
                    || Frame::read(picker.source.key) != Some(picker.source))
            {
                self.dismiss_picker(PickerEvent::Dismiss);
            }
        } else if self.drag.is_none()
            && self.pending.is_none()
            && let Some((frame, anchor)) = self.hover.sample(tracker)
        {
            self.picker = LayoutPicker::open(
                frame,
                Palette::read(settings),
                &self.boards,
                self.gaps,
                Some(anchor),
            );
        }
    }

    pub(super) fn dismiss_picker(&mut self, choice: PickerEvent) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        let frame = picker.source;
        let active = unsafe { GetForegroundWindow() } == picker.panel.overlay.hwnd;
        if !active && (picker.anchor.is_none() || !frame.foreground()) {
            return;
        }
        if Frame::read(frame.key) != Some(frame) {
            return;
        }
        if active {
            let _ = with_live_tracked_window(frame.key, activate_exact_window);
        }
        if let PickerEvent::Choose(zone) = choice
            && let Some(plan) = picker.plan
        {
            self.defer(frame, Target::Fixed(zone), plan, picker.anchor.is_none());
        }
    }
}
