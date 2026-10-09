use lotus_dock::scene::{
    DockAnchor, DockHitTarget, DockIcon, DockMetrics, DockScene, MediaItem, MediaSymbols,
    SystemStatusItem, SystemStatusKind,
};
use lotus_media::{MediaControls, MediaHitTarget, MediaSession, PlaybackState};

fn media() -> MediaItem<u8> {
    MediaItem {
        session: MediaSession::new(()).unwrap().id(),
        source_id: "player".into(),
        title: "Track".into(),
        artist: "Artist".into(),
        show_metadata: true,
        artwork: DockIcon::Embedded(1),
        controls: MediaControls {
            previous: true,
            play: true,
            pause: true,
            next: true,
        },
        playback: PlaybackState::Paused,
        symbols: MediaSymbols {
            previous: 2,
            play: 3,
            pause: 4,
            next: 5,
        },
    }
}

fn scene(media: Option<MediaItem<u8>>) -> DockScene<u8> {
    let mut scene =
        DockScene::new(96, DockMetrics::defaults(), DockIcon::Embedded(0), vec![]).unwrap();
    scene.set_launcher_button_visible(false);
    scene.replace_media(media);
    scene.replace_status_items(vec![SystemStatusItem::icon(SystemStatusKind::Volume, 6)]);
    scene
}

fn press(scene: &mut DockScene<u8>, target: DockHitTarget) {
    scene.set_hovered(Some(target));
    scene.set_pressed(Some(target));
}

#[test]
fn rebuilding_an_auxiliary_panel_preserves_a_stable_status_click() {
    let mut previous = scene(None);
    let target = DockHitTarget::SystemStatus(SystemStatusKind::Volume);
    press(&mut previous, target);
    let mut current = scene(None);
    current.retain_interaction_from(&previous);
    assert_eq!(current.interaction(), previous.interaction());
}

#[test]
fn status_icon_changes_preserve_input() {
    let mut scene = scene(None);
    let target = DockHitTarget::SystemStatus(SystemStatusKind::Volume);
    press(&mut scene, target);
    assert!(
        !scene.replace_status_items(vec![SystemStatusItem::icon(
            SystemStatusKind::Volume,
            7
        )])
    );
    assert_eq!(scene.interaction().pressed, Some(target));
}

#[test]
fn removing_a_status_target_cancels_its_click() {
    let mut scene = scene(None);
    press(
        &mut scene,
        DockHitTarget::SystemStatus(SystemStatusKind::Volume),
    );
    assert!(scene.replace_status_items(vec![]));
    assert_eq!(scene.interaction().pressed, None);
    assert_eq!(scene.interaction().hovered, None);
}

#[test]
fn reordering_status_controls_cancels_the_old_hit_geometry() {
    let mut scene = scene(None);
    scene.replace_status_items(vec![
        SystemStatusItem::icon(SystemStatusKind::Volume, 6),
        SystemStatusItem::icon(SystemStatusKind::Network, 7),
    ]);
    press(
        &mut scene,
        DockHitTarget::SystemStatus(SystemStatusKind::Volume),
    );
    assert!(scene.replace_status_items(vec![
        SystemStatusItem::icon(SystemStatusKind::Network, 7),
        SystemStatusItem::icon(SystemStatusKind::Volume, 6),
    ]));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn media_artwork_and_metadata_updates_preserve_a_held_control() {
    let media = media();
    let mut scene = scene(Some(media.clone()));
    let target = DockHitTarget::Media(MediaHitTarget::PlayPause);
    press(&mut scene, target);
    let mut updated = media;
    updated.title = "Updated track".into();
    updated.artist = "Updated artist".into();
    updated.artwork = DockIcon::Embedded(8);
    assert!(!scene.replace_media(Some(updated)));
    assert_eq!(scene.interaction().pressed, Some(target));
}

#[test]
fn an_identical_snapshot_from_a_new_session_cancels_input() {
    let media = media();
    let mut scene = scene(Some(media.clone()));
    press(&mut scene, DockHitTarget::Media(MediaHitTarget::PlayPause));
    let mut updated = media;
    updated.session = MediaSession::new(()).unwrap().id();
    assert!(scene.replace_media(Some(updated)));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn play_pause_cannot_change_meaning_while_held() {
    let media = media();
    let mut scene = scene(Some(media.clone()));
    press(&mut scene, DockHitTarget::Media(MediaHitTarget::PlayPause));
    let mut updated = media;
    updated.playback = PlaybackState::Playing;
    assert!(scene.replace_media(Some(updated)));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn a_disabled_pause_button_does_not_fall_back_to_play() {
    let media = media();
    let mut scene = scene(Some(media.clone()));
    press(&mut scene, DockHitTarget::Media(MediaHitTarget::PlayPause));
    let mut updated = media;
    updated.playback = PlaybackState::Playing;
    updated.controls.pause = false;
    assert!(scene.replace_media(Some(updated)));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn an_unchanged_next_action_survives_a_playback_change() {
    let media = media();
    let mut previous = scene(Some(media.clone()));
    let target = DockHitTarget::Media(MediaHitTarget::Next);
    press(&mut previous, target);
    let mut updated = media;
    updated.playback = PlaybackState::Playing;
    let mut current = scene(Some(updated));
    current.retain_interaction_from(&previous);
    assert_eq!(current.interaction().pressed, Some(target));
}

#[test]
fn disabling_a_held_control_cancels_its_action() {
    let media = media();
    let mut scene = scene(Some(media.clone()));
    press(&mut scene, DockHitTarget::Media(MediaHitTarget::Next));
    let mut updated = media;
    updated.controls.next = false;
    assert!(scene.replace_media(Some(updated)));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn changing_metadata_geometry_cancels_a_held_control() {
    let media = media();
    let mut scene = scene(Some(media.clone()));
    press(&mut scene, DockHitTarget::Media(MediaHitTarget::Next));
    let mut updated = media;
    updated.show_metadata = false;
    assert!(scene.replace_media(Some(updated)));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn dpi_changes_cancel_input_but_repeated_dpi_notifications_preserve_it() {
    let mut scene = scene(None);
    let target = DockHitTarget::SystemStatus(SystemStatusKind::Volume);
    press(&mut scene, target);
    assert!(!scene.set_dpi(96));
    assert_eq!(scene.interaction().pressed, Some(target));
    assert!(scene.set_dpi(144));
    assert_eq!(scene.interaction().pressed, None);
}

#[test]
fn moving_a_panel_to_another_anchor_cancels_input() {
    let mut previous = scene(None);
    press(
        &mut previous,
        DockHitTarget::SystemStatus(SystemStatusKind::Volume),
    );
    let mut current = scene(None);
    current.set_anchor(DockAnchor::Left);
    current.retain_interaction_from(&previous);
    assert_eq!(current.interaction().pressed, None);
}
