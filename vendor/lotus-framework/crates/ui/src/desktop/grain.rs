//! Stationary texture for translucent workspace surfaces.

use std::sync::LazyLock;

use iced::advanced::image::{FilterMethod, Image, Renderer as _};
use iced::advanced::{Layout, Renderer as _, Widget, layout, renderer, widget};
use iced::widget::image::Handle;
use iced::{Element, Length, Rectangle, Renderer, Size, Theme, mouse};
use lotus_framework_core::theme::metrics::WORKSPACE_FRAME_INSET;

use crate::rounded_clip;

const TILE_PIXELS: u32 = 256;
const TILE_DIPS: f32 = 256.0;

// At 40% window opacity this leaves at most three levels of visible grain.
static TEXTURE: LazyLock<Handle> = LazyLock::new(|| {
    let mut seed = 0x85EB_CA6B_u32;
    let mut pixels = Vec::with_capacity((TILE_PIXELS * TILE_PIXELS * 4) as usize);
    for _ in 0..TILE_PIXELS * TILE_PIXELS {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let shade = seed.to_be_bytes()[0];
        pixels.extend_from_slice(&[shade, shade, shade, 5]);
    }
    Handle::from_rgba(TILE_PIXELS, TILE_PIXELS, pixels)
});

pub(super) fn canvas<'a, M: 'a>(rail_width: f32) -> Element<'a, M> {
    Element::new(Grain::Canvas {
        rail_width,
        top_inset: WORKSPACE_FRAME_INSET,
    })
}

pub(crate) fn rounded<'a, M: 'a>(radius: f32) -> Element<'a, M> {
    Element::new(Grain::Rounded { radius })
}

enum Grain {
    Canvas { rail_width: f32, top_inset: f32 },
    Rounded { radius: f32 },
}

impl<M> Widget<M, Theme, Renderer> for Grain {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _: &mut widget::Tree,
        _: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &widget::Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let opacity = 1.0 - theme.palette().background.a;
        if opacity <= 0.0 {
            return;
        }

        let bounds = layout.bounds();
        let image = Image::new(TEXTURE.clone())
            .filter_method(FilterMethod::Nearest)
            .snap(true)
            .opacity(opacity);
        let paint = |band: Rectangle| {
            if let Some(clip) = band.intersection(viewport) {
                renderer.with_layer(clip, |renderer| tile(renderer, &image, bounds, clip));
            }
        };
        match *self {
            Self::Canvas {
                rail_width,
                top_inset,
            } => {
                canvas_bands(bounds, rail_width, top_inset)
                    .into_iter()
                    .for_each(paint);
            }
            Self::Rounded { radius } => {
                rounded_clip::raster_bands(bounds, true, radius, paint);
            }
        }
    }
}

fn canvas_bands(bounds: Rectangle, rail_width: f32, top_inset: f32) -> [Rectangle; 4] {
    let rail = rail_width.min(bounds.width);
    let right = WORKSPACE_FRAME_INSET.min(bounds.width - rail);
    let top = top_inset.min(bounds.height);
    let bottom = WORKSPACE_FRAME_INSET.min(bounds.height - top);
    let pane_width = bounds.width - rail - right;
    [
        Rectangle {
            width: rail,
            ..bounds
        },
        Rectangle {
            x: bounds.x + rail,
            width: pane_width,
            height: top,
            ..bounds
        },
        Rectangle {
            x: bounds.x + bounds.width - right,
            width: right,
            ..bounds
        },
        Rectangle {
            x: bounds.x + rail,
            y: bounds.y + bounds.height - bottom,
            width: pane_width,
            height: bottom,
        },
    ]
}

fn tile(renderer: &mut Renderer, image: &Image, bounds: Rectangle, clip: Rectangle) {
    // Anchor every band to the same origin so switches, hover and resizing keep the pattern still.
    let start_x = bounds.x + ((clip.x - bounds.x) / TILE_DIPS).floor() * TILE_DIPS;
    let mut y = bounds.y + ((clip.y - bounds.y) / TILE_DIPS).floor() * TILE_DIPS;
    while y < clip.y + clip.height {
        let mut x = start_x;
        while x < clip.x + clip.width {
            let tile = Rectangle {
                x,
                y,
                width: TILE_DIPS,
                height: TILE_DIPS,
            };
            renderer.draw_image(image.clone(), tile, tile);
            x += TILE_DIPS;
        }
        y += TILE_DIPS;
    }
}
