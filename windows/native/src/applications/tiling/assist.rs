//! A suggestion is tied to a confirmed vacancy, never to a screen coordinate
//! alone. No automatic arrangement or activation of any suggested window.
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use lotus_core::fullscreen::ScreenRect as Rect;
use lotus_core::window::{TrackedWindowKey, WindowInfo};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_ui::geometry::{DpiScale, PhysicalRect, physical_rect};
use lotus_ui::icon::Icon;
use lotus_ui::presentation::{
    FontFamily, FontWeight, HorizontalAlignment, ImageSampling, Presentation,
    PresentationPrimitive as Primitive, PresentationRect as Bounds, TextStyle,
    VerticalAlignment,
};
use lotus_ui::theme::Theme;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, SW_SHOWNOACTIVATE, ShowWindow, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
};

use super::board::{Boards, Frame, Monitor, Plan, Target};
use super::preview::Overlay;
use super::{TilingContext, drag};
use crate::WindowHandle;
use crate::graphics::surface::{FrameResult, PopupSurface, SurfaceSize};
use crate::window::backdrop;
use crate::window::display::ScreenArea;
use crate::window::dwm_thumbnail::DwmThumbnailHost;
use crate::window::interaction::{NativeMessage, claim_keyboard_focus};

const PAD: u32 = 8;
const ROW: u32 = 52;
const STEP: u32 = ROW + 4;

pub(super) struct Offer {
    placed: TrackedWindowKey,
    expected: Rect,
    slot: Rect,
    keyboard: bool,
    since: Instant,
    cancel: u32,
    panel: Option<Panel>,
}

pub(super) enum Outcome {
    Wait,
    Dismiss,
    Select(Box<(Frame, Target, Plan)>),
}

impl Offer {
    pub fn new(
        placed: TrackedWindowKey,
        expected: Rect,
        slot: Rect,
        keyboard: bool,
    ) -> Self {
        Self {
            placed,
            expected,
            slot,
            keyboard,
            since: Instant::now(),
            cancel: drag::ESCAPES.load(Ordering::Relaxed),
            panel: None,
        }
    }

    pub fn input(
        &mut self,
        message: &NativeMessage,
        heartbeat: bool,
        boards: &Boards,
        windows: &[WindowInfo],
        context: &TilingContext<'_>,
    ) -> Outcome {
        if self.cancel != drag::ESCAPES.load(Ordering::Relaxed)
            || context.graphics.ready().is_none()
        {
            return Outcome::Dismiss;
        }
        let Some(panel) = &mut self.panel else {
            if !heartbeat {
                return Outcome::Wait;
            }
            if self.since.elapsed() > Duration::from_millis(550) {
                return Outcome::Dismiss;
            }
            let Some(source) = Frame::read(self.placed).filter(|f| f.foreground()) else {
                return Outcome::Dismiss;
            };
            if source.visible != self.expected {
                return Outcome::Wait;
            }
            let Some((monitor, slot)) = boards.vacancy(source) else {
                return Outcome::Dismiss;
            };
            if slot != self.slot {
                return Outcome::Dismiss;
            }
            let Some(mut panel) =
                Panel::new(source, monitor, slot, boards, windows, context)
            else {
                return Outcome::Dismiss;
            };
            if self.keyboard
                && source.foreground()
                && claim_keyboard_focus(panel.overlay.hwnd).is_owned()
            {
                panel.keyboard = true;
                panel.selected = Some(0);
                if panel.draw().is_none() {
                    self.panel = Some(panel);
                    return Outcome::Dismiss;
                }
            }
            self.panel = Some(panel);
            return Outcome::Wait;
        };

        let active = panel.active();
        if panel.generation != context.graphics.generation()
            || !(active || panel.source.foreground())
        {
            return Outcome::Dismiss;
        }
        if heartbeat
            && (Frame::read(self.placed) != Some(panel.source)
                || boards.vacancy(panel.source) != Some((panel.monitor, self.slot))
                || drag::down(VK_RBUTTON)
                || drag::down(VK_LBUTTON)
                    && drag::cursor().and_then(|p| panel.hit(p)).is_none()
                || (!active && self.since.elapsed() > Duration::from_secs(8)))
        {
            return Outcome::Dismiss;
        }
        if message
            .target_window()
            .is_none_or(|w| w.raw() != panel.overlay.hwnd)
        {
            return Outcome::Wait;
        }
        let index = match panel.event(message) {
            Ok(Some(i)) => i,
            Ok(None) => return Outcome::Wait,
            Err(()) => return Outcome::Dismiss,
        };
        let frame = panel.choices[index].frame;
        if Frame::read(frame.key) != Some(frame)
            || boards.owns(frame.key)
            || Frame::read(self.placed) != Some(panel.source)
            || boards.vacancy(panel.source) != Some((panel.monitor, self.slot))
        {
            return Outcome::Dismiss;
        }
        let target = Target::Split((
            self.slot.left.midpoint(self.slot.right),
            self.slot.top.midpoint(self.slot.bottom),
        ));
        match boards.plan(frame, panel.monitor, target) {
            Some(plan) if plan.area == self.slot => {
                Outcome::Select(Box::new((frame, target, plan)))
            }
            _ => Outcome::Dismiss,
        }
    }

