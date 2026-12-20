//! Deterministic keyboard shortcut policy, independent of native hooks and threads.

mod replay;
mod search;
mod sequence;
pub use search::{CursorMove, QueryEdit, SelectionMove};
mod text;

pub use replay::{AltTabReplay, AltTabReplayBatch, REPLAY_BATCH_CAPACITY, ReplayKey};
pub use sequence::{
    AltFallback, HookDecision, InputSequence, KeyEvent, PressedKeys, SequenceEffect,
    Transition, is_physical_keyboard_key,
};
pub use text::Utf16TextInput;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CycleDirection {
    Forward,
    Reverse,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AltKey {
    Left,
    Right,
}

impl AltKey {
    pub(crate) const fn virtual_key(self) -> u16 {
        match self {
            Self::Left => key::LEFT_ALT,
            Self::Right => key::RIGHT_ALT,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputConfig {
    pub windows_key_search: bool,
    pub custom_alt_tab: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputAction {
    ToggleSearch {
        sequence: u64,
        captured_at: u64,
    },
    AltTabBegin {
        sequence: u64,
        direction: CycleDirection,
        captured_at: u64,
    },
    AltTabCyclesPending {
        sequence: u64,
    },
    AltTabCommit {
        sequence: u64,
        captured_at: u64,
    },
    AltTabCancel {
        sequence: u64,
    },
}

/// Virtual key codes recognized by Lotus. Native adapters normalize generic
/// modifiers to their physical left/right key before applying this policy.
pub mod key {
    pub const CONTROL: u16 = 0x11;
    pub const ESCAPE: u16 = 0x1B;
    pub const LEFT_BUTTON: u16 = 0x01;
    pub const LEFT_ALT: u16 = 0xA4;
    pub const LEFT_CONTROL: u16 = 0xA2;
    pub const LEFT_SHIFT: u16 = 0xA0;
    pub const LEFT_WINDOWS: u16 = 0x5B;
    pub const MIDDLE_BUTTON: u16 = 0x04;
    pub const ALT: u16 = 0x12;
    pub const RIGHT_BUTTON: u16 = 0x02;
    pub const RIGHT_ALT: u16 = 0xA5;
    pub const RIGHT_CONTROL: u16 = 0xA3;
    pub const RIGHT_SHIFT: u16 = 0xA1;
    pub const RIGHT_WINDOWS: u16 = 0x5C;
    pub const SHIFT: u16 = 0x10;
    pub const TAB: u16 = 0x09;
    pub const EXTRA_BUTTON_1: u16 = 0x05;
    pub const EXTRA_BUTTON_2: u16 = 0x06;
}
