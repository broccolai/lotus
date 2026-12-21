//! Only shortcuts owned by Lotus. Windows handles placement and drag gestures.
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW;

use crate::window::interaction::NativeMessage;
use crate::window::messages::DESKTOP_SHORTCUT;

const DESKTOP: u16 = 0x44;
const FILES: u16 = 0x45;
const ZERO: u16 = 0x30;
const ONE: u16 = 0x31;
const NINE: u16 = 0x39;
const SNIP: u16 = 0x53;
const MINIMIZE: u16 = 0x4d;
// Private queue value outside the virtual-key range. Shift may be up by dispatch.
const UNDO_MINIMIZE: u16 = 0x100 | MINIMIZE;

pub(crate) fn post_shortcut(thread: u32, key: u16, shift: bool) -> bool {
    let command = match (key, shift) {
        (DESKTOP | FILES | MINIMIZE | ZERO..=NINE, false) | (SNIP, true) => key,
        (MINIMIZE, true) => UNDO_MINIMIZE,
        _ => return false,
    };
    // SAFETY: The dock receives a scalar command on its existing message queue.
    unsafe {
        PostThreadMessageW(
            thread,
            DESKTOP_SHORTCUT,
            WPARAM(usize::from(command)),
            LPARAM(0),
        )
        .is_ok()
    }
}

pub enum DesktopAction {
    Snip,
    DockItem(usize),
    ShowDesktop,
    MinimizeAll,
    UndoMinimizeAll,
    Files,
}

pub fn desktop_action(message: &NativeMessage) -> Option<DesktopAction> {
    if !message.is_thread_message() || message.id() != DESKTOP_SHORTCUT {
        return None;
    }
    match u16::try_from(message.parameter()).ok()? {
        DESKTOP => Some(DesktopAction::ShowDesktop),
        MINIMIZE => Some(DesktopAction::MinimizeAll),
        UNDO_MINIMIZE => Some(DesktopAction::UndoMinimizeAll),
        FILES => Some(DesktopAction::Files),
        SNIP => Some(DesktopAction::Snip),
        ZERO => Some(DesktopAction::DockItem(9)),
        key @ ONE..=NINE => Some(DesktopAction::DockItem(usize::from(key - ONE))),
        _ => None,
    }
}
