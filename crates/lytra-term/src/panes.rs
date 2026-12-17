//! Split panes inside a tab: a tree of splits whose leaves are panes, one
//! of them focused.
//!
//! Like Warp, a split holds any number of panes side by side (or stacked):
//! splitting again in the same direction adds a sibling and shares the space
//! equally, instead of halving the focused pane each time.
//!
//! Generic over the pane content, so splitting, closing, moving the focus and
//! the geometry are unit-tested without spawning shells.

use lytra_term_core::Rect;

pub type PaneId = u32;

/// How a split arranges its panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Side by side; the dividers are vertical lines.
    Row,
    /// One above the other; the dividers are horizontal lines.
    Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// Smallest share of a split a pane can be dragged to.
const MIN_RATIO: f32 = 0.05;

#[derive(Debug)]
enum Node {
    Leaf(PaneId),
    /// At least two children; `ratios` (one per child) add up to 1.
    Split {
        axis: Axis,
        children: Vec<Node>,
        ratios: Vec<f32>,
    },
}

impl Node {
    fn first_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(id) => *id,
            Node::Split { children, .. } => children[0].first_leaf(),
        }
    }

    fn last_leaf(&self) -> PaneId {
        match self {
            Node::Leaf(id) => *id,
            Node::Split { children, .. } => children[children.len() - 1].last_leaf(),
        }
    }

    fn contains(&self, id: PaneId) -> bool {
        match self {
            Node::Leaf(leaf) => *leaf == id,
            Node::Split { children, .. } => children.iter().any(|c| c.contains(id)),
        }
    }

    /// Adds `new` next to the leaf `id`. In a split of the same axis it
    /// becomes a sibling and all siblings get the same share; otherwise the
    /// leaf turns into a split of the two.
    fn split(&mut self, id: PaneId, axis: Axis, new: PaneId) -> bool {
        match self {
            Node::Leaf(leaf) if *leaf == id => {
                *self = Node::Split {
                    axis,
                    children: vec![Node::Leaf(id), Node::Leaf(new)],
                    ratios: vec![0.5, 0.5],
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { axis: own, children, ratios } => {
                let leaf_here =
                    children.iter().position(|c| matches!(c, Node::Leaf(l) if *l == id));
                match leaf_here {
                    Some(index) if *own == axis => {
                        children.insert(index + 1, Node::Leaf(new));
                        *ratios = vec![1.0 / children.len() as f32; children.len()];
                        true
                    }
                    _ => children.iter_mut().any(|c| c.split(id, axis, new)),
                }
            }
        }
    }

    /// Removes the leaf `id` (never the root itself). Like Warp, the panes
    /// left in its split share the space equally again. Returns the pane
    /// that inherits the focus: the nearest one before it (after it, if it
    /// was first).
    fn remove(&mut self, id: PaneId) -> Option<PaneId> {
        let Node::Split { children, ratios, .. } = self else { return None };
        let Some(index) = children.iter().position(|c| matches!(c, Node::Leaf(l) if *l == id))
        else {
            let heir = children.iter_mut().find_map(|c| c.remove(id))?;
            self.normalize();
            return Some(heir);
        };
        children.remove(index);
        ratios.remove(index);
        *ratios = vec![1.0 / children.len() as f32; children.len()];
        let heir =
            if index > 0 { children[index - 1].last_leaf() } else { children[0].first_leaf() };
        if children.len() == 1 {
            let only = children.pop().expect("one child left");
            *self = only;
        }
        Some(heir)
    }

    /// Folds children that are splits of the same axis into this split, so
    /// closing a pane never leaves a split inside an equal one.
    fn normalize(&mut self) {
        let Node::Split { axis, children, ratios } = self else { return };
        let mut folded = false;
        let mut new_children = Vec::with_capacity(children.len());
        let mut new_ratios = Vec::with_capacity(ratios.len());
        for (child, ratio) in children.drain(..).zip(ratios.drain(..)) {
            match child {
                Node::Split { axis: inner, children: grand, ratios: inner_ratios }
                    if inner == *axis =>
                {
                    new_ratios.extend(inner_ratios.iter().map(|r| r * ratio));
                    new_children.extend(grand);
                    folded = true;
                }
                other => {
                    new_children.push(other);
                    new_ratios.push(ratio);
                }
            }
        }
        *ratios = if folded {
            vec![1.0 / new_children.len() as f32; new_children.len()]
        } else {
            new_ratios
        };
        *children = new_children;
    }

    fn layout(&self, area: Rect, gap: f32, path: &mut Vec<usize>, out: &mut Geometry) {
        match self {
            Node::Leaf(id) => out.panes.push((*id, area)),
            Node::Split { axis, children, ratios } => {
                let rects = divide(area, *axis, ratios, gap);
                for (index, (child, rect)) in children.iter().zip(&rects).enumerate() {
                    if index > 0 {
                        let prev = rects[index - 1];
                        let rect = match axis {
                            Axis::Row => Rect { x: prev.x + prev.w, w: gap, ..area },
                            Axis::Column => Rect { y: prev.y + prev.h, h: gap, ..area },
                        };
                        out.dividers.push(Divider {
                            rect,
                            axis: *axis,
                            span: area,
                            path: path.clone(),
                            index: index - 1,
                        });
                    }
                    path.push(index);
                    child.layout(*rect, gap, path, out);
                    path.pop();
                }
            }
        }
    }

    fn at_path(&mut self, path: &[usize]) -> Option<&mut Node> {
        match (path.split_first(), self) {
            (None, node) => Some(node),
            (Some((&index, rest)), Node::Split { children, .. }) => {
                children.get_mut(index)?.at_path(rest)
            }
            (Some(_), Node::Leaf(_)) => None,
        }
    }
}

/// Splits `area` along `axis` into one rectangle per ratio, with `gap`
/// pixels between them. Edges are rounded from the running total, so the
/// pieces never drift apart.
fn divide(area: Rect, axis: Axis, ratios: &[f32], gap: f32) -> Vec<Rect> {
    let (start, total) = match axis {
        Axis::Row => (area.x, area.w),
        Axis::Column => (area.y, area.h),
    };
    let gaps = gap * ratios.len().saturating_sub(1) as f32;
    let len = (total - gaps).max(0.0);
    let mut sum = 0.0;
    let mut edge = 0.0;
    ratios
        .iter()
        .enumerate()
        .map(|(index, ratio)| {
            sum += ratio;
            let next = if index + 1 == ratios.len() { len } else { (sum * len).round() };
            let at = start + edge + gap * index as f32;
            let size = (next - edge).max(0.0);
            edge = next;
            match axis {
                Axis::Row => Rect { x: at, w: size, ..area },
                Axis::Column => Rect { y: at, h: size, ..area },
            }
        })
        .collect()
}

/// The line between two neighboring panes of a split.
#[derive(Debug, Clone, PartialEq)]
pub struct Divider {
    /// The gap between the panes.
    pub rect: Rect,
    pub axis: Axis,
    /// Area of the whole split, to turn a pointer position into a ratio.
    span: Rect,
    /// Way to the split from the root (child indices).
    path: Vec<usize>,
    /// The divider is after child `index` of the split.
    index: usize,
}

impl Divider {
    /// Whether a pointer at `(x, y)` grabs this divider, `slop` pixels
    /// either side of the line included.
    pub fn grabs(&self, x: f32, y: f32, slop: f32) -> bool {
        let r = self.rect;
        Rect::new(r.x - slop, r.y - slop, r.w + 2.0 * slop, r.h + 2.0 * slop).contains(x, y)
    }
}

/// Where every pane and divider goes in an area.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Geometry {
    pub panes: Vec<(PaneId, Rect)>,
    pub dividers: Vec<Divider>,
}

