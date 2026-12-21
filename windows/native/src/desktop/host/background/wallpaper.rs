//! Windows may have a wallpaper path but no drawable `PaintDesktop` surface
//! at custom-shell sign-in. Decode once off the host thread and keep only
//! screen-sized, top-down bitmaps for repaint.
use std::cell::{Cell, RefCell};
use std::sync::{Arc, mpsc};

use image::imageops::FilterType;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetPixel, HDC, PaintDesktop,
    SetDIBitsToDevice,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

use crate::diagnostics::record_diagnostic;
use crate::window::display::{ScreenArea, all_displays};

#[derive(Default)]
pub(super) struct Wallpaper {
    frames: RefCell<Vec<Frame>>,
    pending: RefCell<Option<mpsc::Receiver<Vec<Frame>>>>,
    dirty: Cell<bool>,
    source: Cell<Source>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Source {
    #[default]
    Probe,
    Native,
    Image,
}

struct Frame {
    bounds: ScreenArea,
    pixels: Arc<Vec<u8>>,
}

impl Wallpaper {
    pub(super) fn reset(&self) {
        self.source.set(Source::Probe);
        self.dirty.set(self.pending.borrow().is_some());
    }

    fn reload(&self) {
        if self.pending.borrow().is_some() {
            self.dirty.set(true);
            return;
        }
        let Ok(displays) = all_displays() else {
            return;
        };
        let bounds = displays
            .iter()
            .map(|screen| screen.bounds)
            .collect::<Vec<_>>();
        let (tx, rx) = mpsc::channel();
        let owner = unsafe { GetCurrentThreadId() };
        if std::thread::Builder::new()
            .name("lotus-wallpaper".into())
            .spawn(move || {
                if tx.send(render(&bounds).unwrap_or_default()).is_ok() {
                    // Only the channel carries frames. A modal loop can swallow
                    // the wake, so desktop maintenance still polls the receiver.
                    let _ = unsafe {
                        PostThreadMessageW(
                            owner,
                            super::WALLPAPER_READY,
                            WPARAM(0),
                            LPARAM(0),
                        )
                    };
                }
            })
            .is_ok()
        {
            self.pending.replace(Some(rx));
        }
    }

    pub(super) fn poll(&self) -> bool {
        let Some(result) = self.pending.borrow().as_ref().map(mpsc::Receiver::try_recv)
        else {
            return false;
        };
        if matches!(result, Err(mpsc::TryRecvError::Empty)) {
            return false;
        }
        self.pending.take();
        if self.dirty.replace(false) {
            if self.source.get() == Source::Image {
                self.reload();
            }
            return false;
        }
        let frames = result.unwrap_or_default();
        record_diagnostic(
            "shell.wallpaper",
            &format!("decoded frames={}", frames.len()),
        );
        self.frames.replace(frames);
        true
    }

    pub(super) fn paint(&self, dc: HDC) {
        // With no Explorer present, PaintDesktop may report success after
        // filling a real window with a single color. Probe only on full repaint
        // at startup or after a display/wallpaper change, never on every frame.
        let source = self.source.get();
        if source != Source::Image {
            if unsafe { PaintDesktop(dc) }.as_bool()
                && (source == Source::Native || has_detail(dc))
            {
                if source == Source::Probe {
                    record_diagnostic("shell.wallpaper", "PaintDesktop supplied detail");
                }
                self.source.set(Source::Native);
                self.frames.borrow_mut().clear();
                return;
            }
            record_diagnostic(
                "shell.wallpaper",
                "No native detail, requesting wallpaper image",
            );
            self.source.set(Source::Image);
            self.reload();
        }
        if self.frames.borrow().is_empty() {
            if source == Source::Image {
                let _ = unsafe { PaintDesktop(dc) };
            }
            return;
        }
        self.blit(dc);
    }

    fn blit(&self, dc: HDC) {
        let frames = self.frames.borrow();
        let left = frames.iter().map(|f| f.bounds.left).min().unwrap_or(0);
        let top = frames.iter().map(|f| f.bounds.top).min().unwrap_or(0);
        for frame in frames.iter() {
            let rect = frame.bounds;
            let width = rect.width();
            let height = rect.height();
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: u32::try_from(size_of::<BITMAPINFOHEADER>())
                        .unwrap_or_default(),
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            // The immutable allocation contains exactly width * height BGRA pixels.
            unsafe {
                let _ = SetDIBitsToDevice(
                    dc,
                    rect.left - left,
                    rect.top - top,
                    width.cast_unsigned(),
                    height.cast_unsigned(),
                    0,
                    0,
                    0,
                    height.cast_unsigned(),
                    frame.pixels.as_ptr().cast(),
                    &raw const info,
                    DIB_RGB_COLORS,
                );
            }
        }
    }
}

fn has_detail(dc: HDC) -> bool {
    let Ok(monitors) = all_displays() else {
        return false;
    };
    let left = monitors.iter().map(|s| s.bounds.left).min().unwrap_or(0);
    let top = monitors.iter().map(|s| s.bounds.top).min().unwrap_or(0);
    monitors.iter().all(|screen| {
        let bounds = screen.bounds;
        let mut first = None;
        for row in [1, 3, 5, 7] {
            for column in [1, 3, 5, 7] {
                let x = bounds.left - left + bounds.width() * column / 8;
                let y = bounds.top - top + bounds.height() * row / 8;
                let color = unsafe { GetPixel(dc, x, y) }.0;
                if color != u32::MAX && *first.get_or_insert(color) != color {
                    return true;
                }
            }
        }
        false
    })
}

fn render(bounds: &[ScreenArea]) -> Option<Vec<Frame>> {
    let key = windows_registry::CURRENT_USER
        .open(r"Control Panel\Desktop")
        .ok()?;
    let path = key.get_string("WallPaper").ok()?;
    if !std::path::Path::new(&path).is_absolute() || path.starts_with(r"\\") {
        return None;
    }
    let image = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let mut frames: Vec<Frame> = Vec::new();
    for &rect in bounds {
        let width = u32::try_from(rect.width()).ok()?;
        let height = u32::try_from(rect.height()).ok()?;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 64_000_000 {
            return None;
        }
        let pixels = if let Some(same) = frames.iter().find(|f| {
            f.bounds.width() == rect.width() && f.bounds.height() == rect.height()
        }) {
            Arc::clone(&same.pixels)
        } else {
            let mut bitmap = image
                .resize_to_fill(width, height, FilterType::Triangle)
                .into_rgba8();
            for pixel in bitmap.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Arc::new(bitmap.into_raw())
        };
        frames.push(Frame {
            bounds: rect,
            pixels,
        });
    }
    Some(frames)
}
