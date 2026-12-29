use super::{AltKey, CycleDirection as Direction, InputAction, InputConfig, key};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transition {
    Down,
    Up,
}

#[derive(Clone, Copy)]
pub struct KeyEvent {
    pub key: u16,
    pub transition: Transition,
    pub self_injected: bool,
}

#[derive(Clone, Copy)]
pub struct AltFallback {
    pub steps: i32,
    pub alt_is_held: bool,
    pub alt_key: AltKey,
    pub shift_mask: u8,
}

#[derive(Clone, Copy)]
pub enum SequenceEffect {
    Action(InputAction),
    Cycle(Direction),
}

#[derive(Clone, Copy)]
pub enum HookDecision {
    Pass,
    Suppress,
    Effect(SequenceEffect),
    EffectAndPass(SequenceEffect),
}

#[derive(Clone, Copy, Default)]
pub struct PressedKeys([u64; 4]);

#[derive(Clone, Copy)]
struct KeyStateChange {
    was_down: bool,
    is_down: bool,
}

impl PressedKeys {
    pub fn set(&mut self, key: u16, pressed: bool) {
        if !is_physical_keyboard_key(key) {
            return;
        }
        let word = usize::from(key / 64);
        let mask = 1_u64 << (key % 64);
        if pressed {
            self.0[word] |= mask;
        } else {
            self.0[word] &= !mask;
        }
    }

    pub(super) fn is_down(&self, key: u16) -> bool {
        if !is_physical_keyboard_key(key) {
            return false;
        }
        self.0[usize::from(key / 64)] & (1_u64 << (key % 64)) != 0
    }

    fn apply(&mut self, event: KeyEvent) -> KeyStateChange {
        let was_down = self.is_down(event.key);
        let is_down = event.transition == Transition::Down;
        self.set(event.key, is_down);
        KeyStateChange { was_down, is_down }
    }

    fn shift_down(&self) -> bool {
        self.is_down(key::LEFT_SHIFT) || self.is_down(key::RIGHT_SHIFT)
    }

    fn control_down(&self) -> bool {
        self.is_down(key::LEFT_CONTROL) || self.is_down(key::RIGHT_CONTROL)
    }

    pub(super) fn shift_mask(&self) -> u8 {
        u8::from(self.is_down(key::LEFT_SHIFT))
            | (u8::from(self.is_down(key::RIGHT_SHIFT)) << 1)
    }

    pub(super) fn alt_down(&self) -> bool {
        self.is_down(key::LEFT_ALT) || self.is_down(key::RIGHT_ALT)
    }

    pub fn windows_down(&self) -> bool {
        self.is_down(key::LEFT_WINDOWS) || self.is_down(key::RIGHT_WINDOWS)
    }

    /// Match a fresh key with exactly one Windows key and the requested modifiers.
    pub fn windows_chord(mut self, event: KeyEvent, shift: bool) -> bool {
        if event.transition != Transition::Down || self.is_down(event.key) {
            return false;
        }
        if shift {
            if self.shift_mask() == 0 {
                return false;
            }
            self.set(key::LEFT_SHIFT, false);
            self.set(key::RIGHT_SHIFT, false);
        }
        self.is_down(key::LEFT_WINDOWS) != self.is_down(key::RIGHT_WINDOWS)
            && !self.any_non_windows_down()
    }

    pub fn windows_alt_chord(mut self, event: KeyEvent) -> bool {
        if !self.alt_down() {
            return false;
        }
        self.set(key::LEFT_ALT, false);
        self.set(key::RIGHT_ALT, false);
        self.windows_chord(event, false)
    }

    fn any_non_windows_down(&self) -> bool {
        self.0
            .iter()
            .enumerate()
            .any(|(index, word)| *word & !windows_mask(index) != 0)
    }
}

#[derive(Clone, Copy)]
enum AltTabIntent {
    Switch(i32),
    Cancel,
}

pub struct InputSequence {
    config: InputConfig,
    pressed: PressedKeys,
    alt_active: bool,
    last_alt: AltKey,
    captured: PressedKeys,
    sequence: u64,
    next_sequence: u64,
    pending_alt_tab_replay: Option<(u64, AltTabIntent)>,
}

impl InputSequence {
    pub fn new(config: InputConfig, pressed: PressedKeys) -> Self {
        Self {
            config,
            pressed,
            alt_active: false,
            last_alt: AltKey::Left,
            captured: PressedKeys::default(),
            sequence: 0,
            next_sequence: 1,
            pending_alt_tab_replay: None,
        }
    }

    pub const fn active_sequence(&self) -> u64 {
        self.sequence
    }

    /// Physical events observed by the hook, excluding its own injected input.
    pub const fn pressed_keys(&self) -> PressedKeys {
        self.pressed
    }

    pub fn resync_pressed_keys(&mut self, pressed: PressedKeys) {
        self.pressed = pressed;
        self.captured = PressedKeys::default();
    }

    pub fn has_active_cleanup_state(&self) -> bool {
        self.alt_active || self.pending_alt_tab_replay.is_some()
    }

