use lotus_ui::presentation::{Presentation, PresentationPrimitive, PresentationRect};
use lotus_ui::theme::Color;

/// Split the running mark without changing its footprint or relying on color.
/// The gap scales with the line thickness, including at fractional DPI.
pub(super) fn present<Asset>(
    output: &mut Presentation<Asset>,
    line: PresentationRect,
    color: Color,
) {
    let center = f32::midpoint(line.left, line.right);
    let radius = line.height() * 0.5;
    let left = PresentationRect {
        right: center - radius,
        ..line
    };
    let right = PresentationRect {
        left: center + radius,
        ..line
    };
    for bounds in [left, right] {
        output.push(PresentationPrimitive::FillRoundedRect {
            bounds,
            radius,
            color,
        });
    }
}
