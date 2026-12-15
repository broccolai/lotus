//! Convex clipping for canvas geometry; Iced's canvas layers clip only rectangles.
use std::f32::consts::{FRAC_PI_2, TAU};

use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{Color, Point, Size, Vector};
use lotus_framework_core::theme::metrics::PANEL_RADIUS;

fn radius(size: Size) -> f32 {
    PANEL_RADIUS.min(size.width / 2.0).min(size.height / 2.0)
}

/// Clips map markers and hit tests to the rounded workspace pane.
pub struct ViewportClip {
    edges: Vec<(Point, Vector)>,
}

impl ViewportClip {
    /// Construct the map's rounded outline in viewport-local coordinates.
    pub fn new(size: Size) -> Self {
        Self::with_rounded_bottom(size, true)
    }

    /// Clip outlines to a map cover above a caption.
    pub fn cover(size: Size) -> Self {
        Self::with_rounded_bottom(size, false)
    }

    fn with_rounded_bottom(size: Size, round_bottom: bool) -> Self {
        let radius = radius(size);
        let bottom = if round_bottom {
            radius
        } else {
            0.0
        };
        let centers = [
            (Point::new(size.width - radius, radius), radius),
            (
                Point::new(size.width - bottom, size.height - bottom),
                bottom,
            ),
            (Point::new(bottom, size.height - bottom), bottom),
            (Point::new(radius, radius), radius),
        ];
        let outline: Vec<_> = centers
            .into_iter()
            .zip(0_u16..)
            .flat_map(|((center, r), corner)| {
                let steps = if r == 0.0 {
                    0
                } else {
                    8
                };
                (0_u16..=steps).map(move |step| {
                    let angle =
                        (f32::from(corner) - 1.0 + f32::from(step) / 8.0) * FRAC_PI_2;
                    center + Vector::new(angle.cos(), angle.sin()) * r
                })
            })
            .collect();
        let edges = outline
            .iter()
            .copied()
            .zip(outline.iter().copied().cycle().skip(1))
            .map(|(a, b)| (a, b - a))
            .collect();
        Self { edges }
    }

    pub fn contains(&self, point: Point, margin: f32) -> bool {
        self.edges.iter().all(|(start, edge)| {
            cross(*edge, point - *start) >= margin * edge.x.hypot(edge.y)
        })
    }

    pub fn fill(&self, frame: &mut Frame, points: &[Point], color: Color) {
        if points.iter().all(|point| self.contains(*point, 0.0)) {
            frame.fill(&path(points), color);
            return;
        }
        let mut polygon = points.to_vec();
        for (start, edge) in &self.edges {
            let mut output = Vec::new();
            let Some(mut previous) = polygon.last().copied() else {
                return;
            };
            let mut before = cross(*edge, previous - *start);
            for current in &polygon {
                let after = cross(*edge, *current - *start);
                if (before >= 0.0) != (after >= 0.0) {
                    output.push(
                        previous + (*current - previous) * (before / (before - after)),
                    );
                }
                if after >= 0.0 {
                    output.push(*current);
                }
                previous = *current;
                before = after;
            }
            polygon = output;
        }
        if polygon.len() >= 3 {
            frame.fill(&path(&polygon), color);
        }
    }

    pub fn stroke(&self, frame: &mut Frame, points: &[Point], color: Color, width: f32) {
        let stroke = Stroke::default().with_color(color).with_width(width);
        if points
            .iter()
            .all(|point| self.contains(*point, width / 2.0))
        {
            frame.stroke(&path(points), stroke);
            return;
        }
        // Clip original edges separately: closing a clipped polygon invents a border
        // along the viewport. A half-stroke margin also keeps the line's width inside.
        let clipped = Path::new(|builder| {
            for (a, b) in points
                .iter()
                .copied()
                .zip(points.iter().copied().cycle().skip(1))
            {
                if let Some((a, b)) = self.segment(a, b, width / 2.0) {
                    builder.move_to(a);
                    builder.line_to(b);
                }
            }
        });
        frame.stroke(&clipped, stroke);
    }

    fn segment(&self, a: Point, b: Point, margin: f32) -> Option<(Point, Point)> {
        let delta = b - a;
        let mut lower: f32 = 0.0;
        let mut upper: f32 = 1.0;
        for (start, edge) in &self.edges {
            let distance = cross(*edge, a - *start) - margin * edge.x.hypot(edge.y);
            let change = cross(*edge, delta);
            if change.abs() < f32::EPSILON {
                if distance < 0.0 {
                    return None;
                }
            } else if change > 0.0 {
                lower = lower.max(-distance / change);
            } else {
                upper = upper.min(-distance / change);
            }
            if lower > upper {
                return None;
            }
        }
        Some((a + delta * lower, a + delta * upper))
    }

    pub fn circle(&self, frame: &mut Frame, center: Point, radius: f32, color: Color) {
        if self.contains(center, radius) {
            frame.fill(&Path::circle(center, radius), color);
        } else if self.intersects_circle(center, radius) {
            self.fill(frame, &circle(center, radius), color);
        }
    }

    pub fn ring(&self, frame: &mut Frame, center: Point, radius: f32, color: Color) {
        if self.contains(center, radius + 0.75) {
            frame.stroke(
                &Path::circle(center, radius),
                Stroke::default().with_color(color).with_width(1.5),
            );
        } else if self.intersects_circle(center, radius + 0.75) {
            self.stroke(frame, &circle(center, radius), color, 1.5);
        }
    }

    fn intersects_circle(&self, center: Point, radius: f32) -> bool {
        self.edges.iter().all(|(start, edge)| {
            cross(*edge, center - *start) >= -radius * edge.x.hypot(edge.y)
        })
    }
}

fn cross(a: Vector, b: Vector) -> f32 {
    a.x * b.y - a.y * b.x
}

fn path(points: &[Point]) -> Path {
    Path::new(|builder| {
        if let Some(first) = points.first() {
            builder.move_to(*first);
            for point in &points[1..] {
                builder.line_to(*point);
            }
            builder.close();
        }
    })
}

fn circle(center: Point, radius: f32) -> Vec<Point> {
    (0_u16..256)
        .map(|step| {
            let angle = f32::from(step) * TAU / 256.0;
            center + Vector::new(angle.cos(), angle.sin()) * radius
        })
        .collect()
}
