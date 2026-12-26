/// Follow the pointer within one DIP on either side. Bias that band away
/// from the grab so the first crossing is exactly at the visual midpoint.
/// Reversing across it then takes two DIPs, even across many tiny moves.
/// Only slot selection uses this position. The lifted icon follows raw input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DragSelection {
    x: i64,
    radius: i64,
}

impl DragSelection {
    pub(crate) fn new(origin_x: i32, dpi: u32) -> Self {
        Self {
            x: i64::from(origin_x),
            radius: ((i64::from(dpi) + 48) / 96).max(1),
        }
    }

    pub(crate) fn update(&mut self, pointer_x: i32) {
        let x = i64::from(pointer_x);
        self.x = self.x.clamp(x - self.radius, x + self.radius);
    }

    pub(crate) fn offset(self, origin_x: i32) -> i64 {
        let delta = self.x - i64::from(origin_x);
        delta + delta.signum() * self.radius
    }
}

pub fn destination_index(
    item_count: usize,
    source_index: usize,
    target_index: usize,
    insert_after: bool,
) -> Option<usize> {
    if item_count == 0 || source_index >= item_count || target_index >= item_count {
        return None;
    }

    let mut destination = target_index + usize::from(insert_after);
    if source_index < destination {
        destination -= 1;
    }

    Some(destination.min(item_count - 1))
}
