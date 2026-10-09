use lotus_media::{MediaRefresh, MediaRefreshRequests};

#[test]
fn repeated_playback_events_need_only_one_wake() {
    let requests = MediaRefreshRequests::default();
    assert!(requests.request(MediaRefresh::Playback));
    assert!(!requests.request(MediaRefresh::Playback));
    assert_eq!(requests.take(), Some(MediaRefresh::Playback));
    assert_eq!(requests.take(), None);
}

#[test]
fn properties_changes_survive_either_callback_order() {
    for order in [
        [MediaRefresh::Playback, MediaRefresh::Properties],
        [MediaRefresh::Properties, MediaRefresh::Playback],
    ] {
        let requests = MediaRefreshRequests::default();
        assert!(requests.request(order[0]));
        assert!(!requests.request(order[1]));
        assert_eq!(requests.take(), Some(MediaRefresh::Properties));
    }
}

#[test]
fn callbacks_during_a_refresh_schedule_the_next_refresh() {
    let requests = MediaRefreshRequests::default();
    assert!(requests.request(MediaRefresh::Properties));
    assert_eq!(requests.take(), Some(MediaRefresh::Properties));
    assert!(requests.request(MediaRefresh::Playback));
    assert!(!requests.request(MediaRefresh::Properties));
    assert_eq!(requests.take(), Some(MediaRefresh::Properties));
    assert_eq!(requests.take(), None);
}

#[test]
fn an_empty_mailbox_has_no_refresh_work() {
    assert_eq!(MediaRefreshRequests::default().take(), None);
}
