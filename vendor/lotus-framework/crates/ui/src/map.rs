//! Pointer navigation and rounded viewport drawing for a canvas map.

mod clip;

use iced::widget::image::Handle;
use iced::{Element, Event, Point, Rectangle, Size, Vector, mouse, window};
pub use lotus_framework_core::map::{
    Camera, CameraMotion, MAX_INTERACTIVE_ZOOM, Projection, ViewArea,
};

pub use self::clip::ViewportClip;
use crate::rounded_clip;

const DRAG_THRESHOLD: f32 = 3.0;
const PIXELS_PER_SCROLL_LINE: f32 = 32.0;
const ZOOM_PER_LINE: f32 = 0.12;

/// Fill a rounded map viewport with imagery positioned in viewport-local coordinates.
/// The closure receives the viewport size and supplies the source and its projected bounds.
pub fn terrain<'a, M: 'a>(
    project: impl Fn(Size) -> (Handle, Rectangle) + 'a,
) -> Element<'a, M> {
    terrain_with_opacity(project, 1.0)
}

/// Dim terrain without fading markers or captions drawn over it.
pub fn terrain_with_opacity<'a, M: 'a>(
    project: impl Fn(Size) -> (Handle, Rectangle) + 'a,
    opacity: f32,
) -> Element<'a, M> {
    rounded_clip::image_layer(move |_, size| Some(project(size)), true, opacity)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    Press,
    Pan { delta: [f32; 2] },
    Zoom { anchor: [f32; 2], factor: f32 },
    Click { point: Point },
}

#[derive(Default)]
pub struct Navigation {
    drag: Option<Drag>,
}

struct Drag {
    start: Point,
    last: Point,
    panning: bool,
}

impl Navigation {
    /// Use as canvas state. `contains` applies the same local hit bounds as the map.
    /// A drag that begins inside the map can continue outside it.
    pub fn update(
        &mut self,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
        contains: impl FnOnce(Point) -> bool,
    ) -> Option<Gesture> {
        let point = || cursor.position_in(bounds).filter(|point| contains(*point));
        match event {
            Event::Window(window::Event::Unfocused) => {
                self.drag = None;
                None
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let point = point()?;
                self.drag = Some(Drag {
                    start: point,
                    last: point,
                    panning: false,
                });
                Some(Gesture::Press)
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let drag = self.drag.as_mut()?;
                let point = cursor.position()? - Vector::new(bounds.x, bounds.y);
                let delta = point - drag.last;
                let total = point - drag.start;
                // Keep the press as the anchor until the gesture resolves to a pan.
                if !drag.panning && total.x.hypot(total.y) <= DRAG_THRESHOLD {
                    return None;
                }
                drag.panning = true;
                drag.last = point;
                Some(Gesture::Pan {
                    delta: [delta.x, delta.y],
                })
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let drag = self.drag.take()?;
                if drag.panning {
                    return None;
                }
                let point = point()?;
                (point.distance(drag.start) <= DRAG_THRESHOLD)
                    .then_some(Gesture::Click { point })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let point = point()?;
                let amount = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / PIXELS_PER_SCROLL_LINE,
                };
                Some(Gesture::Zoom {
                    anchor: [point.x, point.y],
                    factor: (amount * ZOOM_PER_LINE).exp(),
                })
            }
            _ => None,
        }
    }

    pub fn mouse_interaction(&self) -> mouse::Interaction {
        if self.drag.is_some() {
            mouse::Interaction::Grabbing
        } else {
            mouse::Interaction::default()
        }
    }
}
