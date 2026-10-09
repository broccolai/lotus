use lotus_dock::scene::{DockIcon, DockMetrics, DockScene, MediaItem, MediaSymbols};
use lotus_media::{MediaControls, MediaSession, MediaWidgetLayout, PlaybackState};

#[test]
fn dock_and_media_share_one_rounded_height_at_custom_dpi() {
    for dpi in [101, 110, 125, 134, 149, 173, 211] {
        let mut scene = DockScene::new(
            dpi,
            DockMetrics::defaults(),
            DockIcon::Embedded(0),
            Vec::new(),
        )
        .unwrap();
        scene.replace_media(Some(MediaItem {
            session: MediaSession::new(()).unwrap().id(),
            source_id: "player".into(),
            title: "Track".into(),
            artist: "Artist".into(),
            show_metadata: true,
            artwork: DockIcon::Embedded(1),
            controls: MediaControls::default(),
            playback: PlaybackState::Paused,
            symbols: MediaSymbols {
                previous: 2,
                play: 3,
                pause: 4,
                next: 5,
            },
        }));
        let size = scene.desired_size();
        let widget = MediaWidgetLayout::new(dpi, 54, true).unwrap();
        assert_eq!(size.height(), widget.height, "DPI {dpi}");
        let layout = scene.layout(size.width(), size.height());
        assert!(layout.jirachi.top + layout.jirachi.height <= size.height());
        let media = layout.media.unwrap();
        for bounds in std::iter::once(media.artwork.bounds)
            .chain(media.controls.iter().map(|control| control.bounds))
        {
            assert!(bounds.top + bounds.height <= size.height());
        }
    }
}
