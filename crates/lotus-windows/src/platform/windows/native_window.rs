use std::rc::Rc;

use lotus_ui::geometry::DpiScale;
use windows::Win32::Foundation::{HINSTANCE, HWND, RECT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GWLP_USERDATA, GetClientRect, GetWindowLongPtrW,
    GetWindowRect, HWND_BOTTOM, HWND_TOPMOST, IsWindowVisible, SET_WINDOW_POS_FLAGS,
    SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{HSTRING, PCWSTR};

use crate::NativeError;

type Result<T> = std::result::Result<T, NativeError>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowHandle(HWND);

impl WindowHandle {
    pub(crate) const fn from_raw(window: HWND) -> Self {
        Self(window)
    }

    pub(crate) const fn raw(self) -> HWND {
        self.0
    }
}

pub fn current_instance() -> Result<HINSTANCE> {
    let module = unsafe { GetModuleHandleW(None)? };
    Ok(HINSTANCE(module.0))
}

#[derive(Clone, Copy)]
pub(crate) struct WindowCreation {
    pub title: &'static str,
    pub extended_style: WINDOW_EX_STYLE,
    pub style: WINDOW_STYLE,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub owner: Option<HWND>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Activation {
    Activate,
    KeepInactive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WindowLayer {
    Bottom,
    Topmost,
}

#[derive(Clone, Copy)]
pub(crate) struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub activation: Activation,
    pub show: bool,
}

pub(crate) struct NativeWindow<State> {
    hwnd: HWND,
    state: Rc<State>,
}

impl<State> NativeWindow<State> {
    /// Creates a window whose procedure borrows the owned state.
    ///
    /// # Safety
    /// The registered class must expect `State` in `lpCreateParams`, store that pointer
    /// in `GWLP_USERDATA`, and clear it at `WM_NCDESTROY`. The state is owned by an
    /// `Rc` on this thread; callbacks may acquire shared ownership but must never
    /// access it mutably. `class_name` must be valid during creation.
    pub(crate) unsafe fn create(
        instance: HINSTANCE,
        class_name: PCWSTR,
        specification: WindowCreation,
        state: Box<State>,
    ) -> Result<Self> {
        let state: Rc<State> = state.into();
        let state_pointer = Rc::as_ptr(&state).cast::<std::ffi::c_void>();
        let hwnd = unsafe {
            CreateWindowExW(
                specification.extended_style,
                class_name,
                &HSTRING::from(specification.title),
                specification.style,
                specification.x,
                specification.y,
                specification.width,
                specification.height,
                specification.owner,
                None,
                Some(instance),
                Some(state_pointer),
            )?
        };
        Ok(Self { hwnd, state })
    }

    pub(crate) const fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub const fn handle(&self) -> WindowHandle {
        WindowHandle(self.hwnd)
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn dpi(&self) -> DpiScale {
        DpiScale::from_system(unsafe { GetDpiForWindow(self.hwnd) })
    }

    pub fn client_size(&self) -> Result<(u32, u32)> {
        let mut bounds = RECT::default();
        unsafe { GetClientRect(self.hwnd, &raw mut bounds)? };
        Ok((
            u32::try_from(bounds.right - bounds.left).unwrap_or_default(),
            u32::try_from(bounds.bottom - bounds.top).unwrap_or_default(),
        ))
    }

    pub fn matches_placement(&self, x: i32, y: i32, width: i32, height: i32) -> bool {
        let mut bounds = RECT::default();
        unsafe { GetWindowRect(self.hwnd, &raw mut bounds) }.is_ok()
            && bounds.left == x
            && bounds.top == y
            && bounds.right.saturating_sub(bounds.left) == width
            && bounds.bottom.saturating_sub(bounds.top) == height
    }

    pub fn place_topmost(
        &self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        activation: Activation,
        show: bool,
    ) -> Result<()> {
        self.place_at_layer(
            WindowLayer::Topmost,
            WindowPlacement {
                x,
                y,
                width,
                height,
                activation,
                show,
            },
        )
    }

    pub(crate) fn place_at_layer(
        &self,
        layer: WindowLayer,
        placement: WindowPlacement,
    ) -> Result<()> {
        let mut flags = if placement.activation == Activation::KeepInactive {
            SWP_NOACTIVATE
        } else {
            SET_WINDOW_POS_FLAGS::default()
        };
        if placement.show {
            flags |= SWP_SHOWWINDOW;
        }
        let insert_after = match layer {
            WindowLayer::Bottom => HWND_BOTTOM,
            WindowLayer::Topmost => HWND_TOPMOST,
        };
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(insert_after),
                placement.x,
                placement.y,
                placement.width,
                placement.height,
                flags,
            )?;
        }
        Ok(())
    }

    pub fn reveal(&self, activation: Activation) {
        let command = match activation {
            Activation::Activate => SW_SHOW,
            Activation::KeepInactive => SW_SHOWNOACTIVATE,
        };
        let _ = unsafe { ShowWindow(self.hwnd, command) };
    }

    pub fn reveal_without_repositioning(&self) -> Result<()> {
        unsafe {
            SetWindowPos(
                self.hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
            )?;
        }
        Ok(())
    }

    pub(crate) fn present_at_layer(&self, layer: WindowLayer) -> Result<()> {
        self.update_layer(layer, true)
    }

    pub(crate) fn set_layer(&self, layer: WindowLayer) -> Result<()> {
        self.update_layer(layer, false)
    }

    fn update_layer(&self, layer: WindowLayer, show: bool) -> Result<()> {
        let insert_after = match layer {
            WindowLayer::Bottom => HWND_BOTTOM,
            WindowLayer::Topmost => HWND_TOPMOST,
        };
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(insert_after),
                0,
                0,
                0,
                0,
                SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOACTIVATE
                    | if show {
                        SWP_SHOWWINDOW
                    } else {
                        SET_WINDOW_POS_FLAGS::default()
                    },
            )?;
        }
        Ok(())
    }

    pub fn hide(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }

    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd).as_bool() }
    }
}

impl<State> Drop for NativeWindow<State> {
    fn drop(&mut self) {
        unsafe {
            // A window can be closed before its Rust owner drops. An HWND may then be
            // reused; only destroy it while it still points to this owner's state.
            let state_pointer =
                std::ptr::from_ref(self.state.as_ref()).addr().cast_signed();
            if GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) == state_pointer {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