impl Geometry {
    pub fn pane_at(&self, x: f32, y: f32) -> Option<PaneId> {
        self.panes.iter().find(|(_, r)| r.contains(x, y)).map(|(id, _)| *id)
    }

    pub fn rect(&self, id: PaneId) -> Option<Rect> {
        self.panes.iter().find(|(pane, _)| *pane == id).map(|(_, r)| *r)
    }

    /// The pane next to `from` in `direction`: of the panes on that side
    /// that share an edge stretch with it, the closest, then the one most
    /// in line with it.
    pub fn neighbor(&self, from: PaneId, direction: Direction) -> Option<PaneId> {
        let f = self.rect(from)?;
        let (f_center_x, f_center_y) = (f.x + f.w / 2.0, f.y + f.h / 2.0);
        let overlap = |a0: f32, a1: f32, b0: f32, b1: f32| a1.min(b1) - a0.max(b0);
        self.panes
            .iter()
            .filter(|(id, _)| *id != from)
            .filter_map(|(id, r)| {
                let across_rows = overlap(f.y, f.y + f.h, r.y, r.y + r.h);
                let across_cols = overlap(f.x, f.x + f.w, r.x, r.x + r.w);
                let off_y = (r.y + r.h / 2.0 - f_center_y).abs();
                let off_x = (r.x + r.w / 2.0 - f_center_x).abs();
                let (distance, shared, offset) = match direction {
                    Direction::Left => (f.x - (r.x + r.w), across_rows, off_y),
                    Direction::Right => (r.x - (f.x + f.w), across_rows, off_y),
                    Direction::Up => (f.y - (r.y + r.h), across_cols, off_x),
                    Direction::Down => (r.y - (f.y + f.h), across_cols, off_x),
                };
                (distance >= -0.5 && shared > 0.0).then_some((*id, distance, offset))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(id, ..)| id)
    }
}

/// The panes of one tab.
#[derive(Debug)]
pub struct Panes<T> {
    root: Node,
    items: Vec<(PaneId, T)>,
    focused: PaneId,
    next_id: PaneId,
}

impl<T> Panes<T> {
    pub fn new(item: T) -> Self {
        Self { root: Node::Leaf(0), items: vec![(0, item)], focused: 0, next_id: 1 }
    }

