//! Shell32 sends a fixed-width, 32-bit NOTIFYICONDATAW prefix even on x64.
//! This private envelope is deliberately isolated from the tray model. Ignore
//! the executable path and balloon payload appended by the sender.
use windows::Win32::Foundation::{HWND, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::Shell::{
    NIF_GUID, NIF_ICON, NIF_MESSAGE, NIF_STATE, NIF_TIP, NIS_HIDDEN,
    NOTIFY_ICON_DATA_FLAGS, NOTIFY_ICON_MESSAGE,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;

const ENVELOPE_SIZE: u32 = 1484;
const HEADER_SIZE: usize = 8;
const PAYLOAD_SIZE: u32 = 956;
const SIGNATURE: u32 = 0x3475_3423;

// A shared USER handle has 32 significant bits. Its WPARAM can be zero- or
// sign-extended across bitness. Accept only those exact representations of
// the embedded handle and use the same identity for all subsequent lookups.
fn callback_window(sender: WPARAM, handle: u32) -> Option<HWND> {
    let address = handle as usize;
    let signed = (handle.cast_signed() as isize).cast_unsigned();
    (sender.0 == address || sender.0 == signed)
        .then(|| HWND(std::ptr::with_exposed_provenance_mut(address)))
}

pub(super) struct Request {
    pub operation: NOTIFY_ICON_MESSAGE,
    pub owner: HWND,
    pub id: u32,
    pub guid: Option<[u8; 16]>,
    pub message: Option<u32>,
    pub icon: Option<HICON>,
    pub title: Option<String>,
    pub hidden: Option<bool>,
    pub version: u32,
}

impl Request {
    // SAFETY: only called synchronously for a system-marshalled WM_COPYDATA.
    pub unsafe fn read(sender: WPARAM, packet: &COPYDATASTRUCT) -> Option<Self> {
        if packet.dwData != 1 || packet.cbData != ENVELOPE_SIZE || packet.lpData.is_null() {
            return None;
        }
        let bytes = unsafe {
            std::slice::from_raw_parts(
                packet.lpData.cast::<u8>(),
                HEADER_SIZE + PAYLOAD_SIZE as usize,
            )
        };
        let word = |start| u32::from_le_bytes(std::array::from_fn(|i| bytes[start + i]));
        if word(0) != SIGNATURE || word(8) != PAYLOAD_SIZE {
            return None;
        }
        let owner = callback_window(sender, word(12))?;
        let flags = NOTIFY_ICON_DATA_FLAGS(word(20));
        let guid = flags
            .contains(NIF_GUID)
            .then(|| std::array::from_fn(|i| bytes[944 + i]));
        if guid == Some([0; 16]) || (owner.0.is_null() && guid.is_none()) {
            return None;
        }
        let title = (flags.contains(NIF_TIP)).then(|| {
            let units = bytes[32..288]
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .take_while(|unit| *unit != 0)
                .collect::<Vec<_>>();
            String::from_utf16_lossy(&units)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        });
        Some(Self {
            operation: NOTIFY_ICON_MESSAGE(word(4)),
            owner,
            id: word(16),
            guid,
            message: (flags.contains(NIF_MESSAGE)).then(|| word(24)),
            icon: (flags.contains(NIF_ICON))
                .then(|| HICON(std::ptr::with_exposed_provenance_mut(word(28) as usize))),
            title,
            hidden: (flags.contains(NIF_STATE) && word(292) & NIS_HIDDEN.0 != 0)
                .then(|| word(288) & NIS_HIDDEN.0 != 0),
            version: word(808),
        })
    }
}

/// `Shell_NotifyIconGetRect` asks for extent (2), then signed origin (1).
/// This layout is the fixed-width envelope observed on Windows 11 build 26200.
pub(super) struct GeometryQuery {
    pub owner: HWND,
    pub id: u32,
    pub guid: Option<[u8; 16]>,
    pub extent: bool,
}

impl GeometryQuery {
    // SAFETY: packet data is borrowed only during the synchronous WM_COPYDATA.
    pub unsafe fn read(sender: WPARAM, packet: &COPYDATASTRUCT) -> Option<Self> {
        if packet.dwData != 3 || packet.cbData != 40 || packet.lpData.is_null() {
            return None;
        }
        let bytes = unsafe { std::slice::from_raw_parts(packet.lpData.cast::<u8>(), 40) };
        let word = |start| u32::from_le_bytes(std::array::from_fn(|i| bytes[start + i]));
        if word(0) != SIGNATURE || word(8) != 32 || word(12) != 0 {
            return None;
        }
        let guid: [u8; 16] = bytes[24..40].try_into().ok()?;
        Some(Self {
            owner: callback_window(sender, word(16))?,
            id: word(20),
            guid: (guid != [0; 16]).then_some(guid),
            extent: match word(4) {
                1 => false,
                2 => true,
                _ => return None,
            },
        })
    }
}
