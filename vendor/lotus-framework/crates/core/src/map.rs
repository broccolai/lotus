//! Camera geometry for a square map centered at the world origin.

use std::time::Duration;

pub const MAX_INTERACTIVE_ZOOM: f32 = 32.0;
const FRAME_DURATION: Duration = Duration::from_millis(320);

/// An area within the viewport, in screen coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewArea {
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    radius: f32,
    center: [f32; 2],
    zoom: Option<f32>,
}

pub struct CameraMotion {
    from: Camera,
    to: Camera,
    start: Option<f64>,
}

impl CameraMotion {
    pub fn target(&self) -> Camera {
        self.to
    }
    pub fn new(from: Camera, to: Camera) -> Self {
        Self {
            from,
            to,
            start: None,
        }
    }

    /// Sample at a monotonic time in seconds. Returns the camera and completion.
    pub fn sample(&mut self, size: [f32; 2], time: f64) -> (Camera, bool) {
        let elapsed = if time.is_finite() {
            (time - *self.start.get_or_insert(time)).max(0.0)
        } else {
            0.0
        };
        if elapsed >= FRAME_DURATION.as_secs_f64() {
            return (self.to, true);
        }

        let progress =
            Duration::from_secs_f64(elapsed).as_secs_f32() / FRAME_DURATION.as_secs_f32();
        let t = progress * progress * (3.0 - 2.0 * progress);
        let from = self.from.projection(size).center;
        let to = self.to.projection(size).center;
        let start_zoom = self.from.zoom_level(size);
        let end_zoom = self.to.zoom_level(size);
        (
            Camera {
                radius: self.to.radius,
                center: [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * t),
                zoom: Some(start_zoom * (end_zoom / start_zoom).powf(t)),
            },
            false,
        )
    }
}

#[derive(Clone, Copy)]
pub struct Projection {
    radius: f32,
    size: [f32; 2],
    center: [f32; 2],
    scale: f32,
}

impl Camera {
    pub fn saved_view(self) -> ([f32; 2], Option<f32>) {
        (self.center, self.zoom)
    }
    pub fn from_saved(radius: f32, center: [f32; 2], zoom: Option<f32>) -> Self {
        Self {
            center: center.map(|value| {
                if value.is_finite() {
                    value.clamp(-radius, radius)
                } else {
                    0.0
                }
            }),
            zoom: zoom
                .filter(|value| value.is_finite())
                .map(|value| value.clamp(1.0, MAX_INTERACTIVE_ZOOM)),
            ..Self::new(radius)
        }
    }

    /// Center a passive view at a caller-selected zoom, including minimap magnification.
    pub fn around(radius: f32, center: Option<[f32; 2]>, zoom: f32) -> Self {
        let center = center.filter(|point| point.iter().all(|value| value.is_finite()));
        Self {
            center: center.unwrap_or([0.0; 2]),
            zoom: center
                .map(|_| zoom)
                .filter(|zoom| zoom.is_finite() && *zoom > 0.0),
            ..Self::new(radius)
        }
    }

    /// Start with an automatic overview of a square map spanning `-radius..=radius`.
    ///
    /// # Panics
    /// Panics if the radius is nonpositive, nonfinite, or its diameter overflows.
    pub const fn new(radius: f32) -> Self {
        assert!(
            radius > 0.0 && (2.0 * radius).is_finite(),
            "invalid map radius"
        );
        Self {
            radius,
            center: [0.0; 2],
            zoom: None,
        }
    }

    pub fn projection(self, size: [f32; 2]) -> Projection {
        let size = size.map(|dimension| {
            if dimension.is_finite() {
                dimension.max(0.0)
            } else {
                0.0
            }
        });
        let scale =
            size[0].min(size[1]).max(1.0) / (2.0 * self.radius) * self.zoom_level(size);
        let center = std::array::from_fn(|axis| {
            let half = size[axis] / (2.0 * scale);
            if half >= self.radius {
                0.0
            } else {
                self.center[axis].clamp(half - self.radius, self.radius - half)
            }
        });
        Projection {
            radius: self.radius,
            size,
            center,
            scale,
        }
    }

    pub fn pan(&mut self, size: [f32; 2], delta: [f32; 2]) {
        if !delta.iter().all(|value| value.is_finite()) {
            return;
        }
        let p = self.projection(size);
        self.center = [0, 1].map(|axis| p.center[axis] - delta[axis] / p.scale);
        self.center = self.projection(size).center;
    }

    pub fn zoom_at(&mut self, size: [f32; 2], anchor: [f32; 2], factor: f32) {
        if factor.is_nan() || !anchor.iter().all(|value| value.is_finite()) {
            return;
        }
        let before = self.projection(size).unproject(anchor);
        self.zoom = Some((self.zoom_level(size) * factor).clamp(1.0, MAX_INTERACTIVE_ZOOM));
        let projection = self.projection(size);
        let after = projection.unproject(anchor);
        self.center =
            [0, 1].map(|axis| projection.center[axis] + before[axis] - after[axis]);
        self.center = self.projection(size).center;
    }

    /// Fit points below a top inset, leaving room for floating controls.
    pub fn frame(
        &mut self,
        size: [f32; 2],
        points: impl Iterator<Item = [f32; 2]>,
        max_zoom: f32,
        top: f32,
    ) {
        let top = top.min(size[1] * 0.65);
        self.frame_in(
            size,
            points,
            max_zoom,
            ViewArea {
                origin: [0.0, top],
                size: [size[0], size[1] - top],
            },
        );
    }

    /// Fit points inside a viewport area, such as the space beside an open popover.
    pub fn frame_in(
        &mut self,
        size: [f32; 2],
        points: impl Iterator<Item = [f32; 2]>,
        max_zoom: f32,
        area: ViewArea,
    ) {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for point in points.filter(|point| point.iter().all(|value| value.is_finite())) {
            for axis in 0..2 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        if !min[0].is_finite() {
            return;
        }

        let [width, height] = [0, 1].map(|axis| (max[axis] - min[axis]).max(1.0));
        let scale =
            (area.size[0].max(1.0) * 0.8 / width).min(area.size[1].max(1.0) * 0.8 / height);
        let zoom = scale * 2.0 * self.radius / size[0].min(size[1]).max(1.0);
        self.zoom = Some(zoom.clamp(1.0, max_zoom.max(1.0)));
        self.center = [0, 1].map(|axis| f32::midpoint(min[axis], max[axis]));
        let scale = self.projection(size).scale;
        for (axis, dimension) in size.into_iter().enumerate() {
            let area_center = area.origin[axis] + area.size[axis] / 2.0;
            self.center[axis] -= (area_center - dimension / 2.0) / scale;
        }
        self.center = self.projection(size).center;
    }

    fn zoom_level(self, size: [f32; 2]) -> f32 {
        self.zoom.unwrap_or_else(|| {
            (size[0].max(size[1]) / size[0].min(size[1]).max(1.0)).max(1.24)
        })
    }
}

impl Projection {
    pub const fn scale(self) -> f32 {
        self.scale
    }

    pub fn project(self, point: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|axis| {
            self.size[axis] / 2.0 + (point[axis] - self.center[axis]) * self.scale
        })
    }

    pub fn unproject(self, point: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|axis| {
            self.center[axis] + (point[axis] - self.size[axis] / 2.0) / self.scale
        })
    }

    pub fn image_bounds(self) -> ([f32; 2], f32) {
        (
            self.project([-self.radius; 2]),
            2.0 * self.radius * self.scale,
        )
    }
}