    /// Splits the focused pane: `item` goes right of it (`Row`) or below it
    /// (`Column`) and gets the focus.
    pub fn split(&mut self, axis: Axis, item: T) -> PaneId {
        let id = self.next_id;
        self.next_id += 1;
        self.root.split(self.focused, axis, id);
        self.items.push((id, item));
        self.focused = id;
        id
    }

    /// Removes pane `id`; a neighbor takes its space and, if it had the
    /// focus, the focus. The last pane cannot be removed (close the tab).
    pub fn close(&mut self, id: PaneId) -> Option<T> {
        if self.items.len() < 2 || !self.root.contains(id) {
            return None;
        }
        let heir = self.root.remove(id);
        self.root.normalize();
        if self.focused == id {
            self.focused = heir.unwrap_or_else(|| self.root.first_leaf());
        }
        let index = self.items.iter().position(|(pane, _)| *pane == id)?;
        Some(self.items.remove(index).1)
    }

    pub fn focus(&mut self, id: PaneId) -> bool {
        let changed = self.focused != id && self.root.contains(id);
        if changed {
            self.focused = id;
        }
        changed
    }

    pub fn focused_id(&self) -> PaneId {
        self.focused
    }

    pub fn focused(&self) -> &T {
        self.get(self.focused).expect("the focused pane exists")
    }

    pub fn focused_mut(&mut self) -> &mut T {
        let id = self.focused;
        self.get_mut(id).expect("the focused pane exists")
    }

    pub fn get(&self, id: PaneId) -> Option<&T> {
        self.items.iter().find(|(pane, _)| *pane == id).map(|(_, item)| item)
    }

    pub fn get_mut(&mut self, id: PaneId) -> Option<&mut T> {
        self.items.iter_mut().find(|(pane, _)| *pane == id).map(|(_, item)| item)
    }

