use iced::advanced::{Layout, widget};
use iced::widget::operation::AbsoluteOffset;
use iced::{Element, Point, Rectangle, Renderer, Vector};

use super::region::Marker;
use super::{OutlineTarget, Trigger};

#[derive(Default)]
pub(super) struct Geometry {
    pub(super) anchor: Option<Rectangle>,
    pub(super) region: Option<Rectangle>,
    switchers: Vec<Rectangle>,
    outlines: Vec<(Rectangle, OutlineTarget)>,
}

impl Geometry {
    pub(super) fn switcher_at(&self, point: Point) -> bool {
        self.switchers.iter().any(|bounds| bounds.contains(point))
    }

    pub(super) fn target_at(&self, point: Point) -> Option<usize> {
        self.outlines.iter().find_map(|(clip, target)| {
            (clip.contains(point)
                && target.points.len() >= 3
                && target
                    .points
                    .iter()
                    .zip(target.points.iter().cycle().skip(1))
                    .all(|(a, b)| {
                        (b.x - a.x) * (point.y - a.y) - (b.y - a.y) * (point.x - a.x)
                            >= -0.001
                    }))
            .then_some(target.index)
        })
    }
}

pub(super) struct Measure<'a> {
    pub(super) anchor: &'a widget::Id,
    pub(super) viewport: Rectangle,
    pub(super) switchers: Option<&'a [widget::Id]>,
    pub(super) track_region: bool,
}

pub(super) fn geometry<M>(
    body: &mut Element<'_, M>,
    tree: &mut widget::Tree,
    layout: Layout<'_>,
    renderer: &Renderer,
    measure: Measure<'_>,
) -> Geometry {
    let mut search = Scan {
        clip: Some(measure.viewport),
        measure,
        translation: Vector::ZERO,
        scroll: None,
        geometry: Geometry::default(),
    };
    body.as_widget_mut()
        .operate(tree, layout, renderer, &mut search);
    search.geometry
}

struct Scan<'a> {
    measure: Measure<'a>,
    clip: Option<Rectangle>,
    translation: Vector,
    scroll: Option<(Rectangle, Vector)>,
    geometry: Geometry,
}

impl Scan<'_> {
    fn visible(&self, bounds: Rectangle) -> Option<Rectangle> {
        self.clip
            .and_then(|clip| clip.intersection(&(bounds - self.translation)))
    }
}

impl widget::Operation for Scan<'_> {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        let previous = (self.clip, self.translation);
        if let Some((bounds, translation)) = self.scroll.take() {
            self.clip = self.visible(bounds);
            self.translation += translation;
        }
        if self.clip.is_some() {
            visit(self);
        }
        (self.clip, self.translation) = previous;
    }

    fn focusable(
        &mut self,
        id: Option<&widget::Id>,
        bounds: Rectangle,
        _: &mut dyn widget::operation::Focusable,
    ) {
        if id == Some(self.measure.anchor) && self.geometry.anchor.is_none() {
            self.geometry.anchor = self.visible(bounds);
        }
        if let Some(id) = id
            && self
                .measure
                .switchers
                .is_some_and(|switchers| switchers.contains(id))
            && let Some(visible) = self.visible(bounds)
        {
            self.geometry.switchers.push(visible);
        }
    }

    fn custom(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        value: &mut dyn std::any::Any,
    ) {
        if self.measure.switchers.is_some()
            && value.is::<Trigger>()
            && let Some(visible) = self.visible(bounds)
        {
            self.geometry.switchers.push(visible);
        }
        if !self.measure.track_region {
            return;
        }
        if let Some(marker) = value.downcast_ref::<Marker>()
            && let Some(visible) = self.visible(bounds)
        {
            match marker {
                Marker::Region => {
                    self.geometry.region.get_or_insert(visible);
                }
                Marker::Outline(target) => {
                    let mut target = target.clone();
                    for point in &mut target.points {
                        *point -= self.translation;
                    }
                    self.geometry.outlines.push((visible, target));
                }
            }
        }
    }

    fn scrollable(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        _: Rectangle,
        translation: Vector,
        _: &mut dyn widget::operation::Scrollable,
    ) {
        self.scroll = Some((bounds, translation));
    }
}

#[derive(Clone, Copy)]
pub(super) enum Focus<'a> {
    Clear,
    First,
    Anchor(&'a widget::Id),
    Cycle { backwards: bool },
}