    /// Claim only after delivery succeeds. Modifiers may come up first,
    /// and Escape can overlap a held Tab.
    pub fn claim_key(&mut self, key: u16) {
        self.captured.set(key, true);
    }

    pub fn transition(&mut self, event: KeyEvent, switcher_ready: bool) -> HookDecision {
        if event.self_injected {
            return HookDecision::Pass;
        }
        let change = self.pressed.apply(event);
        if self.captured.is_down(event.key) {
            if !change.is_down {
                self.captured.set(event.key, false);
            } else if event.key == key::TAB
                && self.alt_active
                && switcher_ready
                && !self.pressed.control_down()
            {
                return HookDecision::Effect(self.begin_or_cycle(self.direction()));
            }
            return HookDecision::Suppress;
        }
        if change.was_down == change.is_down {
            return HookDecision::Pass;
        }

        self.track_alt(event);
        if self.config.custom_alt_tab
            && switcher_ready
            && let Some(decision) = self.alt_tab(event)
        {
            return decision;
        }
        HookDecision::Pass
    }

    pub fn fail_open_cleanup(
        &mut self,
        acknowledged: u64,
        rejected: u64,
    ) -> (u64, Option<AltFallback>) {
        let sequence = self.sequence;
        let alt_fallback = self.pending_alt_tab_replay.and_then(|(pending, intent)| {
            let AltTabIntent::Switch(steps) = intent else {
                return None;
            };
            (pending > acknowledged || pending == rejected).then_some(AltFallback {
                steps,
                alt_is_held: self.pressed.alt_down(),
                alt_key: self.last_alt,
                shift_mask: self.pressed.shift_mask(),
            })
        });

        self.alt_active = false;
        self.captured = PressedKeys::default();
        self.pending_alt_tab_replay = None;
        (sequence, alt_fallback)
    }

    pub fn capture_fail_open_event(&mut self, event: KeyEvent) {
        if event.self_injected {
            return;
        }
        let change = self.pressed.apply(event);
        if change.was_down == change.is_down {
            return;
        }
        self.track_alt(event);
        if self.alt_active
            && self.pressed.alt_down()
            && event.transition == Transition::Down
            && !matches!(
                event.key,
                key::TAB
                    | key::LEFT_ALT
                    | key::RIGHT_ALT
                    | key::LEFT_SHIFT
                    | key::RIGHT_SHIFT
            )
        {
            self.cancel_alt_tab();
        }
    }

    pub fn invalidate(&mut self) -> u64 {
        self.alt_active = false;
        self.captured = PressedKeys::default();
        self.sequence
    }

    pub fn discard_pending_alt_tab_replay(&mut self, sequence: u64) {
        if self
            .pending_alt_tab_replay
            .is_some_and(|(pending, _)| pending == sequence)
        {
            self.pending_alt_tab_replay = None;
        }
    }

    fn alt_tab(&mut self, event: KeyEvent) -> Option<HookDecision> {
        if event.key == key::LEFT_ALT || event.key == key::RIGHT_ALT {
            if event.transition == Transition::Up
                && self.alt_active
                && !self.pressed.alt_down()
            {
                return self.commit_alt_tab().map(HookDecision::EffectAndPass);
            }
            return self.alt_active.then_some(HookDecision::Pass);
        }
        if matches!(event.key, key::LEFT_SHIFT | key::RIGHT_SHIFT) {
            return self.alt_active.then_some(HookDecision::Pass);
        }
        if event.transition == Transition::Up {
            return None;
        }
        if event.key == key::TAB && self.pressed.alt_down() {
            if self.pressed.control_down() {
                return Some(HookDecision::Pass);
            }
            return Some(HookDecision::Effect(self.begin_or_cycle(self.direction())));
        }
        if self.alt_active && event.key == key::ESCAPE {
            self.cancel_alt_tab();
            return Some(HookDecision::Effect(SequenceEffect::Action(
                InputAction::AltTabCancel {
                    sequence: self.sequence,
                },
            )));
        }
        if self.alt_active {
            self.cancel_alt_tab();
            return Some(HookDecision::EffectAndPass(SequenceEffect::Action(
                InputAction::AltTabCancel {
                    sequence: self.sequence,
                },
            )));
        }
        None
    }

    fn cancel_alt_tab(&mut self) {
        self.alt_active = false;
        // Keep the sequence pending so cleanup can dismiss an already accepted UI
        // session if its cancellation action could not reach the mailbox.
        if let Some((pending, intent)) = self.pending_alt_tab_replay.as_mut()
            && *pending == self.sequence
        {
            *intent = AltTabIntent::Cancel;
        }
    }

    fn direction(&self) -> Direction {
        if self.pressed.shift_down() {
            Direction::Reverse
        } else {
            Direction::Forward
        }
    }

