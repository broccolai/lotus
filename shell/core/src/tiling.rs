//! A display-local binary partition. Only deliberate drops create members.
//! All rectangles describe visible frames, in half-open physical coordinates.
use crate::fullscreen::ScreenRect as Rect;
use crate::window::TrackedWindowKey as Key;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Space {
    area: Rect,
    gap: i32,
    minimum: (i32, i32),
}

impl Space {
    pub const fn area(self) -> Rect {
        self.area
    }

    pub fn new(mut area: Rect, dpi: u32, gap: u32, margin: u32) -> Option<Self> {
        if !(48..=960).contains(&dpi) || gap > 32 || margin > 32 {
            return None;
        }
        let scale = |n: u32| i32::try_from((n * dpi + 48) / 96).unwrap_or_default();
        let border = scale(margin);
        area.left = area.left.checked_add(border)?;
        area.top = area.top.checked_add(border)?;
        area.right = area.right.checked_sub(border)?;
        area.bottom = area.bottom.checked_sub(border)?;
        let space = Self {
            area,
            gap: scale(gap),
            minimum: (scale(240), scale(144)),
        };
        space.fits(area).then_some(space)
    }

    fn fits(self, rect: Rect) -> bool {
        rect.right
            .checked_sub(rect.left)
            .is_some_and(|w| w >= self.minimum.0)
            && rect
                .bottom
                .checked_sub(rect.top)
                .is_some_and(|h| h >= self.minimum.1)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Axis {
    Across,
    Down,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Zone {
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Zone {
    fn path(self) -> (Axis, usize, Option<usize>) {
        match self {
            Self::Top | Self::Bottom => {
                (Axis::Down, usize::from(self == Self::Bottom), None)
            }
            Self::Left | Self::Right => {
                (Axis::Across, usize::from(self == Self::Right), None)
            }
            Self::TopLeft | Self::TopRight | Self::BottomLeft | Self::BottomRight => (
                Axis::Across,
                usize::from(matches!(self, Self::TopRight | Self::BottomRight)),
                Some(usize::from(matches!(
                    self,
                    Self::BottomLeft | Self::BottomRight
                ))),
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Split {
    axis: Axis,
    // Retain the user's exact division across a reflow without accumulating rounding.
    ratio: (i32, i32),
    children: [Layout; 2],
}

impl Split {
    fn parts(&self, area: Rect, gap: i32) -> Option<[Rect; 2]> {
        let mut a = area;
        let mut b = area;
        let (start, end) = self.axis.range(area);
        let available = (end - start).checked_sub(gap)?;
        let (n, d) = self.ratio;
        let size =
            i32::try_from(i64::from(available) * i64::from(n) / i64::from(d)).ok()?;
        if size <= 0 || size >= available {
            return None;
        }
        let cut = start + size;
        match self.axis {
            Axis::Across => {
                a.right = cut;
                b.left = cut + gap;
            }
            Axis::Down => {
                a.bottom = cut;
                b.top = cut + gap;
            }
        }
        Some([a, b])
    }
}

impl Axis {
    fn range(self, r: Rect) -> (i32, i32) {
        match self {
            Self::Across => (r.left, r.right),
            Self::Down => (r.top, r.bottom),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Layout(Option<Node>);

#[derive(Clone, Debug, Eq, PartialEq)]
enum Node {
    Window(Key),
    Branch(Box<Split>),
}

impl Layout {
    /// Prefer a vacant matching cell. If that side is already occupied,
    /// put the existing subtree on the other side rather than covering it.
    pub fn snapped(&self, space: Space, key: Key, zone: Zone) -> Option<(Self, Rect)> {
        let (axis, index, row) = zone.path();
        // Repeating a shortcut must preserve a hand-sized split and every
        // neighbouring subtree. Removing this leaf would collapse its parent.
        if let Some(Node::Branch(root)) = &self.0
            && root.axis == axis
        {
            let column = &root.children[index].0;
            let current = match (row, column) {
                (None, current) => current.as_ref(),
                (Some(r), Some(Node::Branch(s))) if s.axis == Axis::Down => {
                    s.children[r].0.as_ref()
                }
                _ => None,
            };
            if matches!(current, Some(Node::Window(k)) if *k == key) {
                let frame = self.frames(space)?.into_iter().find(|(k, _)| *k == key)?.1;
                return Some((self.clone(), frame));
            }
        }
        let mut next = self.clone();
        next.remove(key);
        let mut slot = next.reserve(axis, index, row);
        if let Some(row) = row {
            slot = slot.reserve(Axis::Down, row, None);
        }
        *slot = Self(Some(Node::Window(key)));
        let frame = next.frames(space)?.into_iter().find(|(k, _)| *k == key)?.1;
        Some((next, frame))
    }

    fn reserve(&mut self, axis: Axis, index: usize, row: Option<usize>) -> &mut Self {
        if !matches!(&self.0, Some(Node::Branch(b)) if b.axis == axis
            && (b.children[index].is_empty() || row.is_some_and(|r|
                matches!(b.children[index].0, Some(Node::Window(_))) ||
                matches!(&b.children[index].0, Some(Node::Branch(s)) if s.axis == Axis::Down
                    && s.children[r].is_empty()))))
        {
            let mut children = [Self::default(), Self::default()];
            children[1 - index] = std::mem::take(self).packed();
            self.0 = Some(Node::Branch(Box::new(Split {
                axis,
                ratio: (1, 2),
                children,
            })));
        }
        let Some(Node::Branch(split)) = &mut self.0 else {
            unreachable!()
        };
        &mut split.children[index]
    }

    fn packed(self) -> Self {
        let Some(Node::Branch(mut split)) = self.0 else {
            return self;
        };
        split.children = split.children.map(Self::packed);
        if let Some(empty) = split.children.iter().position(Self::is_empty) {
            return std::mem::take(&mut split.children[1 - empty]);
        }
        Self(Some(Node::Branch(split)))
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Return the entire layout or reject it. Never silently lose a small sibling.
    pub fn frames(&self, space: Space) -> Option<Vec<(Key, Rect)>> {
        let mut frames = Vec::new();
        self.visit(space.area, space, &mut frames)?;
        Some(frames)
    }

    fn visit(&self, area: Rect, space: Space, out: &mut Vec<(Key, Rect)>) -> Option<()> {
        if !space.fits(area) {
            return None;
        }
        match self.0.as_ref() {
            None => (),
            Some(Node::Window(key)) => out.push((*key, area)),
            Some(Node::Branch(split)) => {
                let [a, b] = split.parts(area, space.gap)?;
                split.children[0].visit(a, space, out)?;
                split.children[1].visit(b, space, out)?;
            }
        }
        Some(())
    }

    /// Prefer the empty sibling of the newly placed window. After a quarter
    /// this fills its column first, without splitting an occupied neighbour.
    pub fn vacancy(&self, space: Space, placed: Key) -> Option<Rect> {
        let (_, frame) = self
            .frames(space)?
            .into_iter()
            .find(|(k, _)| *k == placed)?;
        self.vacant_leaf(space.area, space.gap, (frame.left, frame.top))
    }

    fn vacant_leaf(&self, area: Rect, gap: i32, point: (i32, i32)) -> Option<Rect> {
        match &self.0 {
            None => Some(area),
            Some(Node::Window(_)) => None,
            Some(Node::Branch(split)) => {
                let parts = split.parts(area, gap)?;
                let first = usize::from(contains(parts[1], point));
                [first, 1 - first]
                    .into_iter()
                    .find_map(|i| split.children[i].vacant_leaf(parts[i], gap, point))
            }
        }
    }

    /// Remove only the named incarnation. Its sibling inherits the parent's region.
    pub fn remove(&mut self, key: Key) -> bool {
        match &mut self.0 {
            Some(Node::Window(found)) if *found == key => self.0 = None,
            Some(Node::Branch(split)) => {
                let Some(index) = split
                    .children
                    .iter_mut()
                    .position(|child| child.remove(key))
                else {
                    return false;
                };
                if split.children[index].is_empty() {
                    *self = std::mem::take(&mut split.children[1 - index]);
                }
            }
            _ => return false,
        }
        true
    }

    /// Preview and commit use the same plan. The first drop reserves a vacant
    /// half. Dropping anywhere in the vacancy fills it without further splitting.
    pub fn dropped(
        &self,
        space: Space,
        key: Key,
        point: (i32, i32),
    ) -> Option<(Self, Rect)> {
        let mut next = self.clone();
        next.remove(key);
        let first = next.is_empty();
        next.insert(space.area, space.gap, key, point, first)?;
        let frame = next.frames(space)?.into_iter().find(|(k, _)| *k == key)?.1;
        Some((next, frame))
    }

    fn insert(
        &mut self,
        area: Rect,
        gap: i32,
        key: Key,
        point: (i32, i32),
        first: bool,
    ) -> Option<()> {
        if !contains(area, point) {
            return None;
        }
        if let Some(Node::Branch(split)) = &mut self.0 {
            let parts = split.parts(area, gap)?;
            let index = parts.iter().position(|&r| contains(r, point))?;
            return split.children[index].insert(parts[index], gap, key, point, false);
        }
        let incoming = Self(Some(Node::Window(key)));
        if !first && self.is_empty() {
            *self = incoming;
            return Some(());
        }
        let (axis, before) = side(area, point)?;
        let other = std::mem::take(self);
        let children = if before {
            [incoming, other]
        } else {
            [other, incoming]
        };
        self.0 = Some(Node::Branch(Box::new(Split {
            axis,
            ratio: (1, 2),
            children,
        })));
        Some(())
    }

    /// Only a single shared edge can move. Translation, corner drags and
    /// changes to the outside border are ordinary floating-window gestures.
    pub fn resized(&self, space: Space, key: Key, after: Rect) -> Option<Self> {
        let before = self.frames(space)?.into_iter().find(|(k, _)| *k == key)?.1;
        if !space.fits(after) {
            return None;
        }
        let mut next = self.clone();
        next.adjust(space.area, space.gap, before, after)?;
        let result = next.frames(space)?;
        result.contains(&(key, after)).then_some(next)
    }

    fn adjust(&mut self, area: Rect, gap: i32, before: Rect, after: Rect) -> Option<()> {
        let Node::Branch(split) = self.0.as_mut()? else {
            return None;
        };
        let parts = split.parts(area, gap)?;
        let index = parts
            .iter()
            .position(|&r| contains(r, (before.left, before.top)))?;
        let axis = split.axis;
        let (lo, hi) = axis.range(area);
        let (old_lo, old_hi) = axis.range(before);
        let (new_lo, new_hi) = axis.range(after);
        let edge = axis.range(parts[index]);
        let cut = match index {
            0 if old_hi == edge.1 && new_hi != old_hi => new_hi,
            1 if old_lo == edge.0 && new_lo != old_lo => new_lo.checked_sub(gap)?,
            _ => return split.children[index].adjust(parts[index], gap, before, after),
        };
        if cut <= lo || cut >= hi - gap {
            return None;
        }
        split.ratio = (cut - lo, hi - lo - gap);
        Some(())
    }
}

fn contains(r: Rect, (x, y): (i32, i32)) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

// Normalize by the leaf's aspect ratio so portrait and landscape targets
// have the same gesture. The middle is an intentional no-drop zone.
fn side(area: Rect, (x, y): (i32, i32)) -> Option<(Axis, bool)> {
    let u = i64::from(x - area.left) * 1000 / i64::from(area.right - area.left);
    let v = i64::from(y - area.top) * 1000 / i64::from(area.bottom - area.top);
    let dx = (u - 500).abs();
    let dy = (v - 500).abs();
    if dx.max(dy) < 130 {
        return None;
    }
    Some(if dx >= dy {
        (Axis::Across, u < 500)
    } else {
        (Axis::Down, v < 500)
    })
}
