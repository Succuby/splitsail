//! Picking zones: under the mouse, or in a direction from the keyboard.

use crate::geom::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

pub fn bounds(zones: &[Rect], picked: &[usize]) -> Option<Rect> {
    picked.iter().filter_map(|&i| zones.get(i)).copied().reduce(|a, b| a.union(&b))
}

/// Every zone inside the rectangle that surrounds the picked ones.
pub fn span(zones: &[Rect], picked: &[usize]) -> Vec<usize> {
    let Some(all) = bounds(zones, picked) else { return Vec::new() };
    (0..zones.len()).filter(|&i| all.encloses(&zones[i])).collect()
}

/// The zones for a mouse position. Within `reach` of the line between zones it
/// picks the zones on both sides; outside every zone it picks the nearest.
pub fn at_point(zones: &[Rect], x: i32, y: i32, reach: i32) -> Vec<usize> {
    let near: Vec<usize> = (0..zones.len()).filter(|&i| zones[i].grow(reach).contains(x, y)).collect();
    if near.is_empty() {
        return (0..zones.len()).min_by_key(|&i| zones[i].distance2(x, y)).into_iter().collect();
    }
    span(zones, &near)
}

/// The nearest zone that lies wholly in a direction, preferring one that lines
/// up with `from`.
pub fn neighbour(zones: &[Rect], from: Rect, dir: Dir) -> Option<usize> {
    let (fx, fy) = from.center();
    let shared = |a: (i32, i32), b: (i32, i32)| a.1.min(b.1) - a.0.max(b.0);
    (0..zones.len())
        .filter_map(|i| {
            let z = zones[i];
            let (cx, cy) = z.center();
            let (beyond, ahead) = match dir {
                Dir::Left => (z.r <= from.l, fx - cx),
                Dir::Right => (z.l >= from.r, cx - fx),
                Dir::Up => (z.b <= from.t, fy - cy),
                Dir::Down => (z.t >= from.b, cy - fy),
            };
            let (side, lined_up) = match dir {
                Dir::Left | Dir::Right => (cy - fy, shared((z.t, z.b), (from.t, from.b)) > 0),
                Dir::Up | Dir::Down => (cx - fx, shared((z.l, z.r), (from.l, from.r)) > 0),
            };
            let score = !lined_up as i64 * 1_000_000 + ahead as i64 * 4 + side.abs() as i64;
            beyond.then_some((i, score))
        })
        // Clearly better, or the first one stays: rounding must not decide between equals.
        .reduce(|best, z| if z.1 + 16 < best.1 { z } else { best })
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Node;

    fn zones(t: &str) -> Vec<Rect> {
        Node::parse(t).unwrap().zones(Rect::new(0, 0, 1000, 1000), 10)
    }

    #[test]
    fn mouse_picks_one_two_or_nearest() {
        let z = zones("cols(1, 1)");
        assert_eq!(at_point(&z, 200, 500, 20), [0]);
        assert_eq!(at_point(&z, 500, 500, 20), [0, 1]);
        assert_eq!(at_point(&z, -400, 500, 20), [0]);
        assert_eq!(at_point(&[], 0, 0, 20), Vec::<usize>::new());
    }

    #[test]
    fn span_fills_in_the_middle() {
        assert_eq!(span(&zones("cols(1, 1, 1)"), &[0, 2]), [0, 1, 2]);
    }

    #[test]
    fn arrows_walk_the_layout() {
        let z = zones("cols(1, 1: rows(1, 1), 1)");
        assert_eq!(neighbour(&z, z[0], Dir::Right), Some(1));
        assert_eq!(neighbour(&z, z[1], Dir::Down), Some(2));
        assert_eq!(neighbour(&z, z[2], Dir::Right), Some(3));
        assert_eq!(neighbour(&z, z[3], Dir::Right), None);
        assert_eq!(neighbour(&z, z[0], Dir::Up), None);
    }
}
