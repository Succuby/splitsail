//! A layout is a tree of splits. Each split cuts its space into columns or rows,
//! so zones always fill the screen exactly and can never overlap.
//!
//! Written as text: `cols(60, 40: rows(50, 50))` is a wide left zone with two
//! stacked zones on its right. The numbers are relative sizes.

use crate::geom::Rect;
use std::fmt;

pub const MAX_ZONES: usize = 64;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Cols,
    Rows,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Zone,
    Split(Axis, Vec<(f64, Node)>),
}

/// The strip between two neighbours, which the editor lets you drag.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    path: Vec<usize>,
    index: usize,
    pub axis: Axis,
    pub rect: Rect,
    /// Start and end, along the axis, of the two parts it separates.
    pub span: (i32, i32),
}

/// Cuts `start..end` by weight. Rounding is done on running totals, so the parts
/// add up to exactly the whole.
fn cut(start: i32, end: i32, gap: i32, weights: &[f64]) -> Vec<(i32, i32)> {
    let n = weights.len() as i32;
    let usable = (end - start - gap * (n - 1)).max(0) as f64;
    let total: f64 = weights.iter().sum();
    let mut run = 0.0;
    let mut out = Vec::with_capacity(weights.len());
    for (i, w) in weights.iter().enumerate() {
        let offset = start + gap * i as i32;
        let a = offset + (usable * run / total).round() as i32;
        run += w;
        let b = offset + (usable * run / total).round() as i32;
        out.push((a, b));
    }
    out
}

fn part(r: Rect, axis: Axis, (a, b): (i32, i32)) -> Rect {
    match axis {
        Axis::Cols => Rect::new(a, r.t, b, r.b),
        Axis::Rows => Rect::new(r.l, a, r.r, b),
    }
}

fn along(r: Rect, axis: Axis) -> (i32, i32) {
    match axis {
        Axis::Cols => (r.l, r.r),
        Axis::Rows => (r.t, r.b),
    }
}

impl Node {
    pub fn count(&self) -> usize {
        match self {
            Node::Zone => 1,
            Node::Split(_, c) => c.iter().map(|(_, n)| n.count()).sum(),
        }
    }

    /// The zones for a work area, with `gap` pixels around and between them.
    pub fn zones(&self, area: Rect, gap: i32) -> Vec<Rect> {
        let mut out = Vec::new();
        self.walk(area.grow(-gap), gap, &mut Vec::new(), &mut out, &mut Vec::new());
        out
    }

    pub fn dividers(&self, area: Rect, gap: i32) -> Vec<Divider> {
        let mut out = Vec::new();
        self.walk(area.grow(-gap), gap, &mut Vec::new(), &mut Vec::new(), &mut out);
        out
    }

    fn walk(&self, r: Rect, gap: i32, path: &mut Vec<usize>, zones: &mut Vec<Rect>, divs: &mut Vec<Divider>) {
        let Node::Split(axis, children) = self else {
            zones.push(r);
            return;
        };
        let weights: Vec<f64> = children.iter().map(|c| c.0).collect();
        let (start, end) = along(r, *axis);
        let parts = cut(start, end, gap, &weights);
        for (i, pair) in parts.windows(2).enumerate() {
            divs.push(Divider {
                path: path.clone(),
                index: i,
                axis: *axis,
                rect: part(r, *axis, (pair[0].1, pair[1].0)),
                span: (pair[0].0, pair[1].1),
            });
        }
        for (i, (_, child)) in children.iter().enumerate() {
            path.push(i);
            child.walk(part(r, *axis, parts[i]), gap, path, zones, divs);
            path.pop();
        }
    }

    /// Cuts one zone in two. `at` is where, from 0 to 1.
    pub fn split(&mut self, zone: usize, axis: Axis, at: f64) -> bool {
        if self.count() >= MAX_ZONES || self.depth() >= MAX_DEPTH {
            return false;
        }
        let at = at.clamp(0.05, 0.95);
        let mut left = zone;
        let Some(leaf) = self.leaf_mut(&mut left) else { return false };
        *leaf = Node::Split(axis, vec![(at, Node::Zone), (1.0 - at, Node::Zone)]);
        self.tidy();
        true
    }

