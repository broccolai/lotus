//! Images come from the dock. Only placement and interaction happen in Settings.
use std::sync::OnceLock;

use iced::advanced::image::Image;
use iced::time::Instant;
use iced::widget::canvas::{self, Action, Frame, Path};
use iced::widget::{image, row, stack, svg};
use iced::{
    Color, ContentFit, Element, Fill, Point, Rectangle, Renderer, Size, Theme, keyboard,
    mouse, window,
};
use lotus_settings_protocol::{DockPart, DockPreview, DockZone, SetupOptions};

use super::Event;

#[derive(Default)]
pub(super) struct Samples {
    strips: [Option<Strip>; 8],
    pub(super) wallpaper: Option<Wallpaper>,
}

#[derive(Clone, Debug)]
pub(crate) struct Wallpaper {
    full: image::Handle,
    halves: [image::Handle; 2],
    glass: std::sync::Arc<::image::RgbaImage>,
}

impl Wallpaper {
    pub(crate) fn load() -> Option<Self> {
        // Read only the local Windows wallpaper cache, never the desktop or its windows.
        let path = std::path::PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Microsoft/Windows/Themes/TranscodedWallpaper");
        if !path.is_absolute() || path.to_str()?.starts_with(r"\\") {
            return None;
        }
        let reader = ::image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let wallpaper = reader.decode().ok()?;
        // Crop before resampling so panoramic files cannot expand the intermediate.
        let (width, height) = (wallpaper.width(), wallpaper.height());
        let crop_width = width.min(height.saturating_mul(32) / 7).max(1);
        let crop_height = height.min(width.saturating_mul(7) / 32).max(1);
        let wallpaper = wallpaper.crop_imm(
            (width - crop_width) / 2,
            (height - crop_height) / 2,
            crop_width,
            crop_height,
        );
        let pixels = wallpaper
            .resize_exact(1280, 280, ::image::imageops::FilterType::Triangle)
            .into_rgba8();
        let glass = ::image::imageops::thumbnail(&pixels, 160, 35);
        let handle = |mut part: ::image::RgbaImage| {
            // The software renderer ignores image clip radii. Round all three
            // cached panels at 2x so display changes need no additional work.
            let (width, height) = part.dimensions();
            for y in 0_u8..20 {
                for x in 0_u8..20 {
                    let distance = (19.5 - f32::from(x)).hypot(19.5 - f32::from(y));
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let alpha = ((20.5 - distance).clamp(0.0, 1.0) * 255.0) as u8;
                    let (x, y) = (u32::from(x), u32::from(y));
                    for col in [x, width - 1 - x] {
                        for row in [y, height - 1 - y] {
                            part.get_pixel_mut(col, row)[3] = alpha;
                        }
                    }
                }
            }
            image::Handle::from_rgba(part.width(), part.height(), part.into_raw())
        };
        let halves = [0, 652].map(|x| {
            handle(::image::imageops::crop_imm(&pixels, x, 0, 628, 280).to_image())
        });
        Some(Self {
            full: handle(pixels),
            halves,
            glass: std::sync::Arc::new(::image::imageops::blur(&glass, 4.0)),
        })
    }

    fn view(&self, pair: bool) -> Element<'static, Event> {
        let panel = |handle: &image::Handle| {
            image(handle.clone())
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Fill)
        };
        if pair {
            row![panel(&self.halves[0]), panel(&self.halves[1])]
                .spacing(12)
                .height(Fill)
                .into()
        } else {
            panel(&self.full).into()
        }
    }
}

struct Strip {
    image: image::Handle,
    size: Size,
    starts: Vec<(DockPart, f32)>,
    inset: f32,
    bottom: f32,
}

impl Samples {
    fn scale(&self, width: f32) -> f32 {
        self.strips[7].as_ref().map_or(0.0, |full| {
            // Keep room for a centred group between unequal side groups.
            // On two screens preserve enough height to grab individual pieces.
            (width / (full.size.width + 2.0 * full.inset + 144.0)).min(0.60)
        })
    }

    pub(super) fn insert(&mut self, sample: &DockPreview) {
        let Some(slot) = self.strips.get_mut(usize::from(sample.parts)) else {
            return;
        };
        let Some(png) = sample.png() else {
            return;
        };
        let Ok(image) =
            ::image::load_from_memory_with_format(&png, ::image::ImageFormat::Png)
        else {
            return;
        };
        let (width, height) = (image.width(), image.height());
        let starts = DockPart::ALL
            .into_iter()
            .zip([None, sample.dividers[0], sample.dividers[1]])
            .filter(|(part, _)| part.included(sample.parts))
            .map(|(part, x)| (part, dip(x.unwrap_or_default())))
            .collect();
        *slot = Some(Strip {
            image: image::Handle::from_rgba(width, height, image.into_rgba8().into_raw()),
            size: Size::new(dip(width), dip(height)),
            starts,
            inset: dip(sample.inset),
            bottom: dip(sample.bottom),
        });
    }

