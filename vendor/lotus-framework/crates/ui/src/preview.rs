//! Offscreen component previews using Iced's production widget tree and renderer.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
use iced::Settings;
use iced::advanced::renderer::{self, Headless as _};
use iced::advanced::widget::Operation as _;
use iced::advanced::{clipboard, widget};
#[cfg(not(target_arch = "wasm32"))]
use iced::executor::Executor as _;
use iced::time::{Duration, Instant};
use iced::{Element, Event, Point, Renderer, Size, Task, Theme, mouse, window};
use iced_runtime::UserInterface;
use iced_runtime::user_interface::Cache;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Rest,
    Hover,
    Press,
    Focus,
    Selected,
    Disabled,
}

impl State {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rest => "rest",
            Self::Hover => "hover",
            Self::Press => "press",
            Self::Focus => "focus",
            Self::Selected => "selected",
            Self::Disabled => "disabled",
        }
    }
}

/// Fixture coordinates are logical pixels relative to the rendered component.
pub struct Scene<'a, Message> {
    pub content: Element<'a, Message>,
    pub size: Size<u32>,
    pub pointer: Point,
}

/// Capture an app's Iced window client using its own runtime and window ID.
/// The app can apply its native window setup before requesting this task.
pub fn capture_window(id: window::Id) -> Task<window::Screenshot> {
    window::screenshot(id)
}

pub struct Preview {
    renderer: Renderer,
    start: Instant,
}

/// A loader failure rendered as a review card instead of an empty image.
pub fn unavailable<'a, Message: 'a>(
    label: impl Into<String>,
    error: &io::Error,
) -> Element<'a, Message> {
    iced::widget::container(
        crate::status::Notice::new(crate::status::Kind::Attention, label)
            .description(error.to_string())
            .view(),
    )
    .padding(crate::theme::INSET)
    .into()
}

impl Preview {
    /// Initialize the same fonts and renderer backend used by the application.
    ///
    /// # Errors
    /// Returns an error if the requested renderer backend is unavailable.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(settings: Settings, backend: &str) -> io::Result<Self> {
        let executor = iced::executor::Default::new()?;
        let renderer = executor
            .block_on(<Renderer as renderer::Headless>::new(
                settings.default_font,
                settings.default_text_size,
                Some(backend),
            ))
            .ok_or_else(|| {
                io::Error::other(format!("Iced backend unavailable: {backend}"))
            })?;
        {
            let mut fonts = iced::advanced::graphics::text::font_system()
                .write()
                .map_err(|_| io::Error::other("could not load preview fonts"))?;
            for face in settings.fonts {
                fonts.load_font(face);
            }
        }
        Ok(Self {
            renderer,
            start: Instant::now(),
        })
    }

    /// Measure production layout in logical units without sending input or rasterizing.
    pub fn measure<M>(
        &self,
        mut element: Element<'_, M>,
        available: Size,
    ) -> iced::advanced::layout::Node {
        let mut tree = widget::Tree::new(&element);
        element.as_widget_mut().layout(
            &mut tree,
            &self.renderer,
            &iced::advanced::layout::Limits::new(Size::ZERO, available),
        )
    }

    pub fn backend(&self) -> String {
        self.renderer.name()
    }

    /// Render a component using real pointer events or Iced's focus traversal.
    ///
    /// # Errors
    /// Returns an error if the size is invalid or rendered pixels fail to settle.
    pub fn capture<Message>(
        &mut self,
        scene: Scene<'_, Message>,
        state: State,
        theme: &Theme,
        scale: u8,
    ) -> io::Result<window::Screenshot> {
        let physical = physical_size(scene.size, scale)?;
        let scale_factor = f32::from(scale) / 100.0;
        let logical = Size::new(
            logical_dimension(scene.size.width),
            logical_dimension(scene.size.height),
        );
        let mut ui = UserInterface::build(
            scene.content,
            logical,
            Cache::default(),
            &mut self.renderer,
        );
        let pointer = if matches!(state, State::Hover | State::Press) {
            mouse::Cursor::Available(scene.pointer)
        } else {
            mouse::Cursor::Unavailable
        };
        let mut events = Vec::new();
        if let Some(position) = pointer.position() {
            events.push(Event::Mouse(mouse::Event::CursorMoved { position }));
        }
        if state == State::Press {
            events.push(Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            )));
        }
        if state == State::Focus {
            use iced::advanced::widget::operation::Outcome;
            let mut focus = widget::operation::focusable::focus_next::<()>();
            ui.operate(&self.renderer, &mut focus);
            let mut outcome = focus.finish();
            while let Outcome::Chain(mut step) = outcome {
                ui.operate(&self.renderer, step.as_mut());
                outcome = step.finish();
            }
        }
        let mut previous = Vec::new();
        let mut matching_frames = 0;
        for frame in 0..20 {
            let time = self.start + Duration::from_millis(frame * 16);
            events.push(Event::Window(window::Event::RedrawRequested(time)));
            let _ = ui.update(
                &events,
                pointer,
                &mut self.renderer,
                &mut clipboard::Null,
                &mut Vec::new(),
            );
            events.clear();
            let palette = theme.palette();
            ui.draw(
                &mut self.renderer,
                theme,
                &renderer::Style {
                    text_color: palette.text,
                },
                pointer,
            );
            let pixels =
                self.renderer
                    .screenshot(physical, scale_factor, palette.background);
            if pixels == previous {
                matching_frames += 1;
                if matching_frames == 2 {
                    return Ok(window::Screenshot::new(pixels, physical, scale_factor));
                }
            } else {
                matching_frames = 0;
                previous = pixels;
            }
        }
        Err(io::Error::other(
            "component preview did not settle within 20 frames",
        ))
    }
}

fn physical_size(logical: Size<u32>, scale: u8) -> io::Result<Size<u32>> {
    if logical.width == 0
        || logical.height == 0
        || logical.width > 4096
        || logical.height > 4096
        || scale < 50
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid preview size or DPI",
        ));
    }
    let physical = |size: u32| (size * u32::from(scale)).div_ceil(100);
    Ok(Size::new(physical(logical.width), physical(logical.height)))
}

fn logical_dimension(value: u32) -> f32 {
    f32::from(u16::try_from(value).expect("validated preview size"))
}

/// Save original pixels from a preview or a real Iced application window.
///
/// # Errors
/// Returns an error if the PNG cannot be written.
pub fn write_png(path: &Path, capture: &window::Screenshot) -> io::Result<()> {
    let mut encoder =
        png::Encoder::new(File::create(path)?, capture.size.width, capture.size.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&capture.rgba)?;
    writer.finish()?;
    Ok(())
}
