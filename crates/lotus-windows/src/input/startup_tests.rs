use super::*;

fn pending_controller() -> (
    InputController,
    mpsc::SyncSender<Result<(), InputError>>,
    mpsc::SyncSender<()>,
) {
    let (_, receiver) = mpsc::sync_channel(MAILBOX_CAPACITY);
    let (ready, startup) = mpsc::sync_channel(1);
    let (resume, paused) = mpsc::sync_channel(1);
    let shared = Arc::new(Shared::new());
    let stop_shared = Arc::clone(&shared);
    let thread = thread::spawn(move || {
        let _ = paused.recv();
    });
    (
        InputController {
            receiver,
            shared,
            ready: Some(startup),
            start_deadline: Instant::now() + START_TIMEOUT,
            worker: BackgroundWorker::new(thread, move || {
                shutdown::request_controller_stop(&stop_shared);
            }),
        },
        ready,
        resume,
    )
}

#[test]
fn pending_startup_keeps_capture_disabled_until_ready_is_consumed() {
    let (mut controller, ready, resume) = pending_controller();
    controller.set_capability_readiness(true, true);
    assert_eq!(controller.shared.readiness.load(Ordering::Acquire), 0);
    assert!(!controller.is_healthy());
    assert!(controller.poll_startup().is_ok());
    assert!(!controller.is_started());
    ready.send(Ok(())).unwrap();
    assert!(controller.poll_startup().is_ok());
    controller.set_capability_readiness(true, true);
    assert!(controller.is_healthy());
    assert_eq!(
        controller.shared.readiness.load(Ordering::Acquire),
        CapabilityReadiness::SEARCH | CapabilityReadiness::SWITCHER
    );
    controller.request_stop();
    assert!(!controller.is_healthy());
    assert!(!controller.is_worker_finished());
    assert!(!controller.drain_action_batch().claim(1));
    resume.send(()).unwrap();
}

#[test]
fn startup_failure_retires_health_without_waiting_for_native_cleanup() {
    let (mut controller, ready, resume) = pending_controller();
    ready.send(Err(InputError::StartStopped)).unwrap();
    assert!(matches!(
        controller.poll_startup(),
        Err(InputError::StartStopped)
    ));
    assert!(controller.shared.stopping.load(Ordering::Acquire));
    assert!(!controller.is_started());
    assert!(!controller.is_worker_finished());
    assert!(controller.poll_startup().is_ok());
    resume.send(()).unwrap();
}

#[test]
fn startup_timeout_does_not_treat_a_blocked_hook_owner_as_finished() {
    let (mut controller, _ready, resume) = pending_controller();
    controller.start_deadline = Instant::now();
    assert!(matches!(
        controller.poll_startup(),
        Err(InputError::StartTimeout)
    ));
    controller.set_capability_readiness(true, true);
    assert_eq!(controller.shared.readiness.load(Ordering::Acquire), 0);
    assert!(!controller.is_worker_finished());
    resume.send(()).unwrap();
}