    /// The registered shell hotkey can arrive without the initial hook events.
    /// Reconcile physical modifiers before accepting subsequent cycles or Alt-up.
    pub fn desktop_alt_tab(
        &mut self,
        direction: Direction,
        is_down: impl Fn(u16) -> bool,
    ) -> Option<SequenceEffect> {
        if !self.config.custom_alt_tab {
            return None;
        }
        for key in [
            key::LEFT_ALT,
            key::RIGHT_ALT,
            key::LEFT_SHIFT,
            key::RIGHT_SHIFT,
            key::LEFT_CONTROL,
            key::RIGHT_CONTROL,
            key::TAB,
        ] {
            self.pressed.set(key, is_down(key));
        }
        self.captured.set(key::TAB, false);
        self.last_alt = if self.pressed.is_down(key::RIGHT_ALT) {
            AltKey::Right
        } else {
            AltKey::Left
        };
        Some(self.begin_or_cycle(direction))
    }

    /// A quick tap may already have ended before the desktop request arrives.
    pub fn commit_alt_tab(&mut self) -> Option<SequenceEffect> {
        if !std::mem::take(&mut self.alt_active) {
            return None;
        }
        self.pressed.set(key::LEFT_ALT, false);
        self.pressed.set(key::RIGHT_ALT, false);
        Some(SequenceEffect::Action(InputAction::AltTabCommit {
            sequence: self.sequence,
            captured_at: 0,
        }))
    }

    fn begin_or_cycle(&mut self, direction: Direction) -> SequenceEffect {
        if !self.alt_active {
            self.alt_active = true;
            self.sequence = self.next_sequence;
            self.next_sequence += 1;
            self.pending_alt_tab_replay = Some((
                self.sequence,
                AltTabIntent::Switch(direction_delta(direction)),
            ));
            return SequenceEffect::Action(InputAction::AltTabBegin {
                sequence: self.sequence,
                direction,
                captured_at: 0,
            });
        }
        if let Some((_, AltTabIntent::Switch(steps))) = self.pending_alt_tab_replay.as_mut()
        {
            *steps = steps.saturating_add(direction_delta(direction));
        }
        SequenceEffect::Cycle(direction)
    }

    fn track_alt(&mut self, event: KeyEvent) {
        if matches!(event.key, key if key == key::LEFT_ALT || key == key::RIGHT_ALT)
            && event.transition == Transition::Down
        {
            self.last_alt = if event.key == key::LEFT_ALT {
                AltKey::Left
            } else {
                AltKey::Right
            };
        }
    }
}

const fn direction_delta(direction: Direction) -> i32 {
    match direction {
        Direction::Forward => 1,
        Direction::Reverse => -1,
    }
}

#[test]
fn desktop_hotkey_and_hook_share_one_switch_sequence() {
    let mut input = InputSequence::new(InputConfig::default(), PressedKeys::default());
    assert!(
        input
            .desktop_alt_tab(Direction::Forward, |_| false)
            .is_none()
    );
    input.config.custom_alt_tab = true;
    let event = |key, transition| KeyEvent {
        key,
        transition,
        self_injected: false,
    };
    let held = |key| key == key::LEFT_ALT;
    assert!(matches!(
        input.desktop_alt_tab(Direction::Reverse, held),
        Some(SequenceEffect::Action(InputAction::AltTabBegin {
            sequence: 1,
            direction: Direction::Reverse,
            ..
        }))
    ));
    assert!(matches!(
        input.transition(event(key::TAB, Transition::Down), true),
        HookDecision::Effect(SequenceEffect::Cycle(Direction::Forward))
    ));
    assert!(matches!(
        input.transition(event(key::LEFT_ALT, Transition::Up), true),
        HookDecision::EffectAndPass(SequenceEffect::Action(InputAction::AltTabCommit {
            sequence: 1,
            ..
        }))
    ));
    assert!(input.commit_alt_tab().is_none());

    input.desktop_alt_tab(Direction::Forward, held).unwrap();
    assert!(matches!(
        input.desktop_alt_tab(Direction::Reverse, held),
        Some(SequenceEffect::Cycle(Direction::Reverse))
    ));
    assert!(matches!(
        input.transition(event(key::ESCAPE, Transition::Down), true),
        HookDecision::Effect(SequenceEffect::Action(InputAction::AltTabCancel {
            sequence: 2
        }))
    ));
    assert!(input.commit_alt_tab().is_none());

    input
        .desktop_alt_tab(Direction::Forward, |_| false)
        .unwrap();
    assert!(matches!(
        input.commit_alt_tab(),
        Some(SequenceEffect::Action(InputAction::AltTabCommit {
            sequence: 3,
            ..
        }))
    ));
    assert!(input.commit_alt_tab().is_none());
}

fn windows_mask(word: usize) -> u64 {
    let mut mask = 0_u64;
    for key in [key::LEFT_WINDOWS, key::RIGHT_WINDOWS] {
        if usize::from(key / 64) == word {
            mask |= 1_u64 << (key % 64);
        }
    }
    mask
}

pub const fn is_physical_keyboard_key(key: u16) -> bool {
    key <= 255
        && key != key::SHIFT
        && key != key::CONTROL
        && key != key::ALT
        && key != key::LEFT_BUTTON
        && key != key::RIGHT_BUTTON
        && key != key::MIDDLE_BUTTON
        && key != key::EXTRA_BUTTON_1
        && key != key::EXTRA_BUTTON_2
}
