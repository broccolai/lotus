use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use super::{UpdateResult, UpdateWorker};
use crate::UpdateError;

const TIMEOUT: Duration = Duration::from_secs(5);

#[test]
fn completed_work_stays_busy_until_its_result_is_consumed() {
    let worker = UpdateWorker::new();
    let (notified, notification) = mpsc::channel();
    assert!(
        worker
            .spawn(
                "test-update",
                || Err(UpdateError::NoEligibleRelease),
                UpdateResult::Checked,
                move || notified.send(()).unwrap(),
            )
            .unwrap()
    );
    notification.recv_timeout(TIMEOUT).unwrap();
    assert!(
        !worker
            .spawn(
                "test-overlap",
                || panic!("overlapping work must not run"),
                UpdateResult::Checked,
                || {},
            )
            .unwrap()
    );
    assert!(matches!(
        worker.drain().next(),
        Some(UpdateResult::Checked(Err(UpdateError::NoEligibleRelease)))
    ));
    assert!(!worker.working.load(Ordering::Acquire));
}

#[test]
fn consuming_a_completion_allows_the_next_operation() {
    let worker = UpdateWorker::new();
    for _ in 0..2 {
        let (notified, notification) = mpsc::channel();
        assert!(
            worker
                .spawn(
                    "test-update",
                    || Err(UpdateError::NoEligibleRelease),
                    UpdateResult::Checked,
                    move || notified.send(()).unwrap(),
                )
                .unwrap()
        );
        notification.recv_timeout(TIMEOUT).unwrap();
        assert!(matches!(
            worker.drain().next(),
            Some(UpdateResult::Checked(Err(UpdateError::NoEligibleRelease)))
        ));
        assert!(worker.drain().next().is_none());
    }
}

#[test]
fn a_panicked_check_publishes_an_error_and_can_be_retried() {
    let worker = UpdateWorker::new();
    let (notified, notification) = mpsc::channel();
    assert!(
        worker
            .spawn(
                "test-panic",
                || panic!("check failed unexpectedly"),
                UpdateResult::Checked,
                move || notified.send(()).unwrap(),
            )
            .unwrap()
    );
    notification.recv_timeout(TIMEOUT).unwrap();
    assert!(matches!(
        worker.drain().next(),
        Some(UpdateResult::Checked(Err(UpdateError::WorkerPanicked)))
    ));
    let (notified, notification) = mpsc::channel();
    assert!(
        worker
            .spawn(
                "test-retry",
                || Err(UpdateError::NoEligibleRelease),
                UpdateResult::Checked,
                move || notified.send(()).unwrap(),
            )
            .unwrap()
    );
    notification.recv_timeout(TIMEOUT).unwrap();
    assert!(matches!(
        worker.drain().next(),
        Some(UpdateResult::Checked(Err(UpdateError::NoEligibleRelease)))
    ));
}

#[test]
fn a_panicked_download_preserves_its_operation_kind() {
    let worker = UpdateWorker::new();
    let (notified, notification) = mpsc::channel();
    assert!(
        worker
            .spawn(
                "test-download-panic",
                || panic!("download failed unexpectedly"),
                UpdateResult::Staged,
                move || notified.send(()).unwrap(),
            )
            .unwrap()
    );
    notification.recv_timeout(TIMEOUT).unwrap();
    assert!(matches!(
        worker.drain().next(),
        Some(UpdateResult::Staged(Err(UpdateError::WorkerPanicked)))
    ));
    assert!(!worker.working.load(Ordering::Acquire));
}

#[test]
fn dropping_the_receiver_releases_the_running_operation() {
    struct NotifyOnDrop(mpsc::Sender<()>);
    impl Drop for NotifyOnDrop {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    let worker = UpdateWorker::new();
    let working = worker.working.clone();
    let (resume, paused) = mpsc::channel();
    let (finished, completion) = mpsc::channel();
    let finished = NotifyOnDrop(finished);
    assert!(
        worker
            .spawn(
                "test-disconnected",
                move || {
                    paused.recv_timeout(TIMEOUT).unwrap();
                    Err(UpdateError::NoEligibleRelease)
                },
                UpdateResult::Checked,
                move || {
                    let _finished = finished;
                    panic!("a disconnected owner must not be notified");
                },
            )
            .unwrap()
    );
    drop(worker);
    resume.send(()).unwrap();
    // The unused wake closure is dropped after the failed send releases the lease.
    completion.recv_timeout(TIMEOUT).unwrap();
    assert!(!working.load(Ordering::Acquire));
}
