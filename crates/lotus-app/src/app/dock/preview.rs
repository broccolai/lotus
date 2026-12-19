//! First sign-in uses the same scenes and Direct2D renderer as the live strips.
//! No window enumeration, capture, media connection or settings writes.
use std::sync::mpsc::SyncSender;

use lotus_core::settings::DockSettings;
use lotus_dock::scene::DockPresenter;
use lotus_media::{MediaControls, MediaSession, MediaSnapshot, PlaybackState};
use lotus_settings_protocol::{DockPart, DockPreview, Reply};
use lotus_ui::embedded_icon::EmbeddedIcon;
use lotus_windows::graphics::{GraphicsDevice, PreviewRenderer, SurfaceSize};
use lotus_windows::native_icon::NativeIconCache;

use super::{DockIcon, DockRuntime, SceneDockItem, metrics, projection};

pub(in crate::app) fn prepare(settings: DockSettings, replies: SyncSender<Reply>) {
    let result = std::thread::Builder::new()
        .name("lotus-dock-preview".into())
        .spawn(move || {
            if let Err(error) = render(&settings, &replies) {
                lotus_windows::diagnostics::record_message(
                    "setup.preview",
                    &error.to_string(),
                );
            }
        });
    if let Err(error) = result {
        lotus_windows::diagnostics::record_error("setup.preview_spawn", &error);
    }
}

fn render(
    settings: &DockSettings,
    replies: &SyncSender<Reply>,
) -> Result<(), Box<dyn std::error::Error>> {
    let _apartment = lotus_windows::com::SingleThreadedApartment::enter()?;
    let graphics = GraphicsDevice::create()?;
    let mut renderer = PreviewRenderer::new(&graphics)?;
    let mut scene = DockRuntime::configured_scene(96, settings, metrics(settings)?)
        .ok_or("invalid preview metrics")?;
    let apps = sample_apps(scene.icon_size_pixels());
    let status = projection::status_items(
        settings,
        &projection::StatusSnapshot {
            advanced_color_label: String::new(),
            ethernet: false,
            date: "19/12/2026".into(),
            time: "09:41".into(),
        },
    );
    let session = MediaSession::new(()).ok_or("media identity exhausted")?;
    let media = projection::media_item(
        &MediaSnapshot {
            title: "daybreak".into(),
            artist: "morning mix".into(),
            playback: PlaybackState::Playing,
            controls: MediaControls {
                previous: true,
                play: true,
                pause: true,
                next: true,
            },
            ..MediaSnapshot::default()
        },
        session.id(),
        // Van Gogh, Wheat Field with Cypresses (1889), The Met, public domain.
        // https://www.metmuseum.org/art/collection/search/436535
        DockIcon::Raster(lotus_assets::decode_media_artwork(
            "daybreak",
            include_bytes!("daybreak.jpg"),
        )?),
        settings.show_media_metadata,
    );

    // Render each nonempty combination once. Repositioning never needs another IPC round trip.
    for parts in [7, 5, 1, 2, 4, 3, 6] {
        let has_apps = DockPart::Apps.included(parts);
        scene.set_launcher_button_visible(has_apps);
        scene.replace_items(if has_apps {
            apps.clone()
        } else {
            Vec::new()
        });
        scene.replace_media(DockPart::Media.included(parts).then(|| media.clone()));
        scene.replace_status_items(if DockPart::Status.included(parts) {
            status.clone()
        } else {
            Vec::new()
        });
        let size = scene.desired_size();
        let (w, h) = (size.width(), size.height());
        let layout = scene.layout(w, h);
        let dividers = [layout.media_divider, layout.status_divider]
            .map(|line| line.map(|rect| rect.left));
        let (presentation, _) = DockPresenter::default().present(&scene, w, h);
        let png = renderer.png(
            SurfaceSize::new(w, h).ok_or("empty preview")?,
            &presentation,
        )?;
        let preview = DockPreview::new(
            parts,
            dividers,
            settings.screen_edge_inset,
            settings.bottom_offset,
            &png,
        )
        .ok_or("oversize preview")?;
        if replies.try_send(Reply::DockPreview(preview)).is_err() {
            break;
        }
    }
    Ok(())
}

fn sample_apps(size: u32) -> Vec<SceneDockItem> {
    let mut icons = NativeIconCache::default();
    let windows =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default());
    [
        ("explorer.exe", EmbeddedIcon::FluentOpen),
        ("System32/notepad.exe", EmbeddedIcon::FluentSettings),
        ("System32/Taskmgr.exe", EmbeddedIcon::FluentDesktop),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (file, fallback))| {
        let icon = icons
            .icon(&windows.join(file), size * 2)
            .ok()
            .flatten()
            .map_or(DockIcon::Embedded(fallback), DockIcon::Raster);
        let mut item = SceneDockItem::with_source_index(index, icon);
        item.set_running(index != 2);
        item
    })
    .collect()
}