    pub fn return_target(&self) -> Option<TrackedWindowKey> {
        self.panel
            .as_ref()
            .filter(|panel| {
                panel.active() && Frame::read(self.placed) == Some(panel.source)
            })
            .map(|_| self.placed)
    }
}

struct Choice {
    frame: Frame,
    title: String,
}

// Drop DWM registrations before the destination HWND.
struct Panel {
    previews: DwmThumbnailHost,
    surface: PopupSurface,
    overlay: Overlay,
    source: Frame,
    monitor: Monitor,
    choices: Vec<Choice>,
    area: ScreenArea,
    dpi: DpiScale,
    theme: Theme,
    generation: u64,
    keyboard: bool,
    first: usize,
    rows: usize,
    selected: Option<usize>,
    press: Option<usize>,
}

impl Panel {
    fn new(
        source: Frame,
        monitor: Monitor,
        slot: Rect,
        boards: &Boards,
        windows: &[WindowInfo],
        context: &TilingContext<'_>,
    ) -> Option<Self> {
        let origin = (source.display.bounds.left, source.display.bounds.top);
        let choices: Vec<_> = windows
            .iter()
            .filter(|w| {
                !w.taskbar_suppressed
                    && w.key() != source.key
                    && w.display_origin == Some(origin)
                    && !boards.owns(w.key())
            })
            .filter_map(|w| {
                let frame = Frame::read(w.key())?;
                if frame.display != source.display {
                    return None;
                }
                let title = if w.title.trim().is_empty() {
                    w.executable_path
                        .file_stem()?
                        .to_string_lossy()
                        .into_owned()
                } else {
                    w.title.chars().take(180).collect()
                };
                Some(Choice { frame, title })
            })
            .collect();
        let dpi = DpiScale::from_system(monitor.dpi);
        let (area, rows) = panel_layout(slot.into(), dpi, choices.len())?;
        let overlay = Overlay::popup(area)?;
        let window = WindowHandle::from_raw(overlay.hwnd);
        let size = SurfaceSize::new(
            area.width().try_into().ok()?,
            area.height().try_into().ok()?,
        )?;
        let surface = PopupSurface::create(context.graphics.ready()?, window, size).ok()?;
        let mut theme = context.theme.clone();
        if !backdrop::apply_context_menu_settings(window, context.settings) {
            theme = theme.with_material_opacity(1.0);
        }
        let mut panel = Self {
            previews: DwmThumbnailHost::new(window),
            surface,
            overlay,
            source,
            monitor,
            choices,
            area,
            dpi,
            theme,
            generation: context.graphics.generation(),
            keyboard: false,
            first: 0,
            rows,
            selected: None,
            press: None,
        };
        panel.draw()?;
        let _ = unsafe { ShowWindow(panel.overlay.hwnd, SW_SHOWNOACTIVATE) };
        Some(panel)
    }

    fn active(&self) -> bool {
        unsafe { GetForegroundWindow() == self.overlay.hwnd }
    }

    fn hit(&self, (x, y): (i32, i32)) -> Option<usize> {
        let pad = self.dpi.physical_i32(PAD);
        if !(self.area.left + pad..self.area.right - pad).contains(&x)
            || !(self.area.top + pad..self.area.bottom - pad).contains(&y)
        {
            return None;
        }
        let offset = y - self.area.top - pad;
        // The four-DIP row gap is outside both hit targets.
        let step = self.dpi.physical_i32(STEP);
        (offset % step < self.dpi.physical_i32(ROW))
            .then_some(self.first + usize::try_from(offset / step).ok()?)
    }

    fn event(&mut self, message: &NativeMessage) -> Result<Option<usize>, ()> {
        let hit = self.hit(message.screen_point());
        let count = self.choices.len();
        let current = self.selected.unwrap_or(self.first);
        let next = match message.id() {
            WM_LBUTTONDOWN => {
                self.press = hit;
                hit
            }
            WM_LBUTTONUP => {
                let pressed = self.press.take();
                return Ok(hit.filter(|i| Some(*i) == pressed));
            }
            WM_MOUSEMOVE => hit,
            WM_MOUSEWHEEL => {
                self.press = None;
                let up = message.parameter() & 0x8000_0000 == 0;
                Some(if up {
                    current.saturating_sub(1)
                } else {
                    (current + 1).min(count - 1)
                })
            }
            WM_KEYDOWN => match message.parameter() {
                0x25 | 0x26 => Some((current + count - 1) % count),
                0x09 | 0x27 | 0x28 => {
                    Some(self.selected.map_or(self.first, |_| (current + 1) % count))
                }
                // Holding Enter on the layout picker must not choose a second window.
                0x0d | 0x20 if message.data() & (1 << 30) != 0 => return Ok(None),
                0x0d | 0x20 => return Ok(self.selected),
                _ => return Err(()),
            },
            _ => return Ok(None),
        };
        let keyboard = message.id() == WM_KEYDOWN;
        if self.selected != next || self.keyboard != keyboard {
            self.keyboard = keyboard;
            self.selected = next;
            if let Some(i) = next {
                self.first = self.first.min(i).max((i + 1).saturating_sub(self.rows));
            }
            self.draw().ok_or(())?;
        }
        Ok(None)
    }

