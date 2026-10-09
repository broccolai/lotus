use lotus_core::input::{
    AltFallback, AltKey, AltTabReplay, PressedKeys, REPLAY_BATCH_CAPACITY, ReplayKey,
    Transition, key,
};

fn pressed<const N: usize>(keys: [u16; N]) -> PressedKeys {
    let mut pressed = PressedKeys::default();
    for key in keys {
        pressed.set(key, true);
    }
    pressed
}

fn replay(steps: i32, alt_is_held: bool, shift_mask: u8) -> AltTabReplay {
    AltTabReplay::new(AltFallback {
        steps,
        alt_is_held,
        alt_key: AltKey::Left,
        shift_mask,
    })
}

fn drain(mut replay: AltTabReplay) -> Vec<ReplayKey> {
    let mut result = Vec::new();
    while !replay.is_complete() {
        let batch = replay
            .pending_keys()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        replay.acknowledge(batch.len());
        result.extend(batch);
        assert!(
            result.len() < 512,
            "small replay must make bounded progress"
        );
    }
    result
}

#[test]
fn multiple_cycles_keep_alt_held_until_the_last_tab() {
    let keys = drain(replay(3, false, 0));
    assert_eq!(
        keys.first(),
        Some(&ReplayKey {
            key: key::LEFT_ALT,
            transition: Transition::Down
        })
    );
    assert_eq!(
        keys.last(),
        Some(&ReplayKey {
            key: key::LEFT_ALT,
            transition: Transition::Up
        })
    );
    assert_eq!(
        keys.iter()
            .filter(|event| event.key == key::LEFT_ALT)
            .count(),
        2
    );
    assert_eq!(
        keys.iter()
            .filter(|event| event.key == key::TAB && event.transition == Transition::Down)
            .count(),
        3
    );
}

#[test]
fn partial_delivery_resumes_without_repeating_the_prefix() {
    let mut replay = replay(3, false, 0);
    let original = replay
        .pending_keys()
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    replay.acknowledge(3);
    assert_eq!(drain(replay), original[3..]);
}

#[test]
fn zero_delivery_keeps_the_same_pending_batch() {
    let mut replay = replay(-2, false, 0);
    let original = replay.pending_keys();
    replay.acknowledge(0);
    assert_eq!(replay.pending_keys(), original);
}

#[test]
fn huge_sequences_yield_bounded_batches_with_no_allocation() {
    let mut replay = replay(i32::MIN, false, 0);
    assert_eq!(
        replay.pending_keys().into_iter().flatten().count(),
        REPLAY_BATCH_CAPACITY
    );
    replay.acknowledge(REPLAY_BATCH_CAPACITY);
    assert!(!replay.is_complete());
    assert!(
        replay
            .pending_keys()
            .into_iter()
            .flatten()
            .all(|event| event.key == key::TAB)
    );
}

#[test]
fn cancelling_partial_delivery_releases_owned_keys() {
    let mut replay = replay(-3, false, 0);
    replay.acknowledge(3); // Alt down, Shift down, Tab down.
    assert_eq!(
        replay
            .abort_keys(pressed([]))
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        [
            ReplayKey {
                key: key::TAB,
                transition: Transition::Up
            },
            ReplayKey {
                key: key::LEFT_SHIFT,
                transition: Transition::Up
            },
            ReplayKey {
                key: key::LEFT_ALT,
                transition: Transition::Up
            },
        ]
    );
}

#[test]
fn cancelling_restores_only_physical_shift_keys_still_held() {
    let mut replay = replay(3, true, 3);
    replay.acknowledge(2); // Temporarily release both physical Shift keys.
    assert_eq!(
        replay
            .abort_keys(pressed([key::LEFT_ALT, key::RIGHT_SHIFT]))
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        [ReplayKey {
            key: key::RIGHT_SHIFT,
            transition: Transition::Down
        },]
    );
}

#[test]
fn reverse_replay_preserves_existing_physical_modifiers() {
    let keys = drain(replay(-2, true, 2));
    assert!(keys.iter().all(|event| event.key == key::TAB));
    assert_eq!(keys.len(), 4);
}

#[test]
fn zero_net_cycles_do_not_toggle_modifiers() {
    let replay = replay(0, false, 3);
    assert!(replay.is_complete());
    assert_eq!(
        replay
            .pending_keys()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>(),
        []
    );
}

#[test]
fn full_batches_yield_between_tab_strokes() {
    let mut replay = replay(20, false, 0);
    while !replay.is_complete() {
        let keys = replay
            .pending_keys()
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        assert_ne!(
            keys.last(),
            Some(&ReplayKey {
                key: key::TAB,
                transition: Transition::Down
            })
        );
        replay.acknowledge(keys.len());
    }
}