    pub(super) fn view(
        &self,
        value: SetupOptions,
        selected: Option<DockPart>,
        pending: bool,
    ) -> Element<'_, Event> {
        // One panorama spans both displays. Clip the gutter in the artwork, so
        // the picture never competes with the dock for layout or pointer events.
        static SKY: OnceLock<svg::Handle> = OnceLock::new();
        static PAIR: OnceLock<svg::Handle> = OnceLock::new();
        let art = include_str!("horizon.svg");
        let sky = if value.show_on_all_monitors {
            PAIR.get_or_init(|| {
                svg::Handle::from_memory(
                    art.replace("url(#clip)", "url(#pair)").into_bytes(),
                )
            })
        } else {
            SKY.get_or_init(|| svg::Handle::from_memory(art.as_bytes()))
        };
        let screen = |replica| {
            canvas::Canvas::new(Desktop {
                samples: self,
                replica,
                selected,
                value,
                pending,
            })
            .width(Fill)
            .height(Fill)
        };
        let mut screens = row![screen(false)].spacing(12).height(Fill);
        if value.show_on_all_monitors {
            screens = screens.push(screen(true));
        }
        let backdrop = self.wallpaper.as_ref().map_or_else(
            || {
                svg(sky.clone())
                    .content_fit(ContentFit::Fill)
                    .width(Fill)
                    .height(Fill)
                    .into()
            },
            |wallpaper| wallpaper.view(value.show_on_all_monitors),
        );
        stack![backdrop, screens].height(140).width(Fill).into()
    }
}

fn dip(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

struct Desktop<'a> {
    samples: &'a Samples,
    replica: bool,
    selected: Option<DockPart>,
    value: SetupOptions,
    pending: bool,
}

#[derive(Clone, Copy)]
struct Grab {
    part: DockPart,
    start: Point,
    fraction: Point,
}

const LANDING: std::time::Duration = std::time::Duration::from_millis(220);

#[derive(Default)]
struct Interaction {
    grab: Option<Grab>,
    landing: Option<(DockPart, Instant)>,
}

fn region(x: f32, width: f32) -> DockZone {
    if x < width / 3.0 {
        DockZone::Left
    } else if x > width * 2.0 / 3.0 {
        DockZone::Right
    } else {
        DockZone::Center
    }
}

struct Placed<'a> {
    strip: &'a Strip,
    rect: Rectangle,
    scale: f32,
}

impl Placed<'_> {
    fn pieces(&self) -> impl Iterator<Item = (DockPart, Rectangle)> + '_ {
        let mut end = self.rect.width;
        self.strip.starts.iter().rev().map(move |&(part, start)| {
            let x = start * self.scale;
            let rect = Rectangle {
                x: self.rect.x + x,
                width: end - x,
                ..self.rect
            };
            end = x;
            (part, rect)
        })
    }

    fn hit(&self, point: Point) -> Option<(DockPart, Rectangle)> {
        if !self.rect.expand(4.0).contains(point) {
            return None;
        }
        self.pieces()
            .find(|(_, rect)| point.x.max(self.rect.x) >= rect.x)
    }
}

