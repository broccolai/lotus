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
    EffectAndPassCancellingStart(SequenceEffect),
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

    fn any_non_windows_down(&self) -> bool {
        self.0
            .iter()
            .enumerate()
            .any(|(index, word)| *word & !windows_mask(index) != 0)
    }

    fn any_windows_down(&self) -> bool {
        self.is_down(key::LEFT_WINDOWS) || self.is_down(key::RIGHT_WINDOWS)
    }

    fn another_windows_key_down(&self, key: u16) -> bool {
        [key::LEFT_WINDOWS, key::RIGHT_WINDOWS]
            .into_iter()
            .any(|windows_key| windows_key != key && self.is_down(windows_key))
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
    win_candidate: Option<u16>,
    win_disqualified: bool,
    alt_active: bool,
    last_alt: AltKey,
    captured: Option<u16>,
    sequence: u64,
    next_sequence: u64,
    pending_alt_tab_replay: Option<(u64, AltTabIntent)>,
}

impl InputSequence {
    pub fn new(config: InputConfig, pressed: PressedKeys) -> Self {
        Self {
            config,
            pressed,
            win_candidate: None,
            win_disqualified: false,
            alt_active: false,
            last_alt: AltKey::Left,
            captured: None,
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
        self.clear_win_candidate();
        self.captured = None;
    }

    pub fn has_active_cleanup_state(&self) -> bool {
        self.captured.is_some() || self.alt_active || self.pending_alt_tab_replay.is_some()
    }

    pub fn transition(
        &mut self,
        event: KeyEvent,
        search_ready: bool,
        switcher_ready: bool,
    ) -> (HookDecision, bool) {
        if event.self_injected {
            return (HookDecision::Pass, false);
        }
        let change = self.pressed.apply(event);
        let repeated_alt_tab = self.config.custom_alt_tab
            && switcher_ready
            && !self.pressed.control_down()
            && event.key == key::TAB
            && change.was_down
            && change.is_down;
        if repeated_alt_tab {
            if self.alt_active {
                let direction = if self.pressed.shift_down() {
                    Direction::Reverse
                } else {
                    Direction::Forward
                };
                self.record_alt_tab_cycle(direction);
                return (
                    HookDecision::Effect(SequenceEffect::Cycle(direction)),
                    false,
                );
            }
            if self.pressed.alt_down() || self.captured == Some(key::TAB) {
                return (HookDecision::Suppress, false);
            }
        }
        if change.was_down == change.is_down {
            return (HookDecision::Pass, false);
        }

        self.track_alt(event);
        if self.config.custom_alt_tab
            && switcher_ready
            && let Some(decision) = self.alt_tab(event)
        {
            return (decision, false);
        }
        if self.config.windows_key_search && search_ready {
            return self.windows_key(event);
        }
        (HookDecision::Pass, false)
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

        self.clear_win_candidate();
        self.alt_active = false;
        self.captured = None;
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
        self.clear_win_candidate();
    }

    pub fn invalidate(&mut self) -> u64 {
        self.clear_win_candidate();
        self.alt_active = false;
        self.captured = None;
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
                self.alt_active = false;
                self.captured = None;
                return Some(HookDecision::EffectAndPass(SequenceEffect::Action(
                    InputAction::AltTabCommit {
                        sequence: self.sequence,
                        captured_at: 0,
                    },
                )));
            }
            return self.alt_active.then_some(HookDecision::Pass);
        }
        if matches!(event.key, key::LEFT_SHIFT | key::RIGHT_SHIFT) {
            return self.alt_active.then_some(HookDecision::Pass);
        }
        if event.key == key::TAB
            && (self.pressed.alt_down()
                || self.alt_active
                || self.captured == Some(key::TAB))
        {
            if event.transition == Transition::Up {
                let captured = self.captured == Some(key::TAB);
                self.captured = None;
                return Some(if captured {
                    HookDecision::Suppress
                } else {
                    HookDecision::Pass
                });
            }
            if self.pressed.control_down() {
                return Some(HookDecision::Pass);
            }
            self.captured = Some(key::TAB);
            let direction = if self.pressed.shift_down() {
                Direction::Reverse
            } else {
                Direction::Forward
            };
            if self.alt_active {
                self.record_alt_tab_cycle(direction);
                return Some(HookDecision::Effect(SequenceEffect::Cycle(direction)));
            }
            self.alt_active = true;
            self.sequence = self.next_sequence;
            self.next_sequence += 1;
            self.pending_alt_tab_replay = Some((
                self.sequence,
                AltTabIntent::Switch(direction_delta(direction)),
            ));
            return Some(HookDecision::Effect(SequenceEffect::Action(
                InputAction::AltTabBegin {
                    sequence: self.sequence,
                    direction,
                    captured_at: 0,
                },
            )));
        }
        if event.key == key::ESCAPE
            && (self.alt_active || self.captured == Some(key::ESCAPE))
        {
            if event.transition == Transition::Up {
                let captured = self.captured == Some(key::ESCAPE);
                self.captured = None;
                return Some(if captured {
                    HookDecision::Suppress
                } else {
                    HookDecision::Pass
                });
            }
            self.cancel_alt_tab();
            self.captured = Some(key::ESCAPE);
            return Some(HookDecision::Effect(SequenceEffect::Action(
                InputAction::AltTabCancel {
                    sequence: self.sequence,
                },
            )));
        }
        if self.alt_active && event.transition == Transition::Down {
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

    fn record_alt_tab_cycle(&mut self, direction: Direction) {
        if let Some((_, AltTabIntent::Switch(steps))) = self.pending_alt_tab_replay.as_mut()
        {
            *steps = steps.saturating_add(direction_delta(direction));
        }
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

    fn windows_key(&mut self, event: KeyEvent) -> (HookDecision, bool) {
        let was_disqualified = self.win_disqualified;
        if is_windows_key(event.key) {
            match event.transition {
                Transition::Down if self.win_candidate.is_none() => {
                    self.win_candidate = Some(event.key);
                    self.win_disqualified = self.pressed.any_non_windows_down()
                        || self.pressed.another_windows_key_down(event.key);
                }
                Transition::Down => self.win_disqualified = true,
                Transition::Up
                    if self.win_candidate == Some(event.key)
                        && !self.win_disqualified
                        && !self.pressed.any_windows_down() =>
                {
                    self.clear_win_candidate();
                    self.sequence = self.next_sequence;
                    self.next_sequence += 1;
                    return (
                        HookDecision::EffectAndPassCancellingStart(SequenceEffect::Action(
                            InputAction::ToggleSearch {
                                sequence: self.sequence,
                                captured_at: 0,
                            },
                        )),
                        false,
                    );
                }
                Transition::Up if !self.pressed.any_windows_down() => {
                    self.clear_win_candidate();
                }
                Transition::Up => {}
            }
        } else if event.transition == Transition::Down && self.win_candidate.is_some() {
            self.win_disqualified = true;
        }

        (
            HookDecision::Pass,
            !was_disqualified && self.win_disqualified,
        )
    }

    fn clear_win_candidate(&mut self) {
        self.win_candidate = None;
        self.win_disqualified = false;
    }
}

const fn direction_delta(direction: Direction) -> i32 {
    match direction {
        Direction::Forward => 1,
        Direction::Reverse => -1,
    }
}

const fn is_windows_key(key: u16) -> bool {
    key == key::LEFT_WINDOWS || key == key::RIGHT_WINDOWS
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