#[test]
fn releasing_alt_before_replay_starts_creates_one_synthetic_session() {
    let mut replay = replay(2, true, 0);
    replay.refresh_modifiers(pressed([]));
    let keys = drain(replay);
    assert_eq!(
        keys.first(),
        Some(&ReplayKey {
            key: key::LEFT_ALT,
            transition: Transition::Down
        })
    );
    assert_eq!(
        keys.last(),
        Some(&ReplayKey {
            key: key::LEFT_ALT,
            transition: Transition::Up
        })
    );
}

#[test]
fn physical_alt_release_mid_replay_does_not_type_tabs_into_the_application() {
    let mut replay = replay(20, true, 0);
    replay.acknowledge(16);
    replay.refresh_modifiers(pressed([]));
    assert!(replay.is_complete());
    assert_eq!(drain(replay), []);
}

#[test]
fn released_physical_shift_is_not_restored_as_a_stuck_modifier() {
    let mut replay = replay(20, false, 3);
    replay.acknowledge(3); // Both Shift keys up, synthetic Alt down.
    replay.refresh_modifiers(pressed([key::RIGHT_SHIFT]));
    let remaining = drain(replay);
    assert!(!remaining.contains(&ReplayKey {
        key: key::LEFT_SHIFT,
        transition: Transition::Down
    }));
    assert!(remaining.contains(&ReplayKey {
        key: key::RIGHT_SHIFT,
        transition: Transition::Down
    }));
}

#[test]
fn a_physical_press_takes_over_synthetic_alt_ownership() {
    let mut replay = replay(20, false, 0);
    replay.acknowledge(3);
    replay.refresh_modifiers(pressed([key::LEFT_ALT]));
    let remaining = drain(replay);
    assert!(!remaining.contains(&ReplayKey {
        key: key::LEFT_ALT,
        transition: Transition::Up
    }));
}

#[test]
fn taking_over_then_releasing_synthetic_alt_commits_the_session() {
    let mut replay = replay(20, false, 0);
    replay.acknowledge(3);
    replay.refresh_modifiers(pressed([key::LEFT_ALT]));
    replay.refresh_modifiers(pressed([]));
    assert!(replay.is_complete());
}

#[test]
fn reverse_direction_survives_physical_shift_release() {
    let mut replay = replay(-20, false, 1);
    replay.acknowledge(3);
    replay.refresh_modifiers(pressed([]));
    let remaining = drain(replay);
    assert_eq!(
        remaining.first(),
        Some(&ReplayKey {
            key: key::LEFT_SHIFT,
            transition: Transition::Down
        })
    );
    assert!(remaining.contains(&ReplayKey {
        key: key::LEFT_SHIFT,
        transition: Transition::Up
    }));
}

#[test]
fn physical_shift_takes_over_synthetic_ownership() {
    let mut replay = replay(-20, false, 0);
    replay.acknowledge(4);
    replay.refresh_modifiers(pressed([key::LEFT_SHIFT]));
    let remaining = drain(replay);
    assert!(!remaining.contains(&ReplayKey {
        key: key::LEFT_SHIFT,
        transition: Transition::Up
    }));
}

