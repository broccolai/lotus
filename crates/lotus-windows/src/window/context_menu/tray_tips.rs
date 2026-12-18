//! Native tools follow the popup's current row viewport and keyboard focus.
use lotus_dock::popup::DockPopup;
use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Controls::{
    ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, TOOLTIPS_CLASSW,
    TTF_SUBCLASS, TTF_TRACK, TTF_TRANSPARENT, TTM_ADDTOOLW, TTM_SETMAXTIPWIDTH,
    TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTS_ALWAYSTIP, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_STYLE, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PWSTR;

pub(super) struct TrayTips {
    hwnd: HWND,
    pub(super) view: (usize, Option<usize>),
    // Keep the UTF-16 buffers alive until the tool window is destroyed.
    labels: Vec<Vec<u16>>,
}

impl TrayTips {
    pub(super) fn new<Asset: Clone>(
        owner: HWND,
        scene: &DockPopup<Asset>,
        view: (usize, Option<usize>),
    ) -> Option<Self> {
        let scale = DpiScale::from_system(scene.dpi());
        let hwnd = unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: u32::try_from(size_of::<INITCOMMONCONTROLSEX>()).ok()?,
                dwICC: ICC_WIN95_CLASSES,
            })
            .ok()
            .ok()?;
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )
            .ok()?
        };
        let mut tips = Self {
            hwnd,
            view,
            labels: Vec::new(),
        };
        unsafe {
            SendMessageW(
                hwnd,
                TTM_SETMAXTIPWIDTH,
                None,
                Some(LPARAM(scale.physical_i32(320) as isize)),
            );
        }
        for (slot, entry) in scene.entries().into_iter().enumerate() {
            let bounds = entry.bounds;
            let focused = view.1 == Some(view.0 + slot);
            tips.labels
                .push(entry.label.encode_utf16().chain([0]).collect());
            let label = tips.labels.last_mut()?;
            let tool = TTTOOLINFOW {
                cbSize: u32::try_from(size_of::<TTTOOLINFOW>()).ok()?,
                uFlags: TTF_TRANSPARENT
                    | if focused {
                        TTF_TRACK
                    } else {
                        TTF_SUBCLASS
                    },
                hwnd: owner,
                uId: slot + 1,
                rect: RECT {
                    left: i32::try_from(bounds.min_x()).ok()?,
                    top: i32::try_from(bounds.min_y()).ok()?,
                    right: i32::try_from(bounds.max_x()).ok()?,
                    bottom: i32::try_from(bounds.max_y()).ok()?,
                },
                lpszText: PWSTR(label.as_mut_ptr()),
                ..Default::default()
            };
            let info = LPARAM((&raw const tool) as isize);
            unsafe {
                SendMessageW(hwnd, TTM_ADDTOOLW, None, Some(info));
            }
            if focused {
                let mut point = POINT {
                    x: tool.rect.left.midpoint(tool.rect.right),
                    y: tool.rect.bottom,
                };
                unsafe {
                    if ClientToScreen(owner, &raw mut point).as_bool() {
                        let position = (point.x & 0xffff) | (point.y << 16);
                        SendMessageW(
                            hwnd,
                            TTM_TRACKPOSITION,
                            None,
                            Some(LPARAM(position as isize)),
                        );
                        SendMessageW(hwnd, TTM_TRACKACTIVATE, Some(WPARAM(1)), Some(info));
                    }
                }
            }
        }
        Some(tips)
    }
}

impl Drop for TrayTips {
    fn drop(&mut self) {
        // Same UI thread, before the popup HWND and tool text go away.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
