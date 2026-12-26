//! Interactive pickers and click-through previews share a layered surface. The
//! memory DC and DIB only live for the duration of a target change.
use lotus_core::settings::DockSettings;
use lotus_core::tiling::Zone;
use lotus_core::window::TrackedWindowKey;
use lotus_ui::geometry::DpiScale;
use tiny_skia::{BlendMode, FillRule, Paint, PathBuilder, PixmapMut, Transform};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP,
    HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, HWND_TOPMOST, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WINDOW_EX_STYLE,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use crate::WindowHandle;
use crate::window::backdrop;
use crate::window::display::ScreenArea;

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub accent: u32,
    pub base: u32,
    pub foreground: u32,
    pub radius: u32,
    acrylic: Option<u32>,
}

impl Palette {
    pub fn blend(self, color: u32, percent: u32) -> u32 {
        let channel = |shift: u32| {
            (((self.base >> shift) & 255) * (100 - percent)
                + ((color >> shift) & 255) * percent)
                / 100
        };
        channel(16) << 16 | channel(8) << 8 | channel(0)
    }

    pub fn read(settings: &DockSettings) -> Self {
        let color = |s: &str| {
            s.trim()
                .strip_prefix('#')
                .and_then(|hex| hex.get(..6))
                .and_then(|rgb| u32::from_str_radix(rgb, 16).ok())
                .unwrap_or_default()
        };
        Self {
            accent: color(&settings.accent_color),
            base: color(&settings.background_color),
            foreground: color(&settings.foreground_color),
            radius: settings.corner_radius,
            acrylic: backdrop::preview_tint(settings),
        }
    }
}

pub(super) struct Overlay {
    pub hwnd: HWND,
    area: Option<ScreenArea>,
}

impl Overlay {
    pub fn create(interactive: bool) -> Option<Self> {
        let flags = if interactive {
            WS_EX_LAYERED
        } else {
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE
        };
        Self::window(interactive, flags, None)
    }

    // A composition popup needs a transparent backing, not the opaque
    // WM_PAINT background of the stock STATIC class.
    pub fn popup(area: ScreenArea) -> Option<Self> {
        Self::window(true, WS_EX_NOREDIRECTIONBITMAP, Some(area))
    }

    fn window(
        interactive: bool,
        flags: WINDOW_EX_STYLE,
        area: Option<ScreenArea>,
    ) -> Option<Self> {
        let style = if interactive {
            WS_POPUP
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                    windows::Win32::System::SystemServices::SS_NOTIFY.0,
                )
        } else {
            WS_POPUP
        };
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | flags,
                w!("STATIC"),
                None,
                style,
                area.map_or(0, |r| r.left),
                area.map_or(0, |r| r.top),
                area.map_or(0, ScreenArea::width),
                area.map_or(0, ScreenArea::height),
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        Some(Self { hwnd, area: None })
    }

    pub fn draw(
        &mut self,
        area: ScreenArea,
        draw: impl FnOnce(&mut PixmapMut<'_>),
    ) -> Option<()> {
        paint(self.hwnd, area, draw)?;
        if self.area.is_none() {
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNOACTIVATE) };
        }
        self.area = Some(area);
        Some(())
    }

    pub fn show(
        &mut self,
        area: ScreenArea,
        dpi: DpiScale,
        palette: Palette,
        dragged: Option<TrackedWindowKey>,
    ) -> Option<()> {
        if self.area == Some(area) {
            return Some(());
        }
        paint(self.hwnd, area, |image| {
            let r = dpi.physical(palette.radius);
            let s = dpi.physical(2);
            let w = image.width();
            let h = image.height();
            round(image, [0, 0, w, h], r, palette.accent, 194);
            round(
                image,
                [s, s, w - 2 * s, h - 2 * s],
                r.saturating_sub(s),
                palette.accent,
                if palette.acrylic.is_some() {
                    32
                } else {
                    42
                },
            );
        })?;
        if let Some(tint) = palette.acrylic {
            backdrop::apply_preview_acrylic(
                WindowHandle::from_raw(self.hwnd),
                palette.radius,
                tint,
            );
        }
        // Keep the moving window sharp. The keyboard and hover pickers
        // preview above the source, which may still occupy the entire zone.
        let after = match dragged {
            Some(key) => super::with_live_tracked_window(key, |hwnd| {
                (unsafe { GetForegroundWindow() } == hwnd).then_some(hwnd)
            })??,
            None => HWND_TOPMOST,
        };
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE
                    | SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOOWNERZORDER
                    | SWP_SHOWWINDOW,
            )
        }
        .ok()?;
        self.area = Some(area);
        Some(())
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