impl Desktop<'_> {
    // DWM only blurs live windows. Sample a softened copy of the panorama
    // under each strip before drawing its real tint, glyphs and dividers.
    fn paint_strip(&self, frame: &mut Frame, rect: Rectangle, strip: &Strip) {
        static BLUR: OnceLock<Option<::image::RgbaImage>> = OnceLock::new();
        let blur = self
            .samples
            .wallpaper
            .as_ref()
            .map(|w| w.glass.as_ref())
            .or_else(|| {
                BLUR.get_or_init(|| {
                    let tree = resvg::usvg::Tree::from_str(
                        include_str!("horizon.svg"),
                        &resvg::usvg::Options::default(),
                    )
                    .ok()?;
                    let mut sky = resvg::tiny_skia::Pixmap::new(160, 35)?;
                    resvg::render(
                        &tree,
                        resvg::tiny_skia::Transform::from_scale(0.125, 0.125),
                        &mut sky.as_mut(),
                    );
                    let pixels = ::image::RgbaImage::from_raw(160, 35, sky.take())?;
                    Some(::image::imageops::blur(&pixels, 4.0))
                })
                .as_ref()
            });
        if let Some(blur) = blur {
            let offset = if self.replica {
                frame.width() + 12.0
            } else {
                0.0
            };
            let span = if self.value.show_on_all_monitors {
                2.0 * frame.width() + 12.0
            } else {
                frame.width()
            };
            let mut glass = canvas::gradient::Linear::new(
                rect.position(),
                Point::new(rect.x + rect.width, rect.y),
            );
            let y = rect.center_y() / frame.height();
            for stop in 0_u8..8 {
                let t = f32::from(stop) / 7.0;
                let x = (offset + rect.x + t * rect.width) / span;
                if let Some(pixel) = ::image::imageops::sample_bilinear(
                    blur,
                    x.clamp(0.0, 1.0),
                    y.clamp(0.0, 1.0),
                ) {
                    glass =
                        glass.add_stop(t, Color::from_rgb8(pixel[0], pixel[1], pixel[2]));
                }
            }
            let radius = 8.0 * rect.height / strip.size.height;
            frame.fill(
                &Path::rounded_rectangle(rect.position(), rect.size(), radius.into()),
                canvas::Gradient::Linear(glass),
            );
        }
        frame.draw_image(rect, Image::new(strip.image.clone()));
    }

    fn layout(&self, size: Size, exclude: Option<DockPart>) -> Vec<Placed<'_>> {
        // Reserve the same scale when the media segment is hidden or lifted.
        let Some(full) = &self.samples.strips[7] else {
            return Vec::new();
        };
        let scale = self.samples.scale(size.width);
        let mut placed = Vec::new();
        for zone in DockZone::ALL {
            // Extra status and media windows only exist on the primary monitor.
            if self.replica && zone != self.value.dock_zone {
                continue;
            }
            let parts = DockPart::ALL
                .into_iter()
                .filter(|&p| {
                    Some(p) != exclude
                        && p.zone(self.value) == zone
                        && (p != DockPart::Media || self.value.show_media_controls)
                })
                .fold(0u8, |mask, part| mask | part as u8);
            let Some(strip) = &self.samples.strips[usize::from(parts)] else {
                continue;
            };
            let width = strip.size.width * scale;
            let height = strip.size.height * scale;
            let x = match zone {
                DockZone::Left => strip.inset * scale,
                DockZone::Center => (size.width - width) / 2.0,
                DockZone::Right => size.width - width - strip.inset * scale,
            };
            let y = size.height - height - strip.bottom * scale;
            placed.push(Placed {
                strip,
                rect: Rectangle {
                    x,
                    y,
                    width,
                    height,
                },
                scale,
            });
        }
        // Keep a combined centre strip clear of either neighbour on small displays.
        let gap = 8.0 * scale;
        let mut left = full.inset * scale;
        for item in &mut placed {
            item.rect.x = item.rect.x.max(left);
            left = item.rect.x + item.rect.width + gap;
        }
        let mut right = size.width - full.inset * scale;
        for item in placed.iter_mut().rev() {
            item.rect.x = item.rect.x.min(right - item.rect.width);
            right = item.rect.x - gap;
        }
        placed
    }

    fn hit(&self, size: Size, point: Point) -> Option<(DockPart, Rectangle)> {
        self.layout(size, None)
            .into_iter()
            .find_map(|p| p.hit(point))
    }
}