    /// Removes one zone and gives its space to the zone beside it.
    pub fn remove(&mut self, zone: usize) -> bool {
        let mut left = zone;
        let done = self.remove_inner(&mut left);
        self.tidy();
        done
    }

    fn remove_inner(&mut self, left: &mut usize) -> bool {
        let Node::Split(_, children) = self else { return false };
        for i in 0..children.len() {
            let n = children[i].1.count();
            if *left >= n {
                *left -= n;
                continue;
            }
            if children[i].1 != Node::Zone {
                return children[i].1.remove_inner(left);
            }
            let (weight, _) = children.remove(i);
            children[i.saturating_sub(1)].0 += weight;
            return true;
        }
        false
    }

    /// Moves a divider to `pos`, keeping at least `min` pixels on both sides.
    pub fn move_divider(&mut self, d: &Divider, pos: i32, min: i32) {
        let mut node = self;
        for &i in &d.path {
            match node {
                Node::Split(_, c) if i < c.len() => node = &mut c[i].1,
                _ => return,
            }
        }
        let Node::Split(_, c) = node else { return };
        let len = d.span.1 - d.span.0;
        if d.index + 1 >= c.len() || len <= min * 2 {
            return;
        }
        let at = (pos - d.span.0).clamp(min, len - min) as f64 / len as f64;
        let both = c[d.index].0 + c[d.index + 1].0;
        c[d.index].0 = both * at;
        c[d.index + 1].0 = both * (1.0 - at);
    }

    fn depth(&self) -> usize {
        match self {
            Node::Zone => 0,
            Node::Split(_, c) => 1 + c.iter().map(|(_, n)| n.depth()).max().unwrap_or(0),
        }
    }

    fn leaf_mut(&mut self, left: &mut usize) -> Option<&mut Node> {
        match self {
            Node::Zone if *left == 0 => Some(self),
            Node::Zone => {
                *left -= 1;
                None
            }
            Node::Split(_, c) => c.iter_mut().find_map(|(_, n)| n.leaf_mut(left)),
        }
    }

    /// Unwraps splits with one part, merges a split into a parent that cuts the
    /// same way, and makes the weights percentages.
    fn tidy(&mut self) {
        let Node::Split(axis, children) = self else { return };
        let axis = *axis;
        let mut flat = Vec::new();
        for (weight, mut child) in std::mem::take(children) {
            child.tidy();
            match child {
                Node::Split(a, inner) if a == axis => {
                    let total: f64 = inner.iter().map(|c| c.0).sum();
                    flat.extend(inner.into_iter().map(|(w, n)| (weight * w / total, n)));
                }
                other => flat.push((weight, other)),
            }
        }
        if flat.len() == 1 {
            *self = flat.remove(0).1;
            return;
        }
        let total: f64 = flat.iter().map(|c| c.0).sum();
        flat.iter_mut().for_each(|c| c.0 *= 100.0 / total);
        *self = Node::Split(axis, flat);
    }

    pub fn parse(text: &str) -> Result<Node, String> {
        let mut p = Parser { s: text.as_bytes(), i: 0 };
        let mut node = p.node(0)?;
        p.space();
        if p.i != p.s.len() {
            return Err(format!("unexpected text at character {}", p.i + 1));
        }
        if node.count() > MAX_ZONES {
            return Err(format!("more than {MAX_ZONES} zones"));
        }
        node.tidy();
        Ok(node)
    }
}

