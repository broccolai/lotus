use std::sync::{Arc, mpsc};
use std::thread;

use lotus_media::{MediaEvent, MediaMailbox};

fn message(event: Option<MediaEvent>) -> Option<String> {
    match event {
        Some(MediaEvent::Unavailable(message)) => Some(message),
        Some(MediaEvent::Snapshot(_)) => panic!("unexpected snapshot"),
        None => None,
    }
}

#[test]
fn only_the_latest_observation_is_retained_and_consumed_once() {
    let mailbox = MediaMailbox::new(true);
    let state = mailbox.state();
    for index in 0..1000 {
        assert!(mailbox.publish(state, MediaEvent::Unavailable(index.to_string())));
    }
    assert_eq!(message(mailbox.take()), Some("999".into()));
    assert_eq!(message(mailbox.take()), None);
}

#[test]
fn disabling_rejects_both_pending_and_in_flight_observations() {
    let mailbox = MediaMailbox::new(true);
    let old = mailbox.state();
    assert!(mailbox.publish(old, MediaEvent::Snapshot(None)));
    assert!(mailbox.set_enabled(false));
    assert!(!mailbox.accepts(old));
    assert!(!mailbox.publish(old, MediaEvent::Snapshot(None)));
    assert_eq!(message(mailbox.take()), None);
}

#[test]
fn reenable_cannot_accept_an_observation_from_the_previous_enabled_session() {
    let mailbox = MediaMailbox::new(true);
    let old = mailbox.state();
    mailbox.set_enabled(false);
    mailbox.set_enabled(true);
    let current = mailbox.state();
    assert_ne!(current, old);
    assert!(!mailbox.publish(old, MediaEvent::Unavailable("stale".into())));
    assert!(mailbox.publish(current, MediaEvent::Unavailable("current".into())));
    assert_eq!(message(mailbox.take()), Some("current".into()));
}

#[test]
fn unchanged_configuration_keeps_its_pending_observation() {
    let mailbox = MediaMailbox::new(true);
    let state = mailbox.state();
    assert!(mailbox.publish(state, MediaEvent::Unavailable("ready".into())));
    assert!(!mailbox.set_enabled(true));
    assert_eq!(mailbox.state(), state);
    assert_eq!(message(mailbox.take()), Some("ready".into()));
}

#[test]
fn stopping_is_terminal_and_discards_pending_and_late_work() {
    let mailbox = MediaMailbox::new(true);
    let old = mailbox.state();
    mailbox.publish(old, MediaEvent::Snapshot(None));
    mailbox.stop();
    assert!(mailbox.state().is_stopped());
    assert!(!mailbox.state().is_enabled());
    assert!(!mailbox.set_enabled(true));
    assert!(!mailbox.set_enabled(false));
    assert!(!mailbox.publish(old, MediaEvent::Snapshot(None)));
    assert_eq!(message(mailbox.take()), None);
}

#[test]
fn configuration_changes_do_not_wait_for_an_in_flight_operation() {
    let mailbox = Arc::new(MediaMailbox::new(true));
    let worker_mailbox = Arc::clone(&mailbox);
    let (captured, started) = mpsc::sync_channel(1);
    let (resume, paused) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let state = worker_mailbox.state();
        captured.send(()).unwrap();
        paused.recv().unwrap();
        worker_mailbox.publish(state, MediaEvent::Unavailable("retired".into()))
    });
    started.recv().unwrap();
    assert!(mailbox.set_enabled(false));
    assert!(mailbox.set_enabled(true));
    let current = mailbox.state();
    assert!(mailbox.publish(current, MediaEvent::Unavailable("new".into())));
    resume.send(()).unwrap();
    assert!(!worker.join().unwrap());
    assert_eq!(message(mailbox.take()), Some("new".into()));
}
