use iced::widget::canvas;
use iced::{Color, Element, Fill, Point, Rectangle, Renderer, Size, Theme, mouse};
use lotus_framework_core::overlay::EDITOR_GRID_DIP;

use crate::controls::{self, ActionWidth};
use crate::icons::Icon;

/// Monitor geometry in physical desktop pixels. Rectangles use left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EditorScreen {
    pub bounds: [i32; 4],
    pub work: [i32; 4],
    pub dpi: u32,
}

/// Draw the editor grid and snap guides, excluding the live widget rectangles.
/// Rectangles and guide endpoints use physical desktop coordinates. Guides are axis-aligned.
pub fn editor_decoration<'a, M: 'a>(
    screen: EditorScreen,
    widgets: Vec<[i32; 4]>,
    guides: Vec<[i32; 4]>,
) -> Element<'a, M> {
    canvas(Decoration {
        screen,
        widgets,
        guides,
    })
    .width(Fill)
    .height(Fill)
    .into()
}

/// The standard exit control for a separate, focusable overlay editor window.
pub fn editor_exit<'a, M: Clone + 'a>(message: M) -> Element<'a, M> {
    controls::Button::new("Done", message)
        .icon(Icon::Check)
        .primary()
        .width(ActionWidth::Fill)
        .view()
}

struct Decoration {
    screen: EditorScreen,
    widgets: Vec<[i32; 4]>,
    guides: Vec<[i32; 4]>,
}

impl<M> canvas::Program<M> for Decoration {
    type State = ();

    #[allow(
        clippy::cast_possible_truncation,
        reason = "grid coordinates are rounded to physical pixels"
    )]
    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let scale = f64::from(self.screen.dpi.max(96)) / 96.0;
        for axis in 0..2 {
            let [left, top, right, bottom] = self.screen.bounds;
            let origin = self.screen.work[axis];
            let step = EDITOR_GRID_DIP * scale * 4.0;
            let first = ((f64::from(self.screen.bounds[axis]) - f64::from(origin)) / step)
                .floor() as i32;
            let last = ((f64::from(self.screen.bounds[axis + 2]) - f64::from(origin))
                / step)
                .ceil() as i32;
            for index in first..=last {
                let pixel = (f64::from(origin) + (f64::from(index) * step).round()) as i32;
                let line = if axis == 0 {
                    [pixel, top, pixel, bottom]
                } else {
                    [left, pixel, right, pixel]
                };
                self.paint_line(
                    &mut frame,
                    line,
                    scale,
                    Color::WHITE.scale_alpha(if index % 4 == 0 {
                        0.12
                    } else {
                        0.055
                    }),
                );
            }
        }
        // Short corner marks live outside the widget windows and never intercept input.
        let gap = (3.0 * scale).round() as i32;
        let arm = (12.0 * scale).round() as i32;
        let ink = theme.palette().primary.scale_alpha(0.88);
        for &[left, top, right, bottom] in &self.widgets {
            for (x, dx) in [(left - gap, arm), (right + gap, -arm)] {
                for (y, dy) in [(top - gap, arm), (bottom + gap, -arm)] {
                    self.paint_line(
                        &mut frame,
                        [x.min(x + dx), y, x.max(x + dx), y],
                        scale,
                        ink,
                    );
                    self.paint_line(
                        &mut frame,
                        [x, y.min(y + dy), x, y.max(y + dy)],
                        scale,
                        ink,
                    );
                }
            }
        }
        for &line in &self.guides {
            self.paint_line(
                &mut frame,
                line,
                scale,
                theme.palette().primary.scale_alpha(0.45),
            );
        }
        vec![frame.into_geometry()]
    }
}

impl Decoration {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "canvas coordinates are monitor-local f32 values"
    )]
    fn paint_line(
        &self,
        frame: &mut canvas::Frame,
        line: [i32; 4],
        scale: f64,
        color: Color,
    ) {
        let vertical = line[0] == line[2];
        let axis = usize::from(!vertical);
        let cross = 1 - axis;
        let fixed = line[axis];
        let mut segments = vec![(line[cross], line[cross + 2])];
        for mask in &self.widgets {
            if (mask[axis]..=mask[axis + 2]).contains(&fixed) {
                segments = segments
                    .into_iter()
                    .flat_map(|(start, end)| {
                        [
                            (start, end.min(mask[cross])),
                            (start.max(mask[cross + 2]), end),
                        ]
                        .into_iter()
                        .filter(|(start, end)| end > start)
                    })
                    .collect();
            }
        }

        let local = |pixel, axis: usize| {
            ((f64::from(pixel) - f64::from(self.screen.bounds[axis])) / scale) as f32
        };
        let fixed = local(fixed, axis);
        let pixel = (1.0 / scale) as f32;
        for (start, end) in segments {
            let start = local(start, cross);
            let length = local(end, cross) - start;
            let (point, size) = if vertical {
                (Point::new(fixed, start), Size::new(pixel, length))
            } else {
                (Point::new(start, fixed), Size::new(length, pixel))
            };
            frame.fill_rectangle(point, size, color);
        }
    }
}
