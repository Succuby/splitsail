//! What a screen is good for: equal grids, and which one suits its shape and zoom.

use crate::geom::Rect;
use crate::layout::{Axis, Node};

/// A zone smaller than this, measured at 100% zoom, is too small for most programs.
const SMALL: (i32, i32) = (320, 220);

/// A grid of equal zones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

const fn grid(cols: usize, rows: usize) -> Grid {
    Grid { cols, rows }
}

const ODD: [Grid; 7] = [grid(3, 1), grid(1, 3), grid(5, 1), grid(1, 5), grid(7, 1), grid(3, 3), grid(5, 3)];
const EVEN: [Grid; 7] = [grid(1, 1), grid(2, 1), grid(1, 2), grid(4, 1), grid(2, 2), grid(3, 2), grid(4, 2)];

/// The presets: odd numbers of zones, then the full screen and the even ones.
/// On an upright screen each is turned with it.
pub fn presets(upright: bool) -> [[Grid; 7]; 2] {
    [ODD, EVEN].map(|row| row.map(|g| if upright { grid(g.rows, g.cols) } else { g }))
}

impl Grid {
    pub fn count(self) -> usize {
        self.cols * self.rows
    }

    pub fn tree(self) -> Node {
        let equal = |axis, n: usize, inner: Node| match n {
            1 => inner,
            _ => Node::Split(axis, vec![(100.0 / n as f64, inner); n]),
        };
        // Rows outside, so the zones are numbered the way you read.
        equal(Axis::Rows, self.rows, equal(Axis::Cols, self.cols, Node::Zone))
    }

    pub fn name(self) -> String {
        match (self.cols, self.rows) {
            (1, 1) => "Full screen".into(),
            (c, 1) => format!("{c} columns"),
            (1, r) => format!("{r} rows"),
            (c, r) => format!("{} zones ({c} × {r})", c * r),
        }
    }
}

/// A measured screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The part without the taskbar, in pixels.
    pub work: Rect,
    /// Zoom: 1.0 at 100%.
    pub scale: f32,
}

impl Shape {
    /// The room programs really have. A 4K screen at 200% holds as much as a
    /// Full HD one at 100%.
    pub fn room(&self) -> (i32, i32) {
        let size = |v: i32| (v as f32 / self.scale.max(0.1)).round() as i32;
        (size(self.work.w()), size(self.work.h()))
    }

    pub fn upright(&self) -> bool {
        self.work.h() > self.work.w()
    }

    /// Whether ordinary programs fit in every zone.
    pub fn fits(&self, tree: &Node) -> bool {
        let (w, h) = self.room();
        tree.zones(Rect::new(0, 0, w, h), 0).iter().all(|z| z.w() >= SMALL.0 && z.h() >= SMALL.1)
    }

    /// The grid Splitsail starts a new screen with.
    pub fn suggest(&self) -> Grid {
        let (w, h) = self.room();
        let wide = w as f32 / h.max(1) as f32;
        let wanted = if self.upright() {
            if h >= 1500 { grid(1, 3) } else { grid(1, 2) }
        } else if wide > 3.0 && w >= 3000 {
            grid(5, 1)
        } else if w >= 2400 || (wide > 2.1 && w >= 1500) {
            grid(3, 1)
        } else {
            grid(2, 1)
        };
        if self.fits(&wanted.tree()) { wanted } else { grid(1, 1) }
    }
}

/// Shrinks the arrangement of the screens to fit in `into`, keeping its shape.
pub fn map(screens: &[Rect], into: Rect) -> Vec<Rect> {
    let Some(all) = screens.iter().copied().reduce(|a, b| a.union(&b)) else { return Vec::new() };
    let by = (into.w() as f64 / all.w().max(1) as f64).min(into.h() as f64 / all.h().max(1) as f64);
    let left = into.l as f64 + (into.w() as f64 - all.w() as f64 * by) / 2.0;
    let top = into.t as f64 + (into.h() as f64 - all.h() as f64 * by) / 2.0;
    let x = |v: i32| (left + (v - all.l) as f64 * by).round() as i32;
    let y = |v: i32| (top + (v - all.t) as f64 * by).round() as i32;
    screens.iter().map(|r| Rect::new(x(r.l), y(r.t), x(r.r), y(r.b))).collect()
}

