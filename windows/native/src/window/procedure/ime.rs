use std::cell::Cell;
use std::mem::size_of;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, GCS_COMPSTR, HIMC,
    IMECHARPOSITION, IMN_CHANGECANDIDATE, IMN_CLOSECANDIDATE, IMN_OPENCANDIDATE,
    IMR_QUERYCHARPOSITION, ImmGetContext, ImmNotifyIME, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow, NI_COMPOSITIONSTR,
};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_DPICHANGED, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_NOTIFY,
    WM_IME_REQUEST, WM_IME_STARTCOMPOSITION, WM_INPUTLANGCHANGE, WM_KILLFOCUS, WM_MOVE,
    WM_SHOWWINDOW,
};

use super::{is_search_window, with_window_state};

#[derive(Default)]
pub(super) struct SearchIme {
    geometry: Cell<Option<(RECT, RECT)>>,
    composing: Cell<bool>,
    candidates: Cell<u32>,
}

impl SearchIme {
    fn active(&self) -> bool {
        self.composing.get() || self.candidates.get() != 0
    }

    fn end(&self) {
        self.composing.set(false);
        self.candidates.set(0);
    }

    fn position(&self, hwnd: HWND) {
        let Some((caret, _)) = self.geometry.get() else {
            return;
        };
        let point = POINT {
            x: caret.left,
            y: caret.top,
        };
        let composition = COMPOSITIONFORM {
            dwStyle: CFS_POINT,
            ptCurrentPos: point,
            ..Default::default()
        };
        with_context(hwnd, |context| unsafe {
            let _ = ImmSetCompositionWindow(context, &raw const composition);
            // Before an open notification the default candidate list is index 0.
            let mut lists = self.candidates.get().max(1);
            while lists != 0 {
                let candidate = CANDIDATEFORM {
                    dwIndex: lists.trailing_zeros(),
                    dwStyle: CFS_EXCLUDE,
                    ptCurrentPos: POINT {
                        x: caret.left,
                        y: caret.bottom,
                    },
                    rcArea: caret,
                };
                let _ = ImmSetCandidateWindow(context, &raw const candidate);
                lists &= lists - 1;
            }
        });
    }
}

fn with_context(hwnd: HWND, action: impl FnOnce(HIMC)) {
    let context = unsafe { ImmGetContext(hwnd) };
    if !context.is_invalid() {
        action(context);
        let _ = unsafe { ImmReleaseContext(hwnd, context) };
    }
}

pub(crate) fn update_search_ime(hwnd: HWND, geometry: Option<(RECT, RECT)>) {
    with_window_state(hwnd, |state| {
        if state.ime.geometry.replace(geometry) != geometry && state.ime.active() {
            state.ime.position(hwnd);
        }
    });
}

pub(super) fn active(hwnd: HWND) -> bool {
    let mut active = false;
    with_window_state(hwnd, |state| active = state.ime.active());
    active
}

pub(super) fn dispatch(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    if !matches!(
        message,
        WM_IME_STARTCOMPOSITION
            | WM_IME_ENDCOMPOSITION
            | WM_IME_COMPOSITION
            | WM_IME_NOTIFY
            | WM_IME_REQUEST
            | WM_INPUTLANGCHANGE
            | WM_KILLFOCUS
            | WM_SHOWWINDOW
            | WM_DPICHANGED
            | WM_MOVE
    ) || !is_search_window(hwnd)
    {
        return None;
    }
    let mut result = None;
    with_window_state(hwnd, |state| {
        let ime = &state.ime;
        match message {
            WM_IME_STARTCOMPOSITION => {
                ime.composing.set(true);
                ime.position(hwnd);
            }
            WM_IME_COMPOSITION if lparam.0 == 0 => ime.end(),
            WM_IME_COMPOSITION
                if lparam.0.cast_unsigned() & GCS_COMPSTR.0 as usize != 0 =>
            {
                if !ime.composing.replace(true) {
                    ime.position(hwnd);
                }
            }
            WM_IME_ENDCOMPOSITION | WM_INPUTLANGCHANGE => ime.end(),
            WM_IME_NOTIFY => {
                let mask = u32::try_from(lparam.0.cast_unsigned()).unwrap_or_default();
                match u32::try_from(wparam.0).ok() {
                    Some(IMN_OPENCANDIDATE | IMN_CHANGECANDIDATE) => {
                        let previous = ime.candidates.get();
                        ime.candidates.set(previous | mask);
                        if mask & !previous != 0 {
                            ime.position(hwnd);
                        }
                    }
                    Some(IMN_CLOSECANDIDATE) => {
                        ime.candidates.set(ime.candidates.get() & !mask);
                    }
                    _ => {}
                }
            }
            WM_IME_REQUEST if wparam.0 == IMR_QUERYCHARPOSITION as usize => {
                result = ime
                    .geometry
                    .get()
                    .and_then(|(caret, field)| query_position(hwnd, lparam, caret, field));
            }
            WM_MOVE if ime.active() => ime.position(hwnd),
            WM_DPICHANGED => ime.geometry.set(None),
            WM_KILLFOCUS | WM_SHOWWINDOW if message == WM_KILLFOCUS || wparam.0 == 0 => {
                if message == WM_SHOWWINDOW {
                    ime.geometry.set(None);
                }
                if ime.active() {
                    ime.end();
                    with_context(hwnd, |context| unsafe {
                        let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
                    });
                }
                state.text_input.borrow_mut().reset();
            }
            _ => {}
        }
    });
    // Windows draws the preedit and converts results through WM_IME_CHAR to
    // WM_CHAR. Reading GCS_RESULTSTR here too would insert every commit twice.
    result
}