impl fmt::Display for Node {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Node::Split(axis, children) = self else { return f.write_str("zone") };
        f.write_str(if *axis == Axis::Cols { "cols(" } else { "rows(" })?;
        for (i, (w, n)) in children.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}", (w * 100.0).round() / 100.0)?;
            if *n != Node::Zone {
                write!(f, ": {n}")?;
            }
        }
        f.write_str(")")
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn take(&mut self, ok: impl Fn(u8) -> bool) -> String {
        self.space();
        let from = self.i;
        while self.s.get(self.i).is_some_and(|c| ok(*c)) {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[from..self.i]).into_owned()
    }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.s.get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }
    fn node(&mut self, depth: usize) -> Result<Node, String> {
        if depth > MAX_DEPTH {
            return Err("nested too deeply".into());
        }
        let axis = match self.take(|c| c.is_ascii_alphabetic()).as_str() {
            "zone" => return Ok(Node::Zone),
            "cols" => Axis::Cols,
            "rows" => Axis::Rows,
            other => return Err(format!("expected zone, cols or rows, found \"{other}\"")),
        };
        if !self.eat(b'(') {
            return Err("expected ( after cols or rows".into());
        }
        let mut children = Vec::new();
        loop {
            let number = self.take(|c| c.is_ascii_digit() || c == b'.');
            let weight = number.parse::<f64>().map_err(|_| format!("\"{number}\" is not a size"))?;
            if !(0.01..=1_000_000.0).contains(&weight) {
                return Err(format!("size {number} is out of range"));
            }
            let child = if self.eat(b':') { self.node(depth + 1)? } else { Node::Zone };
            children.push((weight, child));
            if self.eat(b')') {
                return Ok(Node::Split(axis, children));
            }
            if !self.eat(b',') {
                return Err("expected , or )".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const AREA: Rect = Rect::new(0, 0, 1920, 1032);

    #[test]
    fn text_round_trips() {
        for t in ["zone", "cols(50, 50)", "cols(60, 40: rows(50, 50))", "rows(25, 50: cols(10, 90), 25)"] {
            assert_eq!(Node::parse(t).unwrap().to_string(), t);
        }
    }

    #[test]
    fn bad_text_is_an_error() {
        for t in ["", "cols", "cols()", "cols(0, 1)", "cols(1, 2", "cols(1) x", "grid(1)", "cols(1.2.3)", "cols(é)"] {
            assert!(Node::parse(t).is_err(), "{t}");
        }
        assert!(Node::parse(&"cols(1:".repeat(5000)).is_err());
        assert!(Node::parse(&format!("cols({})", vec!["1"; 65].join(","))).is_err());
    }

    #[test]
    fn zones_fill_the_area_exactly() {
        let n = Node::parse("cols(1, 1, 1: rows(2, 3, 2))").unwrap();
        let area = Rect::new(-1921, 7, 0, 1040);
        let covered: i64 = n.zones(area, 0).iter().map(|r| r.w() as i64 * r.h() as i64).sum();
        assert_eq!(covered, area.w() as i64 * area.h() as i64);
    }

    #[test]
    fn gaps_go_around_and_between() {
        let z = Node::parse("cols(1, 1)").unwrap().zones(AREA, 8);
        assert_eq!(z, [Rect::new(8, 8, 956, 1024), Rect::new(964, 8, 1912, 1024)]);
    }

    #[test]
    fn splitting_the_same_way_stays_flat() {
        let mut n = Node::Zone;
        assert!(n.split(0, Axis::Cols, 0.5));
        assert!(n.split(1, Axis::Cols, 0.5));
        assert_eq!(n.to_string(), "cols(50, 25, 25)");
        assert!(n.split(1, Axis::Rows, 0.5));
        assert_eq!(n.to_string(), "cols(50, 25: rows(50, 50), 25)");
        assert!(!n.split(9, Axis::Rows, 0.5));
    }

    #[test]
    fn removing_gives_space_to_the_neighbour() {
        let mut n = Node::parse("cols(50, 25: rows(50, 50), 25)").unwrap();
        assert!(n.remove(1));
        assert_eq!(n.to_string(), "cols(50, 25, 25)");
        assert!(n.remove(0));
        assert_eq!(n.to_string(), "cols(75, 25)");
        assert!(n.remove(1));
        assert_eq!(n, Node::Zone);
        assert!(!n.remove(0));
    }

    #[test]
    fn dividers_move_only_their_two_neighbours() {
        let mut n = Node::parse("cols(25, 25, 50)").unwrap();
        let d = n.dividers(AREA, 0);
        assert_eq!(d.len(), 2);
        n.move_divider(&d[0], 240, 50);
        assert_eq!(n.to_string(), "cols(12.5, 37.5, 50)");
        n.move_divider(&d[0], -500, 48);
        assert_eq!(n.zones(AREA, 0)[0].w(), 48);
    }
}