/// Moves a rectangle that sticks out back inside, showing its top left if it is too big.
pub fn keep_inside(r: Rect, area: Rect) -> Rect {
    let dx = (area.r - r.r).min(0).max(area.l - r.l);
    let dy = (area.b - r.b).min(0).max(area.t - r.t);
    r.offset(dx, dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(w: i32, h: i32, zoom: i32) -> Shape {
        Shape { work: Rect::new(0, 0, w, h), scale: zoom as f32 / 100.0 }
    }

    #[test]
    fn every_grid_has_equal_zones() {
        for g in presets(false).into_iter().chain(presets(true)).flatten() {
            for tree in [g.tree(), Node::parse(&g.tree().to_string()).unwrap()] {
                let z = tree.zones(Rect::new(0, 0, 1920, 1032), 8);
                assert_eq!(z.len(), g.count());
                for r in &z {
                    assert!((r.w() - z[0].w()).abs() <= 1 && (r.h() - z[0].h()).abs() <= 1, "{}", g.name());
                }
            }
        }
        assert!(presets(false)[0].iter().all(|g| g.count() % 2 == 1));
    }

    #[test]
    fn zones_are_numbered_the_way_you_read() {
        let z = grid(3, 3).tree().zones(Rect::new(0, 0, 900, 900), 0);
        assert_eq!((z[1].l, z[1].t), (300, 0));
        assert_eq!((z[3].l, z[3].t), (0, 300));
    }

    #[test]
    fn zoom_changes_the_room() {
        assert_eq!(shape(3840, 2160, 200).room(), (1920, 1080));
        assert!(shape(3840, 2160, 100).fits(&grid(7, 1).tree()));
        assert!(!shape(3840, 2160, 200).fits(&grid(7, 1).tree()));
    }

    #[test]
    fn suggestions_follow_shape_and_zoom() {
        assert_eq!(shape(1920, 1032, 100).suggest(), grid(2, 1));
        assert_eq!(shape(2560, 1400, 100).suggest(), grid(3, 1));
        assert_eq!(shape(2560, 1400, 150).suggest(), grid(2, 1));
        assert_eq!(shape(3440, 1400, 100).suggest(), grid(3, 1));
        assert_eq!(shape(5120, 1400, 100).suggest(), grid(5, 1));
        assert_eq!(shape(1080, 1880, 100).suggest(), grid(1, 3));
        assert_eq!(shape(1024, 560, 200).suggest(), grid(1, 1));
    }

    #[test]
    fn map_keeps_the_arrangement() {
        // Four screens: one left of the main one, one above, one upright on the right.
        let s = [
            Rect::new(-1920, 0, 0, 1080),
            Rect::new(0, 0, 2560, 1440),
            Rect::new(0, -1080, 1920, 0),
            Rect::new(2560, -200, 3640, 1720),
        ];
        let into = Rect::new(10, 10, 610, 310);
        let m = map(&s, into);
        assert!(m.iter().all(|r| into.encloses(r)));
        assert_eq!((m[0].r, m[1].t), (m[1].l, m[2].b));
        assert!(m[3].h() > m[3].w());
        assert!(map(&[], into).is_empty());
    }

    #[test]
    fn windows_wider_than_their_zone_stay_on_the_screen() {
        let area = Rect::new(0, 0, 1920, 1032);
        assert_eq!(keep_inside(Rect::new(1650, 8, 2150, 1024), area), Rect::new(1420, 8, 1920, 1024));
        assert_eq!(keep_inside(Rect::new(100, 0, 2500, 900), area).l, 0);
        assert_eq!(keep_inside(Rect::new(8, 8, 500, 500), area), Rect::new(8, 8, 500, 500));
    }
}