    fn draw(&mut self) -> Option<()> {
        let dpi = self.dpi;
        let px = |n| dpi.physical(n);
        let rows = &self.choices[self.first..self.first + self.rows];
        let previews: Vec<_> = rows
            .iter()
            .zip(0u32..)
            .map(|(c, i)| {
                let (w, h) = fit(c.frame.visible.into(), px(64), px(40));
                (
                    c.frame.key,
                    physical_rect(
                        px(16) + (px(64) - w) / 2,
                        px(PAD) + i * px(STEP) + (px(ROW) - h) / 2,
                        w,
                        h,
                    ),
                )
            })
            .collect();
        self.previews.reconcile(&previews);
        let scene = self.presentation(&previews);
        match self.surface.render_scene(&scene).ok()? {
            FrameResult::Presented { .. } => Some(()),
            FrameResult::TargetRecreated => matches!(
                self.surface.render_scene(&scene).ok()?,
                FrameResult::Presented { .. }
            )
            .then_some(()),
        }
    }

    #[allow(
        clippy::cast_precision_loss,
        reason = "popup coordinates are bounded by the work area"
    )]
    fn presentation(
        &self,
        previews: &[(TrackedWindowKey, PhysicalRect)],
    ) -> Presentation<EmbeddedIcon> {
        let theme = &self.theme;
        let px = |n| self.dpi.physical(n) as f32;
        let scale = self.dpi.dpi() as f32 / 96.0;
        let width = self.area.width() as f32;
        let mut scene = Presentation::new(theme.canvas.with_alpha(0.0))
            .with_interface_font(theme.interface_font.clone());
        scene.push(Primitive::FillRoundedRect {
            bounds: Bounds::new(0.0, 0.0, width, self.area.height() as f32),
            radius: theme.radii.compact * scale,
            color: theme.chrome_overlay,
        });
        for (index, &(key, thumbnail)) in previews.iter().enumerate() {
            let top = px(PAD) + index as f32 * px(STEP);
            let bottom = top + px(ROW);
            let selected = self.selected == Some(self.first + index);
            if selected {
                let bounds = Bounds::new(px(PAD), top, width - px(PAD), bottom);
                let radius = theme.radii.control * scale;
                scene.push(Primitive::FillRoundedRect {
                    bounds,
                    radius,
                    color: if self.keyboard {
                        theme.control_selected
                    } else {
                        theme.control_hover
                    },
                });
                if self.keyboard {
                    scene.push(Primitive::StrokeRoundedRect {
                        bounds,
                        radius,
                        width: scale,
                        color: theme.accent_soft,
                    });
                }
            }
            if !self.previews.presented(key, thumbnail) {
                let y = top + (px(ROW) - px(22)) / 2.0;
                scene.push(Primitive::Icon {
                    icon: Icon::Embedded(EmbeddedIcon::Desktop),
                    bounds: Bounds::new(px(37), y, px(59), y + px(22)),
                    tint: theme.text_muted,
                    opacity: 1.0,
                    sampling: ImageSampling::Smooth,
                    radius: 0.0,
                });
            }
            scene.push(Primitive::EllipsizedText {
                value: self.choices[self.first + index].title.clone(),
                bounds: Bounds::new(px(92), top, width - px(20), bottom),
                style: TextStyle {
                    size: lotus_dock::popup::LABEL_SIZE_DIP * scale,
                    family: FontFamily::Interface,
                    weight: FontWeight::Normal,
                    horizontal: HorizontalAlignment::Leading,
                    vertical: VerticalAlignment::Center,
                },
                color: theme.text,
            });
        }
        scene
    }
}

fn panel_layout(
    slot: ScreenArea,
    dpi: DpiScale,
    count: usize,
) -> Option<(ScreenArea, usize)> {
    let px = |n| dpi.physical_i32(n);
    let width = px(304).min(slot.width() - px(16));
    let extra = slot.height() - px(16) - 2 * px(PAD) - px(ROW);
    if extra < 0 {
        return None;
    }
    let rows = count
        .min(5)
        .min(1 + usize::try_from(extra / px(STEP)).ok()?);
    if rows == 0 || width < px(208) {
        return None;
    }
    let height = 2 * px(PAD) + i32::try_from(rows - 1).ok()? * px(STEP) + px(ROW);
    let (left, top) = slot.centered_origin(width, height);
    Some((
        ScreenArea {
            left,
            top,
            right: left + width,
            bottom: top + height,
        },
        rows,
    ))
}

fn fit(source: ScreenArea, w: u32, h: u32) -> (u32, u32) {
    let sw = u64::from(source.width().cast_unsigned().max(1));
    let sh = u64::from(source.height().cast_unsigned().max(1));
    (
        u32::try_from(u64::from(h) * sw / sh)
            .unwrap_or(w)
            .clamp(1, w),
        u32::try_from(u64::from(w) * sh / sw)
            .unwrap_or(h)
            .clamp(1, h),
    )
}