    pub fn iter(&self) -> impl Iterator<Item = (PaneId, &T)> {
        self.items.iter().map(|(id, item)| (*id, item))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (PaneId, &mut T)> {
        self.items.iter_mut().map(|(id, item)| (*id, item))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Where the panes go in `area`, with `gap` pixels between them.
    pub fn geometry(&self, area: Rect, gap: f32) -> Geometry {
        let mut out = Geometry::default();
        self.root.layout(area, gap, &mut Vec::new(), &mut out);
        out
    }

    /// Moves `divider` so it sits under the pointer at `(x, y)`; only the
    /// two panes on either side of it change size.
    pub fn drag(&mut self, divider: &Divider, x: f32, y: f32) {
        let Some(Node::Split { ratios, .. }) = self.root.at_path(&divider.path) else { return };
        let i = divider.index;
        if i + 1 >= ratios.len() {
            return;
        }
        let span = divider.span;
        let (pos, start, total, gap) = match divider.axis {
            Axis::Row => (x, span.x, span.w, divider.rect.w),
            Axis::Column => (y, span.y, span.h, divider.rect.h),
        };
        let len = total - gap * (ratios.len() - 1) as f32;
        if len <= 0.0 {
            return;
        }
        let before: f32 = ratios[..i].iter().sum();
        let pair = ratios[i] + ratios[i + 1];
        let min = MIN_RATIO.min(pair / 2.0);
        let wanted = (pos - start - gap * i as f32 - gap / 2.0) / len - before;
        ratios[i] = wanted.clamp(min, pair - min);
        ratios[i + 1] = pair - ratios[i];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0.0, 0.0, 101.0, 51.0);

    fn widths(p: &Panes<&str>) -> Vec<f32> {
        p.geometry(AREA, 1.0).panes.iter().map(|(_, r)| r.w).collect()
    }

    #[test]
    fn split_row_puts_new_pane_right_and_focuses_it() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        assert_eq!(p.focused_id(), b);
        assert_eq!(*p.focused(), "b");
        let g = p.geometry(AREA, 1.0);
        assert_eq!(
            g.panes,
            vec![(0, Rect::new(0.0, 0.0, 50.0, 51.0)), (b, Rect::new(51.0, 0.0, 50.0, 51.0))]
        );
        assert_eq!(g.dividers[0].rect, Rect::new(50.0, 0.0, 1.0, 51.0));
    }

    #[test]
    fn split_column_puts_new_pane_below() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Column, "b");
        let g = p.geometry(AREA, 1.0);
        assert_eq!(
            g.panes,
            vec![(0, Rect::new(0.0, 0.0, 101.0, 25.0)), (b, Rect::new(0.0, 26.0, 101.0, 25.0))]
        );
    }

    #[test]
    fn splitting_again_the_same_way_shares_the_space_equally() {
        // Like Warp: a | b | c | d, not a | b/2 | c/4 ...
        let mut p = Panes::new("a");
        p.split(Axis::Row, "b");
        p.split(Axis::Row, "c");
        p.split(Axis::Row, "d");
        // (101 - 3) / 4 = 24.5 each, rounded edges at 25, 49, 74.
        assert_eq!(widths(&p), vec![25.0, 24.0, 25.0, 24.0]);
        assert_eq!(p.geometry(AREA, 1.0).dividers.len(), 3);
    }

