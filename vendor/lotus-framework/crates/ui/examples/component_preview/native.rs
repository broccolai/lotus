use std::path::Path;
use std::time::Duration;
use std::{fs, io};

use lotus_framework_ui::desktop;
use lotus_framework_ui::iced::theme::Base as _;
use lotus_framework_ui::iced::{self, Element, Size, Task, Theme, window};
use lotus_framework_ui::preview::{self, Preview, State};
use serde_json::json;

use super::{Component, StateSelection};

pub struct Native {
    component: &'static Component,
    state: StateSelection,
    theme: Theme,
}

#[derive(Debug)]
enum Message {
    Opened(window::Id),
    Captured(window::Id, window::Screenshot),
    Act,
}

impl Native {
    pub fn run(
        component: &'static Component,
        state: StateSelection,
        theme: &Theme,
        output: &Path,
        backend: &str,
        revision: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if !cfg!(windows) {
            return Err(
                io::Error::other("native component capture requires Windows").into(),
            );
        }
        let captured = std::sync::Arc::new(std::sync::Mutex::new(None));
        let result = captured.clone();
        let native_theme = theme.clone();
        let size = Size::new(
            f32::from(u16::try_from(component.size.width)?),
            f32::from(u16::try_from(component.size.height)?),
        );
        iced::application(
            move || Self {
                component,
                state,
                theme: native_theme.clone(),
            },
            move |_: &mut Self, message| match message {
                Message::Opened(id) => Task::perform(
                    async move {
                        std::thread::sleep(Duration::from_millis(400));
                        id
                    },
                    |id| id,
                )
                .then(|id| {
                    preview::capture_window(id).map(move |shot| Message::Captured(id, shot))
                }),
                Message::Captured(id, screenshot) => {
                    *captured.lock().expect("native screenshot lock") = Some(screenshot);
                    window::close(id)
                }
                Message::Act => Task::none(),
            },
            Self::view,
        )
        .settings(desktop::application_settings())
        .window(window::Settings {
            size,
            resizable: false,
            decorations: true,
            ..window::Settings::default()
        })
        .title("Lotus component preview")
        .theme(|native: &Self| native.theme.clone())
        .subscription(|_: &Self| window::open_events().map(Message::Opened))
        .run()?;
        let shot = result
            .lock()
            .expect("native screenshot lock")
            .take()
            .ok_or_else(|| io::Error::other("the native preview closed before capture"))?;
        preview::write_png(&output.join("native.png"), &shot)?;
        let mut renderer = Preview::new(desktop::application_settings(), backend)?;
        let actual_scale = shot.scale_factor * 100.0;
        let scale = (50_u8..=255)
            .min_by(|a, b| {
                (f32::from(*a) - actual_scale)
                    .abs()
                    .total_cmp(&(f32::from(*b) - actual_scale).abs())
            })
            .expect("DPI range");
        let offscreen =
            renderer.capture(component.scene(state), State::Rest, theme, scale)?;
        preview::write_png(&output.join("matched-offscreen.png"), &offscreen)?;
        let changed_pixels = (shot.size == offscreen.size).then(|| {
            shot.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(offscreen.rgba.as_chunks::<4>().0)
                .filter(|(a, b)| a != b)
                .count()
        });
        let report = json!({"mode":"native-window-client", "requested_backend":backend, "matched_offscreen_backend":renderer.backend(),
            "theme":theme.name(), "source_revision":revision, "component":component.name,"state":state.name,
            "scale_factor":shot.scale_factor, "width":shot.size.width, "height":shot.size.height,
            "matched_offscreen_changed_pixels":changed_pixels, "windows_composition_included":false});
        fs::write(
            output.join("native.json"),
            serde_json::to_vec_pretty(&report)?,
        )?;
        Ok(())
    }

    fn view(&self) -> Element<'_, Message> {
        self.component
            .scene(self.state)
            .content
            .map(|()| Message::Act)
    }
}
