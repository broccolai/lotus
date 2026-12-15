//! Raster clipping for rounded image layers.

use iced::advanced::image::{Image, Renderer as _};
use iced::advanced::renderer::{self, Headless as _, Renderer as _};
use iced::advanced::{Layout, Widget, layout, widget};
use iced::widget::image::Handle;
use iced::{Element, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};
use lotus_framework_core::theme::metrics::PANEL_RADIUS;

pub(crate) fn image_layer<'a, M: 'a>(
    project: impl Fn(&Renderer, Size) -> Option<(Handle, Rectangle)> + 'a,
    rounded_bottom: bool,
    opacity: f32,
) -> Element<'a, M> {
    image_layer_with_radius(project, rounded_bottom, opacity, PANEL_RADIUS)
}

pub(crate) fn image_layer_with_radius<'a, M: 'a>(
    project: impl Fn(&Renderer, Size) -> Option<(Handle, Rectangle)> + 'a,
    rounded_bottom: bool,
    opacity: f32,
    radius: f32,
) -> Element<'a, M> {
    Element::new(ImageLayer {
        radius,
        project,
        rounded_bottom,
        opacity: opacity.clamp(0.0, 1.0),
    })
}

struct ImageLayer<F> {
    radius: f32,
    project: F,
    rounded_bottom: bool,
    opacity: f32,
}

impl<M, F: Fn(&Renderer, Size) -> Option<(Handle, Rectangle)>> Widget<M, Theme, Renderer>
    for ImageLayer<F>
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut widget::Tree,
        _: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.resolve(Length::Fill, Length::Fill, Size::ZERO))
    }

    fn draw(
        &self,
        _: &widget::Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(visible) = bounds.intersection(viewport) else {
            return;
        };
        let Some((handle, local)) = (self.project)(renderer, bounds.size()) else {
            return;
        };
        let image_bounds = local + Vector::new(bounds.x, bounds.y);
        let bottom = if self.rounded_bottom {
            self.radius
        } else {
            0.0
        };
        let image = Image {
            // Iced 0.14's WGPU shader reads the top and bottom radii in reverse.
            border_radius: iced::border::bottom(self.radius).top(bottom),
            opacity: self.opacity,
            ..Image::new(handle)
        };
        if renderer.name() == "tiny-skia" {
            raster_bands(bounds, self.rounded_bottom, self.radius, |band| {
                if let Some(clip) = band.intersection(&visible)
                    && clip.intersects(&image_bounds)
                {
                    renderer.with_layer(clip, |renderer| {
                        renderer.draw_image(image.clone(), image_bounds, clip);
                    });
                }
            });
        } else {
            renderer.with_layer(visible, |renderer| {
                renderer.draw_image(image, image_bounds, bounds);
            });
        }
    }
}

/// Iced 0.14's software rasterizer clips only to layer rectangles. Merge
/// adjacent corner bands at half-DIP precision to reduce raster passes.
pub(crate) fn raster_bands(
    bounds: Rectangle,
    rounded_bottom: bool,
    corner_radius: f32,
    mut draw: impl FnMut(Rectangle),
) {
    let radius = corner_radius
        .min(bounds.width / 2.0)
        .min(bounds.height / 2.0);
    let mut start = 0.0;
    let mut end = 0.0;
    while end < radius {
        let inset = band_inset(radius, end);
        if inset == 0 {
            break;
        }
        end = (end + 1.0).min(radius);
        while end < radius && band_inset(radius, end) == inset {
            end = (end + 1.0).min(radius);
        }
        let inset = f32::from(inset) * 0.5;
        let band = Rectangle {
            x: bounds.x + inset,
            y: bounds.y + start,
            width: bounds.width - 2.0 * inset,
            height: end - start,
        };
        draw(band);
        if rounded_bottom {
            draw(Rectangle {
                y: bounds.y + bounds.height - end,
                ..band
            });
        }
        start = end;
    }
    let middle = bounds.height
        - start
        - if rounded_bottom {
            start
        } else {
            0.0
        };
    if middle > 0.0 {
        draw(Rectangle {
            y: bounds.y + start,
            height: middle,
            ..bounds
        });
    }
}

// Return the rounded corner inset in half-DIPs.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn band_inset(radius: f32, start: f32) -> u16 {
    let dy = radius - f32::midpoint(start, (start + 1.0).min(radius));
    (2.0 * (radius - (radius * radius - dy * dy).sqrt())).round() as u16
}