#[test]
fn every_partial_delivery_size_preserves_native_cycles_and_restores_modifiers() {
    use std::collections::BTreeSet;

    for steps in -5_i32..=5 {
        for alt_held in [false, true] {
            for shift_mask in 0_u8..=3 {
                for delivery in 1..=REPLAY_BATCH_CAPACITY {
                    let mut replay = replay(steps, alt_held, shift_mask);
                    let initial = [
                        alt_held.then_some(key::LEFT_ALT),
                        (shift_mask & 1 != 0).then_some(key::LEFT_SHIFT),
                        (shift_mask & 2 != 0).then_some(key::RIGHT_SHIFT),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<BTreeSet<_>>();
                    let mut effective = initial.clone();
                    let mut cycles = 0;
                    let mut attempts = 0;
                    while !replay.is_complete() {
                        let delivered = replay
                            .pending_keys()
                            .into_iter()
                            .flatten()
                            .take(delivery)
                            .collect::<Vec<_>>();
                        assert_ne!(delivered, []);
                        for event in &delivered {
                            if event.transition == Transition::Down {
                                effective.insert(event.key);
                            } else {
                                effective.remove(&event.key);
                            }
                            if event.key == key::TAB && event.transition == Transition::Down
                            {
                                assert!(effective.contains(&key::LEFT_ALT));
                                assert_eq!(
                                    effective.contains(&key::LEFT_SHIFT)
                                        || effective.contains(&key::RIGHT_SHIFT),
                                    steps < 0
                                );
                                cycles += 1;
                            }
                        }
                        replay.acknowledge(delivered.len());
                        attempts += 1;
                        assert!(attempts < 64);
                    }
                    assert_eq!(cycles, steps.unsigned_abs());
                    assert_eq!(effective, initial);
                }
            }
        }
    }
}

fn physical(key: u16, transition: Transition) -> lotus_core::input::KeyEvent {
    lotus_core::input::KeyEvent {
        key,
        transition,
        self_injected: false,
    }
}

fn injected(event: ReplayKey) -> lotus_core::input::KeyEvent {
    lotus_core::input::KeyEvent {
        key: event.key,
        transition: event.transition,
        self_injected: true,
    }
}

#[test]
fn an_alt_release_and_repress_between_batches_does_not_resume_the_committed_session() {
    let mut replay = replay(20, true, 0);
    replay.acknowledge(16);
    replay.observe_key(physical(key::LEFT_ALT, Transition::Up));
    replay.observe_key(physical(key::LEFT_ALT, Transition::Down));
    replay.refresh_modifiers(pressed([key::LEFT_ALT]));
    assert!(replay.is_complete());
    assert_eq!(drain(replay), []);
}

#[test]
fn a_fresh_shift_press_is_released_again_for_forward_cycles() {
    let mut replay = replay(20, true, 1);
    replay.acknowledge(3); // Shift up, Tab down/up.
    replay.observe_key(physical(key::LEFT_SHIFT, Transition::Up));
    replay.observe_key(physical(key::LEFT_SHIFT, Transition::Down));
    replay.refresh_modifiers(pressed([key::LEFT_ALT, key::LEFT_SHIFT]));
    assert_eq!(
        replay.pending_keys()[0],
        Some(ReplayKey {
            key: key::LEFT_SHIFT,
            transition: Transition::Up
        })
    );
}

#[test]
fn physical_takeover_and_release_during_delivery_do_not_regenerate_the_acknowledged_prefix()
{
    let mut delivery = replay(20, false, 0).begin_batch();
    let submitted = *delivery.keys();
    for event in submitted.into_iter().flatten().take(3) {
        delivery.observe_key(injected(event));
    }
    delivery.observe_key(physical(key::LEFT_ALT, Transition::Down));
    delivery.observe_key(physical(key::LEFT_ALT, Transition::Up));
    delivery.observe_key(physical(key::LEFT_ALT, Transition::Down));
    assert_eq!(delivery.keys(), &submitted);
    let replay = delivery.finish(3);
    assert!(replay.is_complete());
    assert_eq!(drain(replay), []);
}

#[test]
fn a_physical_press_before_injection_is_restored_after_an_already_submitted_release() {
    let mut delivery = replay(1, false, 0).begin_batch();
    delivery.observe_key(physical(key::LEFT_ALT, Transition::Down));
    let submitted = *delivery.keys();
    for event in submitted.into_iter().flatten() {
        delivery.observe_key(injected(event));
    }
    let replay = delivery.finish(4);
    assert_eq!(
        drain(replay),
        [ReplayKey {
            key: key::LEFT_ALT,
            transition: Transition::Down
        }]
    );
}

#[test]
fn a_physical_release_does_not_restore_a_modifier_after_an_in_flight_synthetic_release() {
    let mut delivery = replay(1, false, 0).begin_batch();
    delivery.observe_key(physical(key::LEFT_ALT, Transition::Down));
    for event in (*delivery.keys()).into_iter().flatten() {
        delivery.observe_key(injected(event));
    }
    delivery.observe_key(physical(key::LEFT_ALT, Transition::Up));
    assert!(delivery.finish(4).is_complete());
}

#[test]
fn physical_shift_takeover_during_partial_delivery_survives_cleanup() {
    let mut delivery = replay(-20, false, 0).begin_batch();
    for event in (*delivery.keys()).into_iter().flatten().take(4) {
        delivery.observe_key(injected(event));
    }
    delivery.observe_key(physical(key::LEFT_SHIFT, Transition::Down));
    let replay = delivery.finish(4);
    let cleanup = replay
        .abort_keys(pressed([key::LEFT_SHIFT]))
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(
        cleanup,
        [ReplayKey {
            key: key::LEFT_ALT,
            transition: Transition::Up
        }]
    );
}

#[test]
fn hook_observations_and_api_delivery_counts_acknowledge_each_prefix_once() {
    for steps in [-20, -3, 0, 3, 20] {
        for delivered in 0..=REPLAY_BATCH_CAPACITY {
            for observed in 0..=delivered {
                let replay = replay(steps, false, 0);
                let mut expected = replay;
                expected.acknowledge(delivered);
                let mut delivery = replay.begin_batch();
                for event in (*delivery.keys()).into_iter().flatten().take(observed) {
                    delivery.observe_key(injected(event));
                }
                assert_eq!(drain(delivery.finish(delivered)), drain(expected));
            }
        }
    }
}

#[test]
fn unrelated_own_injection_does_not_advance_the_submitted_batch() {
    let mut delivery = replay(2, false, 0).begin_batch();
    delivery.observe_key(injected(ReplayKey {
        key: 0xE8,
        transition: Transition::Down,
    }));
    delivery.observe_key(injected(ReplayKey {
        key: 0xE8,
        transition: Transition::Up,
    }));
    assert_eq!(drain(delivery.finish(0)), drain(replay(2, false, 0)));
}