#[allow(
    clippy::cast_precision_loss,
    reason = "coordinates are bounded by the display"
)]
fn round(image: &mut PixmapMut<'_>, bounds: [u32; 4], radius: u32, rgb: u32, alpha: u8) {
    let [x, y, w, h] = bounds.map(|p| p as f32);
    let curve = (radius as f32).min(w / 2.).min(h / 2.);
    let mut path = PathBuilder::new();
    path.move_to(x + curve, y);
    path.line_to(x + w - curve, y);
    path.quad_to(x + w, y, x + w, y + curve);
    path.line_to(x + w, y + h - curve);
    path.quad_to(x + w, y + h, x + w - curve, y + h);
    path.line_to(x + curve, y + h);
    path.quad_to(x, y + h, x, y + h - curve);
    path.line_to(x, y + curve);
    path.quad_to(x, y, x + curve, y);
    path.close();
    let mut brush = Paint {
        blend_mode: BlendMode::Source,
        ..Default::default()
    };
    let [blue, green, red, _] = rgb.to_le_bytes();
    brush.set_color_rgba8(blue, green, red, alpha);
    if let Some(shape) = path.finish() {
        image.fill_path(
            &shape,
            &brush,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub(super) const ZONES: [Zone; 8] = [
    Zone::Left,
    Zone::Right,
    Zone::Top,
    Zone::Bottom,
    Zone::TopLeft,
    Zone::TopRight,
    Zone::BottomLeft,
    Zone::BottomRight,
];

pub(super) struct Picker {
    pub overlay: Overlay,
    pub area: ScreenArea,
    pub work: ScreenArea,
    cells: [[u32; 4]; 8],
    pub dpi: DpiScale,
    palette: Palette,
    pub selected: Option<usize>,
}

impl Picker {
    pub fn new(
        work: ScreenArea,
        dpi: DpiScale,
        palette: Palette,
        interactive: bool,
    ) -> Option<Self> {
        Self::at(work, dpi, palette, interactive, None)
    }

    pub fn at(
        work: ScreenArea,
        dpi: DpiScale,
        palette: Palette,
        interactive: bool,
        anchor: Option<(i32, i32)>,
    ) -> Option<Self> {
        let area = picker_bounds(work, dpi, anchor)?;
        let cells = picker_cells(dpi, work.height() > work.width());
        let mut picker = Self {
            overlay: Overlay::create(interactive)?,
            area,
            work,
            cells,
            dpi,
            palette,
            selected: None,
        };
        picker.draw()?;
        Some(picker)
    }

    pub fn portrait(&self) -> bool {
        self.work.height() > self.work.width()
    }

    pub fn hit(&self, (x, y): (i32, i32)) -> Option<usize> {
        let x = u32::try_from(x.checked_sub(self.area.left)?).ok()?;
        let y = u32::try_from(y.checked_sub(self.area.top)?).ok()?;
        self.cells
            .iter()
            .position(|&[l, t, w, h]| (l..l + w).contains(&x) && (t..t + h).contains(&y))
    }

    pub fn select(&mut self, index: Option<usize>) -> Option<()> {
        if index != self.selected {
            self.selected = index;
            self.draw()?;
        }
        Some(())
    }

    pub fn raise(&self) {
        let _ = unsafe {
            SetWindowPos(
                self.overlay.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
            )
        };
    }

    fn draw(&mut self) -> Option<()> {
        self.overlay.draw(self.area, |image| {
            paint_picker(image, &self.cells, self.selected, self.dpi, self.palette);
        })
    }
}

pub(super) fn picker_bounds(
    work: ScreenArea,
    dpi: DpiScale,
    anchor: Option<(i32, i32)>,
) -> Option<ScreenArea> {
    let px = |n| dpi.physical_i32(n);
    let (w, h) = if work.height() > work.width() {
        (px(180), px(92))
    } else {
        (px(260), px(70))
    };
    let pad = px(8);
    if work.width() < w + 2 * pad || work.height() < h + 2 * pad {
        return None;
    }
    let (x, y) = anchor.map_or_else(
        || (work.left.midpoint(work.right), work.top + px(12)),
        |(x, y)| {
            let below = y + px(20);
            (
                x,
                if below + h + pad > work.bottom {
                    y - px(20) - h
                } else {
                    below
                },
            )
        },
    );
    let left = (x - w / 2).clamp(work.left + pad, work.right - w - pad);
    let top = y.clamp(work.top + pad, work.bottom - h - pad);
    Some(ScreenArea {
        left,
        top,
        right: left + w,
        bottom: top + h,
    })
}

#[test]
fn portrait_picker_stays_inside_work_area_and_clear_of_the_button() {
    let work = ScreenArea {
        left: -1440,
        top: -572,
        right: 0,
        bottom: 1924,
    };
    for dpi in [96, 120, 144, 192].map(DpiScale::from_system) {
        for x in [-1439, -720, -1] {
            for y in [-571, 80, 1922] {
                let r = picker_bounds(work, dpi, Some((x, y))).unwrap();
                assert!(r.left > work.left && r.right < work.right);
                assert!(r.top > work.top && r.bottom < work.bottom);
                assert!(r.top > y || r.bottom <= y);
            }
        }
        let cells = picker_cells(dpi, true);
        assert!(cells[2][0] < cells[0][0]);
        assert_eq!(cells[2][0], cells[3][0]);
    }
}

fn picker_cells(dpi: DpiScale, portrait: bool) -> [[u32; 4]; 8] {
    // Scale the shared edges once. At fractional DPI, rounding dimensions
    // independently would make adjacent columns end on different pixels.
    let cells = if portrait {
        [
            [68, 14, 88, 78],
            [92, 14, 112, 78],
            [12, 14, 56, 44],
            [12, 48, 56, 78],
            [124, 14, 144, 44],
            [148, 14, 168, 44],
            [124, 48, 144, 78],
            [148, 48, 168, 78],
        ]
    } else {
        [
            [13, 13, 46, 57],
            [49, 13, 82, 57],
            [95, 13, 165, 33],
            [95, 37, 165, 57],
            [178, 13, 211, 33],
            [214, 13, 247, 33],
            [178, 37, 211, 57],
            [214, 37, 247, 57],
        ]
    };
    cells.map(|edges| {
        let [l, t, r, b] = edges.map(|n| dpi.physical(n));
        [l, t, r - l, b - t]
    })
}

fn paint_picker(
    image: &mut PixmapMut<'_>,
    cells: &[[u32; 4]; 8],
    selected: Option<usize>,
    dpi: DpiScale,
    palette: Palette,
) {
    let w = image.width();
    let h = image.height();
    let radius = dpi.physical(palette.radius);
    let inset = dpi.physical(1).max(1);
    round(
        image,
        [0, 0, w, h],
        radius,
        palette.blend(palette.foreground, 16),
        240,
    );
    round(
        image,
        [inset, inset, w - 2 * inset, h - 2 * inset],
        radius.saturating_sub(inset),
        palette.base,
        245,
    );
    let idle = palette.blend(palette.foreground, 26);
    for (i, cell) in cells.iter().enumerate() {
        let color = if selected == Some(i) {
            palette.accent
        } else {
            idle
        };
        round(
            image,
            *cell,
            dpi.physical(palette.radius.min(4)),
            color,
            255,
        );
    }
}

struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
}

impl Drop for Surface {
    fn drop(&mut self) {
        // Destroying the private DC deselects its bitmap before deletion.
        unsafe {
            let _ = DeleteDC(self.dc);
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
            }
        }
    }
}

fn paint(
    hwnd: HWND,
    area: ScreenArea,
    render: impl FnOnce(&mut PixmapMut<'_>),
) -> Option<()> {
    let size = SIZE {
        cx: area.width(),
        cy: area.height(),
    };
    let width = usize::try_from(size.cx).ok()?;
    let height = usize::try_from(size.cy).ok()?;
    let count = width.checked_mul(height)?;
    if count == 0 || count > 20 * 1024 * 1024 {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let mut surface = Surface {
        dc,
        bitmap: HBITMAP::default(),
    };
    let mut bits = std::ptr::null_mut();
    surface.bitmap = unsafe {
        CreateDIBSection(
            Some(dc),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )
    }
    .ok()?;
    if bits.is_null() {
        return None;
    }
    // A top-down BGRA DIB has exactly four bytes per pixel. The brush
    // swaps red/blue, so the pixmap can be painted directly into the DIB.
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u8>(), count * 4) };
    pixels.fill(0);
    let mut image =
        PixmapMut::from_bytes(pixels, size.cx.cast_unsigned(), size.cy.cast_unsigned())?;
    render(&mut image);
    let previous = unsafe { SelectObject(dc, HGDIOBJ(surface.bitmap.0)) };
    if previous.is_invalid() {
        return None;
    }
    let origin = POINT {
        x: area.left,
        y: area.top,
    };
    let source = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: u8::try_from(AC_SRC_OVER).ok()?,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: u8::try_from(AC_SRC_ALPHA).ok()?,
    };
    unsafe {
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(&raw const origin),
            Some(&raw const size),
            Some(dc),
            Some(&raw const source),
            COLORREF::default(),
            Some(&raw const blend),
            ULW_ALPHA,
        )
    }
    .ok()
}
