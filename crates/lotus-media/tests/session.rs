use lotus_media::MediaSession;

#[derive(Debug, Eq, PartialEq)]
struct NativeSession {
    application: &'static str,
    incarnation: u64,
}

fn player(incarnation: u64) -> NativeSession {
    NativeSession {
        application: "player",
        incarnation,
    }
}

#[test]
fn a_queued_command_cannot_follow_a_change_before_the_worker_refreshes() {
    let observed = MediaSession::new(player(1)).unwrap();
    assert!(observed.resolve(observed.id(), &player(2)).is_none());
}

#[test]
fn a_refreshed_binding_rejects_commands_for_the_old_session() {
    let previous = MediaSession::new(player(1)).unwrap();
    let current = MediaSession::new(player(2)).unwrap();
    assert!(current.resolve(previous.id(), &player(2)).is_none());
}

#[test]
fn returning_to_the_same_session_does_not_revive_old_commands() {
    let previous = MediaSession::new(player(1)).unwrap();
    let replacement = MediaSession::new(player(1)).unwrap();
    assert!(replacement.resolve(previous.id(), &player(1)).is_none());
}

#[test]
fn a_valid_command_resolves_the_retained_observed_object() {
    let observed = MediaSession::new(player(1)).unwrap();
    let resolved = observed.resolve(observed.id(), &player(1)).unwrap();
    assert!(std::ptr::eq(resolved, observed.value()));
}