pub(super) fn focus<M>(
    content: &mut Element<'_, M>,
    tree: &mut widget::Tree,
    layout: Layout<'_>,
    renderer: &Renderer,
    focus: Focus<'_>,
) {
    let target = match focus {
        Focus::Clear => Target::Index(None),
        Focus::First => Target::Index(Some(0)),
        Focus::Anchor(id) => Target::Id(id),
        Focus::Cycle { backwards } => {
            let mut scan = Count::default();
            content
                .as_widget_mut()
                .operate(tree, layout, renderer, &mut scan);
            let index = match (scan.focused, backwards, scan.count) {
                (_, _, 0) => return,
                (None | Some(0), true, count) => count - 1,
                (Some(index), true, _) => index - 1,
                (None, false, _) => 0,
                (Some(index), false, count) => (index + 1) % count,
            };
            Target::Index(Some(index))
        }
    };
    content.as_widget_mut().operate(
        tree,
        layout,
        renderer,
        &mut SetFocus { target, index: 0 },
    );
    if !matches!(focus, Focus::Clear) {
        reveal_focus(content, tree, layout, renderer);
    }
}

fn reveal_focus<M>(
    content: &mut Element<'_, M>,
    tree: &mut widget::Tree,
    layout: Layout<'_>,
    renderer: &Renderer,
) {
    let mut reveal = RevealFocus::default();
    content
        .as_widget_mut()
        .operate(tree, layout, renderer, &mut reveal);
    if !reveal.offsets.is_empty() {
        content.as_widget_mut().operate(
            tree,
            layout,
            renderer,
            &mut ScrollToFocus {
                offsets: reveal.offsets,
                index: 0,
            },
        );
    }
}

struct ScrollRegion {
    index: usize,
    bounds: Rectangle,
    content: Rectangle,
    offset: Vector,
}

#[derive(Default)]
struct RevealFocus {
    regions: Vec<ScrollRegion>,
    pending: Option<ScrollRegion>,
    offsets: Vec<(usize, f32)>,
    index: usize,
    found: bool,
}

impl widget::Operation for RevealFocus {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        if self.found {
            return;
        }
        let depth = self.regions.len();
        self.regions.extend(self.pending.take());
        visit(self);
        self.regions.truncate(depth);
    }

    fn scrollable(
        &mut self,
        _: Option<&widget::Id>,
        bounds: Rectangle,
        content: Rectangle,
        offset: Vector,
        _: &mut dyn widget::operation::Scrollable,
    ) {
        self.pending = Some(ScrollRegion {
            index: self.index,
            bounds,
            content,
            offset,
        });
        self.index += 1;
    }

    fn focusable(
        &mut self,
        _: Option<&widget::Id>,
        mut bounds: Rectangle,
        state: &mut dyn widget::operation::Focusable,
    ) {
        if self.found || !state.is_focused() {
            return;
        }
        self.found = true;
        // A nested scroll area can move the target before its parent reveals it.
        for region in self.regions.iter().rev() {
            bounds = bounds - region.offset;
            let top = bounds.y;
            let bottom = top + bounds.height.min(region.bounds.height);
            let shift = if top < region.bounds.y {
                top - region.bounds.y
            } else {
                (bottom - (region.bounds.y + region.bounds.height)).max(0.0)
            };
            if shift != 0.0 {
                let maximum = (region.content.height - region.bounds.height).max(0.0);
                let offset = (region.offset.y + shift).clamp(0.0, maximum);
                bounds.y -= offset - region.offset.y;
                self.offsets.push((region.index, offset));
            }
        }
    }
}

struct ScrollToFocus {
    offsets: Vec<(usize, f32)>,
    index: usize,
}

impl widget::Operation for ScrollToFocus {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
    }

    fn scrollable(
        &mut self,
        _: Option<&widget::Id>,
        _: Rectangle,
        _: Rectangle,
        _: Vector,
        state: &mut dyn widget::operation::Scrollable,
    ) {
        if let Some((_, offset)) =
            self.offsets.iter().find(|(index, _)| *index == self.index)
        {
            state.scroll_to(AbsoluteOffset {
                x: None,
                y: Some(*offset),
            });
        }
        self.index += 1;
    }
}

#[derive(Default)]
struct Count {
    count: usize,
    focused: Option<usize>,
}

impl widget::Operation for Count {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
    }

    fn focusable(
        &mut self,
        _: Option<&widget::Id>,
        _: Rectangle,
        state: &mut dyn widget::operation::Focusable,
    ) {
        if state.is_focused() {
            self.focused = Some(self.count);
        }
        self.count += 1;
    }
}

enum Target<'a> {
    Index(Option<usize>),
    Id(&'a widget::Id),
}

struct SetFocus<'a> {
    target: Target<'a>,
    index: usize,
}

impl widget::Operation for SetFocus<'_> {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn widget::Operation)) {
        visit(self);
    }

    fn focusable(
        &mut self,
        id: Option<&widget::Id>,
        _: Rectangle,
        state: &mut dyn widget::operation::Focusable,
    ) {
        let matches = match self.target {
            Target::Index(index) => index == Some(self.index),
            Target::Id(target) => id == Some(target),
        };
        if matches {
            state.focus();
        } else {
            state.unfocus();
        }
        self.index += 1;
    }
}