fn query_position(hwnd: HWND, lparam: LPARAM, caret: RECT, field: RECT) -> Option<LRESULT> {
    let request = lparam.0.cast_unsigned() as *mut IMECHARPOSITION;
    if request.is_null() || !request.is_aligned() {
        return Some(LRESULT(0));
    }
    // WM_IME_REQUEST supplies a writable IMECHARPOSITION for this call. Only
    // the insertion origin belongs to Lotus. The native composition window
    // owns the glyph positions within its uncommitted string.
    unsafe {
        if ((*request).dwSize as usize) < size_of::<IMECHARPOSITION>() {
            return Some(LRESULT(0));
        }
        if (*request).dwCharPos != 0 {
            return None;
        }
    }
    let mut origin = POINT::default();
    if !unsafe { ClientToScreen(hwnd, &raw mut origin) }.as_bool() {
        return None;
    }
    unsafe {
        (*request).pt = POINT {
            x: origin.x + caret.left,
            y: origin.y + caret.top,
        };
        (*request).cLineHeight = caret.bottom.abs_diff(caret.top).max(1);
        (*request).rcDocument = RECT {
            left: origin.x + field.left,
            top: origin.y + field.top,
            right: origin.x + field.right,
            bottom: origin.y + field.bottom,
        };
    }
    Some(LRESULT(1))
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use windows::Win32::UI::Input::Ime::GCS_RESULTSTR;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        VK_BACK, VK_DOWN, VK_ESCAPE, VK_RETURN,
    };
    use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_KEYDOWN};

    use super::super::{SearchEvent, WINDOW_STATES, WindowState, keyboard_text};
    use super::*;

    #[test]
    fn search_leaves_composition_keys_and_results_to_windows() {
        // No HWND, device, input context or native dispatch is needed.
        let hwnd = HWND::default();
        let state = Rc::new(WindowState::search());
        WINDOW_STATES.with(|states| states.borrow_mut().insert(0, state.clone()));
        let send =
            |message, w, l| keyboard_text::dispatch(hwnd, message, WPARAM(w), LPARAM(l));
        assert!(send(WM_IME_STARTCOMPOSITION, 0, 0).is_none());
        for key in [VK_ESCAPE, VK_RETURN, VK_BACK, VK_DOWN] {
            assert!(send(WM_KEYDOWN, usize::from(key.0), 0).is_none());
        }
        assert!(send(WM_IME_COMPOSITION, 0, 0).is_none());
        assert!(!active(hwnd));
        send(WM_IME_NOTIFY, IMN_OPENCANDIDATE as usize, 2);
        assert!(active(hwnd));
        send(WM_IME_NOTIFY, IMN_CLOSECANDIDATE as usize, 2);
        assert!(!active(hwnd));

        send(WM_IME_STARTCOMPOSITION, 0, 0);
        let result = isize::try_from(GCS_RESULTSTR.0).unwrap();
        assert!(send(WM_IME_COMPOSITION, 0, result).is_none());
        for unit in "漢𠮷".encode_utf16() {
            send(WM_CHAR, usize::from(unit), 0);
        }
        send(WM_IME_ENDCOMPOSITION, 0, 0);
        assert!(!active(hwnd));
        send(WM_KEYDOWN, usize::from(VK_ESCAPE.0), 0);
        let mut events = state.drain_interaction::<SearchEvent>(10);
        assert_eq!(events.next(), Some(SearchEvent::TextInput('漢')));
        assert_eq!(events.next(), Some(SearchEvent::TextInput('𠮷')));
        assert!(matches!(
            events.next(),
            Some(SearchEvent::DismissRequested(_))
        ));
        assert_eq!(events.next(), None);
        WINDOW_STATES.with(|states| states.borrow_mut().remove(&0));
    }
}
