//! A click-through layered popup. Windows retains the submitted pixels, so the
//! memory DC and DIB only live for the duration of a target change.
use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP,
    HDC, HGDIOBJ, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, w};

use super::ScreenArea;

pub(super) struct Preview {
    hwnd: HWND,
    area: ScreenArea,
}

impl Preview {
    pub fn update(slot: &mut Option<Self>, area: ScreenArea, dpi: DpiScale) {
        if let Some(preview) = slot {
            if preview.area == area {
                return;
            }
            if paint(preview.hwnd, area, dpi).is_some() {
                preview.area = area;
            } else {
                *slot = None;
            }
            return;
        }

        let Ok(hwnd) = (unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST,
                w!("STATIC"),
                None,
                WS_POPUP,
                area.left,
                area.top,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }) else {
            return;
        };
        let preview = Self { hwnd, area };
        if paint(hwnd, area, dpi).is_some() {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            *slot = Some(preview);
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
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

fn paint(hwnd: HWND, area: ScreenArea, dpi: DpiScale) -> Option<()> {
    let size = SIZE {
        cx: area.width(),
        cy: area.height(),
    };
    let width = usize::try_from(size.cx).ok()?;
    let height = usize::try_from(size.cy).ok()?;
    let count = width.checked_mul(height)?;
    if count == 0 || count > 64 * 1024 * 1024 {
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
    // A 32-bit top-down DIB has exactly width DWORDs per row, without padding.
    let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), count) };
    let mut color = 0;
    let mut opaque = BOOL::default();
    if unsafe { DwmGetColorizationColor(&raw mut color, &raw mut opaque) }.is_err() {
        color = 0x0000_78d4;
    }
    draw(pixels, width, height, dpi, color);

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

fn draw(pixels: &mut [u32], width: usize, height: usize, dpi: DpiScale, color: u32) {
    let pixel = |alpha: u32| {
        let channel = |shift: u32| (((color >> shift) & 255) * alpha + 127) / 255;
        (alpha << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
    };
    let fill = pixel(36);
    let line = pixel(156);
    let stroke = (dpi.physical(1) as usize).max(1).min(width / 2);
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        if y < stroke || height - y <= stroke {
            row.fill(line);
        } else {
            row[..stroke].fill(line);
            row[stroke..width - stroke].fill(fill);
            row[width - stroke..].fill(line);
        }
    }
}
