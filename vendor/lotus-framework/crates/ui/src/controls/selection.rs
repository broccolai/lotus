//! A passive track behind equal-width segments. The buttons retain focus and input.
use iced::widget::{canvas, stack};
use iced::{Element, Fill, Point, Size, Theme};
use lotus_framework_core::theme::metrics::{CONTROL_RADIUS, UNIT};

use crate::motion::Indicator;

/// Pages share the rail's accent and marker. In-place choices sit in a neutral tray.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Track {
    Pages,
    Choices,
}

pub(super) fn behind<'a, M: 'a>(
    buttons: Element<'a, M>,
    index: usize,
    count: usize,
    height: f32,
    role: Track,
) -> Element<'a, M> {
    let Ok(count) = u16::try_from(count) else {
        return buttons;
    };
    let Ok(index) = u16::try_from(index) else {
        return buttons;
    };
    let count = f32::from(count);
    let track = Indicator {
        target: Some(f32::from(index)),
        paint: move |frame: &mut canvas::Frame,
                     theme: &Theme,
                     bounds: Size,
                     position: f32| {
            // layout::choices distributes the available width after the UNIT gaps.
            let step = (bounds.width + UNIT) / count;
            let x = position.clamp(0.0, count - 1.0) * step;
            if role == Track::Pages {
                let center = x + (step - UNIT) / 2.0;
                let mark = canvas::Path::rounded_rectangle(
                    Point::new(center - 8.0, bounds.height - 3.0),
                    Size::new(16.0, 3.0),
                    1.5.into(),
                );
                frame.fill(&mark, theme.palette().primary);
                return;
            }
            let tray = canvas::Path::rounded_rectangle(
                Point::ORIGIN,
                bounds,
                CONTROL_RADIUS.into(),
            );
            frame.fill(&tray, iced::Color::BLACK.scale_alpha(0.18));
            // Match the actual button bounds, including the full field height.
            // The gap between choices is already accounted for in the step.
            let size = Size::new((step - UNIT).max(0.0), bounds.height);
            let thumb = canvas::Path::rounded_rectangle(
                Point::new(x, 0.0),
                size,
                CONTROL_RADIUS.into(),
            );
            frame.fill(&thumb, theme.palette().text.scale_alpha(0.14));
        },
    };
    stack![canvas(track).width(Fill).height(height), buttons].into()
}