    #[test]
    fn the_new_pane_goes_right_after_the_focused_one() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        p.focus(0);
        let c = p.split(Axis::Row, "c");
        let order: Vec<PaneId> = p.geometry(AREA, 1.0).panes.iter().map(|(id, _)| *id).collect();
        assert_eq!(order, vec![0, c, b]);
    }

    #[test]
    fn splitting_the_other_way_divides_only_the_focused_pane() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        let c = p.split(Axis::Column, "c");
        let g = p.geometry(AREA, 1.0);
        assert_eq!(g.rect(0), Some(Rect::new(0.0, 0.0, 50.0, 51.0)));
        assert_eq!(g.rect(b), Some(Rect::new(51.0, 0.0, 50.0, 25.0)));
        assert_eq!(g.rect(c), Some(Rect::new(51.0, 26.0, 50.0, 25.0)));
        assert_eq!(g.dividers.len(), 2);
    }

    #[test]
    fn closing_gives_space_and_focus_to_the_pane_before() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        let c = p.split(Axis::Column, "c");
        assert_eq!(p.close(c), Some("c"));
        assert_eq!(p.focused_id(), b);
        let g = p.geometry(AREA, 1.0);
        assert_eq!(g.rect(b), Some(Rect::new(51.0, 0.0, 50.0, 51.0)));
        // Closing the first pane gives everything to the one after it.
        p.focus(0);
        p.close(0);
        assert_eq!(p.focused_id(), b);
        assert_eq!(p.geometry(AREA, 1.0).rect(b), Some(AREA));
    }

    #[test]
    fn closing_the_first_pane_focuses_the_nearest_after_it() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        let c = p.split(Axis::Column, "c");
        p.focus(0);
        p.close(0);
        assert_eq!(p.focused_id(), b, "the first pane of the right half");
        assert!(p.get(c).is_some());
    }

    #[test]
    fn closing_a_middle_pane_keeps_the_others_in_place() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        p.split(Axis::Row, "c");
        p.close(b);
        // a and c share the space equally again.
        assert_eq!(widths(&p), vec![50.0, 50.0]);
    }

    #[test]
    fn closing_folds_a_split_into_an_equal_parent() {
        // a | (b / (c | d)); closing b leaves c | d inside a | ..., which
        // becomes a | c | d.
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        p.split(Axis::Column, "c");
        p.split(Axis::Row, "d");
        p.close(b);
        let g = p.geometry(AREA, 1.0);
        assert_eq!(g.panes.len(), 3);
        assert_eq!(widths(&p), vec![33.0, 33.0, 33.0]);
        assert!(g.panes.iter().all(|(_, r)| r.h == 51.0));
        assert_eq!(g.dividers.len(), 2);
    }

    #[test]
    fn closing_an_unfocused_pane_keeps_the_focus() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        assert_eq!(p.close(0), Some("a"));
        assert_eq!(p.focused_id(), b);
    }

    #[test]
    fn the_last_pane_cannot_be_closed() {
        let mut p = Panes::new("a");
        assert_eq!(p.close(0), None);
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn neighbors_follow_the_layout() {
        // a | b
        //   | c
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        let c = p.split(Axis::Column, "c");
        let g = p.geometry(AREA, 1.0);
        assert_eq!(g.neighbor(0, Direction::Right), Some(b));
        assert_eq!(g.neighbor(c, Direction::Left), Some(0));
        assert_eq!(g.neighbor(c, Direction::Up), Some(b));
        assert_eq!(g.neighbor(b, Direction::Down), Some(c));
        assert_eq!(g.neighbor(0, Direction::Left), None);
        assert_eq!(g.neighbor(b, Direction::Up), None);
    }

    #[test]
    fn dragging_a_divider_moves_only_its_two_panes() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        let g = p.geometry(AREA, 1.0);
        let divider = g.dividers[0].clone();
        assert!(divider.grabs(52.0, 10.0, 3.0));
        assert!(!divider.grabs(60.0, 10.0, 3.0));
        p.drag(&divider, 30.5, 10.0);
        assert_eq!(p.geometry(AREA, 1.0).rect(0), Some(Rect::new(0.0, 0.0, 30.0, 51.0)));
        p.drag(&divider, 1000.0, 10.0);
        let r = p.geometry(AREA, 1.0).rect(b).expect("pane b");
        assert_eq!(r.w, 5.0, "never smaller than the minimum share");

        // Three panes: the second divider leaves the first pane alone.
        let mut p = Panes::new("a");
        p.split(Axis::Row, "b");
        p.split(Axis::Row, "c");
        let second = p.geometry(AREA, 1.0).dividers[1].clone();
        let before = widths(&p);
        p.drag(&second, 80.0, 10.0);
        let after = widths(&p);
        assert_eq!(after[0], before[0]);
        assert_eq!(after.iter().sum::<f32>(), before.iter().sum::<f32>());
        assert!(after[2] < before[2]);
    }

    #[test]
    fn pane_at_finds_the_pane_under_the_pointer() {
        let mut p = Panes::new("a");
        let b = p.split(Axis::Row, "b");
        let g = p.geometry(AREA, 1.0);
        assert_eq!(g.pane_at(10.0, 10.0), Some(0));
        assert_eq!(g.pane_at(80.0, 10.0), Some(b));
        assert_eq!(g.pane_at(50.5, 10.0), None, "the divider");
    }
}
