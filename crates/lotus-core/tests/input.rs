use lotus_core::input::{
    CycleDirection, HookDecision, InputAction, InputConfig, InputSequence, KeyEvent,
    PressedKeys, SequenceEffect, Transition, key,
};

fn sequence() -> InputSequence {
    InputSequence::new(
        InputConfig {
            windows_key_search: true,
            custom_alt_tab: true,
        },
        PressedKeys::default(),
    )
}

fn apply(sequence: &mut InputSequence, key: u16, transition: Transition) -> HookDecision {
    sequence
        .transition(
            KeyEvent {
                key,
                transition,
                self_injected: false,
            },
            true,
            true,
        )
        .0
}

fn begin_alt_tab(sequence: &mut InputSequence) {
    let _ = apply(sequence, key::LEFT_ALT, Transition::Down);
    assert!(matches!(
        apply(sequence, key::TAB, Transition::Down),
        HookDecision::Effect(SequenceEffect::Action(InputAction::AltTabBegin {
            direction: CycleDirection::Forward,
            ..
        }))
    ));
    let _ = apply(sequence, key::TAB, Transition::Up);
}

#[test]
fn pressing_shift_during_alt_tab_changes_direction_without_cancelling() {
    let mut sequence = sequence();
    begin_alt_tab(&mut sequence);
    assert!(matches!(
        apply(&mut sequence, key::LEFT_SHIFT, Transition::Down),
        HookDecision::Pass
    ));
    assert!(matches!(
        apply(&mut sequence, key::TAB, Transition::Down),
        HookDecision::Effect(SequenceEffect::Cycle(CycleDirection::Reverse))
    ));
}

#[test]
fn alt_tab_commits_only_after_both_alt_keys_are_released() {
    let mut sequence = sequence();
    let _ = apply(&mut sequence, key::RIGHT_ALT, Transition::Down);
    begin_alt_tab(&mut sequence);
    assert!(matches!(
        apply(&mut sequence, key::LEFT_ALT, Transition::Up),
        HookDecision::Pass
    ));
    assert!(matches!(
        apply(&mut sequence, key::RIGHT_ALT, Transition::Up),
        HookDecision::EffectAndPass(SequenceEffect::Action(
            InputAction::AltTabCommit { .. }
        ))
    ));
}

#[test]
fn windows_shortcuts_pass_through_and_do_not_toggle_search() {
    let mut sequence = sequence();
    assert!(matches!(
        apply(&mut sequence, key::LEFT_WINDOWS, Transition::Down),
        HookDecision::Pass
    ));
    assert!(matches!(
        apply(&mut sequence, u16::from(b'E'), Transition::Down),
        HookDecision::Pass
    ));
    assert!(matches!(
        apply(&mut sequence, key::LEFT_WINDOWS, Transition::Up),
        HookDecision::Pass
    ));
    let _ = apply(&mut sequence, u16::from(b'E'), Transition::Up);
    let _ = apply(&mut sequence, key::LEFT_WINDOWS, Transition::Down);
    assert!(matches!(
        apply(&mut sequence, key::LEFT_WINDOWS, Transition::Up),
        HookDecision::EffectAndPassCancellingStart(SequenceEffect::Action(
            InputAction::ToggleSearch { .. }
        ))
    ));
}

#[test]
fn unavailable_presentations_never_capture_alt_tab() {
    let mut sequence = sequence();
    for key in [key::LEFT_ALT, key::TAB] {
        let (decision, _) = sequence.transition(
            KeyEvent {
                key,
                transition: Transition::Down,
                self_injected: false,
            },
            false,
            false,
        );
        assert!(matches!(decision, HookDecision::Pass));
    }
    assert!(!sequence.has_active_cleanup_state());
}

#[test]
fn self_injected_keys_do_not_start_shortcut_sequences() {
    let mut sequence = sequence();
    for transition in [Transition::Down, Transition::Up] {
        let (decision, _) = sequence.transition(
            KeyEvent {
                key: key::LEFT_WINDOWS,
                transition,
                self_injected: true,
            },
            true,
            true,
        );
        assert!(matches!(decision, HookDecision::Pass));
    }
    assert_eq!(sequence.active_sequence(), 0);
}

#[test]
fn unclaimed_alt_tab_replays_once_when_entering_fail_open() {
    let mut sequence = sequence();
    begin_alt_tab(&mut sequence);
    let active = sequence.active_sequence();
    let (cancelled, fallback) = sequence.fail_open_cleanup(0);
    assert_eq!(cancelled, active);
    let fallback = fallback.expect("uncaptured Alt+Tab should fall back to Windows");
    assert_eq!(fallback.steps, 1);
    assert!(fallback.alt_is_held);
    assert!(sequence.fail_open_cleanup(0).1.is_none());
}

#[test]
fn acknowledged_alt_tab_does_not_replay_during_cleanup() {
    let mut sequence = sequence();
    begin_alt_tab(&mut sequence);
    assert!(
        sequence
            .fail_open_cleanup(sequence.active_sequence())
            .1
            .is_none()
    );
}

#[test]
fn control_alt_tab_remains_a_native_windows_shortcut() {
    for control in [key::LEFT_CONTROL, key::RIGHT_CONTROL] {
        let mut sequence = sequence();
        for key in [control, key::LEFT_ALT, key::TAB, key::TAB] {
            assert!(matches!(
                apply(&mut sequence, key, Transition::Down),
                HookDecision::Pass
            ));
        }
        assert!(!sequence.has_active_cleanup_state());
        for key in [key::TAB, key::LEFT_ALT, control] {
            assert!(matches!(
                apply(&mut sequence, key, Transition::Up),
                HookDecision::Pass
            ));
        }
    }
}