impl canvas::Program<Event> for Desktop<'_> {
    type State = Interaction;

    fn update(
        &self,
        state: &mut Interaction,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Event>> {
        use canvas::Event::{Keyboard, Mouse, Window};
        let point = cursor.position_in(bounds);
        let now = Instant::now();
        if self.pending {
            state.grab = None;
            return None;
        }
        match event {
            Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let pos = point?;
                let Some((part, rect)) = self.hit(bounds.size(), pos) else {
                    return self
                        .selected
                        .map(|_| Action::publish(Event::Select(None)).and_capture());
                };
                state.landing = None;
                state.grab = Some(Grab {
                    part,
                    start: pos,
                    fraction: Point::new(
                        ((pos.x - rect.x) / rect.width).clamp(0.0, 1.0),
                        ((pos.y - rect.y) / rect.height).clamp(0.0, 1.0),
                    ),
                });
                return Some(Action::request_redraw().and_capture());
            }
            Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let Grab { part, start, .. } = state.grab.take()?;
                if let Some(pos) = point
                    && (pos.x - start.x).abs() > 4.0
                {
                    state.landing = Some((part, now));
                    return Some(
                        Action::publish(Event::Align(part, region(pos.x, bounds.width)))
                            .and_capture(),
                    );
                }
                if point.is_some_and(|pos| pos.distance(start) <= 4.0) {
                    return Some(Action::publish(Event::Select(Some(part))).and_capture());
                }
                return Some(Action::request_redraw().and_capture());
            }
            Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) if self.selected.is_some() && state.grab.is_none() => {
                return Some(Action::publish(Event::Select(None)).and_capture());
            }
            Window(window::Event::Unfocused)
            | Mouse(mouse::Event::CursorLeft)
            | Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                ..
            }) => {
                if state.grab.take().is_some() {
                    return Some(Action::request_redraw());
                }
            }
            Mouse(mouse::Event::CursorMoved { .. }) => {
                return Some(Action::request_redraw());
            }
            _ => {}
        }
        if state
            .landing
            .is_some_and(|(_, start)| now.saturating_duration_since(start) >= LANDING)
        {
            state.landing = None;
        }
        state.landing.is_some().then(Action::request_redraw)
    }

    fn mouse_interaction(
        &self,
        state: &Interaction,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.pending {
            return mouse::Interaction::default();
        }
        if state.grab.is_some() {
            return mouse::Interaction::Grabbing;
        }
        if cursor
            .position_in(bounds)
            .and_then(|p| self.hit(bounds.size(), p))
            .is_some()
        {
            return mouse::Interaction::Grab;
        }
        mouse::Interaction::default()
    }

    fn draw(
        &self,
        state: &Interaction,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let point = cursor.position_in(bounds);
        let lifted = state
            .grab
            .zip(point)
            .filter(|(grab, p)| (p.x - grab.start.x).abs() > 4.0);
        let strips = self.layout(bounds.size(), lifted.map(|(grab, _)| grab.part));
        if let Some((_, pos)) = lifted {
            let width = bounds.width / 3.0;
            let index = match region(pos.x, bounds.width) {
                DockZone::Left => 0.0,
                DockZone::Center => 1.0,
                DockZone::Right => 2.0,
            };
            let zone = Path::rounded_rectangle(
                Point::new(index * width + 5.0, 5.0),
                Size::new(width - 10.0, bounds.height - 10.0),
                9.0.into(),
            );
            frame.fill(&zone, Color::from_rgba8(255, 229, 229, 0.19));
        }
        for mut item in strips {
            if let Some((part, start)) = state.landing
                && item.strip.starts.iter().any(|(p, _)| *p == part)
            {
                let t = (start.elapsed().as_secs_f32() / LANDING.as_secs_f32()).min(1.0);
                // One small lift as the new group settles, with no idle frame subscription.
                item.rect.y -= 4.0 * (t * std::f32::consts::PI).sin() * (1.0 - t);
            }
            self.paint_strip(&mut frame, item.rect, item.strip);
            if lifted.is_none() {
                let hovered = point.and_then(|p| item.hit(p));
                let selected = item.pieces().find(|(part, _)| Some(*part) == self.selected);
                if let Some((part, rect)) = hovered.or(selected) {
                    // A handle sits above the bitmap, even on software renderers
                    // which compose all images after the canvas geometry.
                    frame.fill(
                        &Path::rounded_rectangle(
                            Point::new(rect.center_x() - 11.0, rect.y - 8.0),
                            Size::new(22.0, 5.0),
                            2.5.into(),
                        ),
                        Color::BLACK.scale_alpha(0.45),
                    );
                    let handle = Path::rounded_rectangle(
                        Point::new(rect.center_x() - 10.0, rect.y - 7.0),
                        Size::new(20.0, 3.0),
                        1.5.into(),
                    );
                    frame.fill(
                        &handle,
                        if Some(part) == self.selected {
                            theme.palette().primary
                        } else {
                            Color::WHITE
                        },
                    );
                }
            }
        }
        if let Some((grab, pos)) = lifted
            && let Some(strip) = &self.samples.strips[grab.part as usize]
        {
            let scale = self.samples.scale(bounds.width);
            let width = strip.size.width * scale;
            let height = strip.size.height * scale;
            let x = (pos.x - width * grab.fraction.x)
                .clamp(0.0, (bounds.width - width).max(0.0));
            let y = (pos.y - height * grab.fraction.y)
                .clamp(0.0, (bounds.height - height).max(0.0));
            self.paint_strip(
                &mut frame,
                Rectangle {
                    x,
                    y,
                    width,
                    height,
                },
                strip,
            );
        }
        vec![frame.into_geometry()]
    }
}
