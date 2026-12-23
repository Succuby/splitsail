/// A rectangle in pixels. The right and bottom edges are outside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn center(&self) -> (i32, i32) {
        (self.l + self.w() / 2, self.t + self.h() / 2)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn grow(&self, by: i32) -> Rect {
        Rect::new(self.l - by, self.t - by, self.r + by, self.b + by)
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.l + dx, self.t + dy, self.r + dx, self.b + dy)
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect::new(self.l.min(o.l), self.t.min(o.t), self.r.max(o.r), self.b.max(o.b))
    }
    pub fn encloses(&self, o: &Rect) -> bool {
        self.l <= o.l && self.t <= o.t && self.r >= o.r && self.b >= o.b
    }
    /// Squared distance from a point to the nearest part of the rectangle.
    pub fn distance2(&self, x: i32, y: i32) -> i64 {
        let dx = (self.l - x).max(x - (self.r - 1)).max(0) as i64;
        let dy = (self.t - y).max(y - (self.b - 1)).max(0) as i64;
        dx * dx + dy * dy
    }
}
