//! The layout editor: covers the screen, and you cut it up with the mouse.

use crate::gfx::{Canvas, LINE, NAVY, Painter, WHITE, alpha};
use crate::screen::Monitor;
use crate::win::key_down;
use splitsail_core::config::{Layout, Layouts};
use splitsail_core::geom::Rect;
use splitsail_core::layout::{Axis, Divider, Node};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mouse {
    Move,
    Down,
    Up,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Previous,
    Rename,
    Next,
    New,
    Delete,
    Undo,
    Save,
    Cancel,
}

pub enum Outcome {
    Stay,
    Cancel,
    Save,
}

enum Press {
    Line(Divider),
    Zone(usize),
    Button(Do),
}

pub struct Editor {
    pub hwnd: HWND,
    pub monitor: Monitor,
    pub layouts: Layouts,
    pub index: usize,
    gap: i32,
    accent: [f32; 3],
    undo: Vec<(Layouts, usize)>,
    mouse: (i32, i32),
    press: Option<Press>,
    rename: Option<String>,
}

const HINT: &str = "Click a zone to split it   ·   Hold Shift to split the other way   ·   Drag a line to resize   ·   Right-click to remove a zone";

impl Editor {
    pub fn new(hwnd: HWND, monitor: Monitor, layouts: Layouts, gap: i32, accent: [f32; 3]) -> Self {
        let index = layouts.index_for(&monitor.id);
        Self {
            hwnd,
            gap: monitor.px(gap),
            monitor,
            layouts,
            index,
            accent,
            undo: Vec::new(),
            mouse: (-1, -1),
            press: None,
            rename: None,
        }
    }

    fn area(&self) -> Rect {
        Rect::new(0, 0, self.monitor.work.w(), self.monitor.work.h())
    }

    fn tree(&self) -> &Node {
        &self.layouts.list[self.index].tree
    }

    fn zones(&self) -> Vec<Rect> {
        self.tree().zones(self.area(), self.gap)
    }

    fn zone_at(&self, (x, y): (i32, i32)) -> Option<(usize, Rect)> {
        if self.bar().contains(x, y) {
            return None;
        }
        self.zones().into_iter().enumerate().find(|(_, z)| z.contains(x, y))
    }

    fn line_at(&self, (x, y): (i32, i32)) -> Option<Divider> {
        let reach = self.monitor.px(5);
        self.tree().dividers(self.area(), self.gap).into_iter().rfind(|d| {
            // Wider only across the line, so it does not steal clicks past its ends.
            let r = d.rect;
            match d.axis {
                Axis::Cols => Rect::new(r.l - reach, r.t, r.r + reach, r.b),
                Axis::Rows => Rect::new(r.l, r.t - reach, r.r, r.b + reach),
            }
            .contains(x, y)
        })
    }

    fn buttons(&self) -> Vec<(Rect, String, Do)> {
        let name = match &self.rename {
            Some(typed) => format!("{typed}|"),
            None => self.layouts.list[self.index].name.clone(),
        };
        let all = [
            ("‹".to_string(), 40, Do::Previous),
            (name, 240, Do::Rename),
            ("›".to_string(), 40, Do::Next),
            ("New".to_string(), 70, Do::New),
            ("Delete".to_string(), 80, Do::Delete),
            ("Undo".to_string(), 70, Do::Undo),
            ("Save".to_string(), 80, Do::Save),
            ("Cancel".to_string(), 80, Do::Cancel),
        ];
        let space = self.monitor.px(6);
        let total: i32 = all.iter().map(|b| self.monitor.px(b.1) + space).sum::<i32>() - space;
        let mut x = (self.area().w() - total) / 2;
        let top = self.monitor.px(32);
        all.into_iter()
            .map(|(label, width, action)| {
                let r = Rect::new(x, top, x + self.monitor.px(width), top + self.monitor.px(36));
                x = r.r + space;
                (r, label, action)
            })
            .collect()
    }

    /// The toolbar, which hides what is under it from the mouse.
    fn bar(&self) -> Rect {
        let buttons = self.buttons();
        buttons[0].0.union(&buttons[buttons.len() - 1].0).grow(self.monitor.px(8))
    }

    fn button_at(&self, (x, y): (i32, i32)) -> Option<Do> {
        self.buttons().into_iter().find(|b| b.0.contains(x, y)).map(|b| b.2)
    }

    /// Where a click would cut: across the longer side unless Shift is down, and
    /// pulled to even halves, thirds and quarters.
    fn cut(&self, z: Rect) -> (Axis, f64) {
        let axis = if (z.w() >= z.h()) != key_down(VK_SHIFT) { Axis::Cols } else { Axis::Rows };
        let (pos, len) = match axis {
            Axis::Cols => (self.mouse.0 - z.l, z.w()),
            Axis::Rows => (self.mouse.1 - z.t, z.h()),
        };
        (axis, self.pull(pos, len))
    }

    fn pull(&self, pos: i32, len: i32) -> f64 {
        let at = pos as f64 / len.max(1) as f64;
        let near = self.monitor.px(14) as f64 / len.max(1) as f64;
        [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75].into_iter().find(|p| (p - at).abs() < near).unwrap_or(at)
    }

    fn remember(&mut self) {
        self.undo.push((self.layouts.clone(), self.index));
        if self.undo.len() > 100 {
            self.undo.remove(0);
        }
    }

    pub fn mouse(&mut self, kind: Mouse, x: i32, y: i32) -> Outcome {
        self.mouse = (x, y);
        match kind {
            Mouse::Move => {
                if let Some(Press::Line(d)) = &self.press {
                    let d = d.clone();
                    let pos = if d.axis == Axis::Cols { x } else { y };
                    let len = d.span.1 - d.span.0;
                    let pos = d.span.0 + (self.pull(pos - d.span.0, len) * len as f64).round() as i32;
                    let min = self.monitor.px(80);
                    self.layouts.list[self.index].tree.move_divider(&d, pos, min);
                }
            }
            Mouse::Down => {
                self.press = if let Some(b) = self.button_at((x, y)) {
                    Some(Press::Button(b))
                } else if self.bar().contains(x, y) {
                    None
                } else if let Some(d) = self.line_at((x, y)) {
                    self.remember();
                    Some(Press::Line(d))
                } else {
                    self.zone_at((x, y)).map(|z| Press::Zone(z.0))
                };
            }
            Mouse::Up => match self.press.take() {
                Some(Press::Button(b)) if self.button_at((x, y)) == Some(b) => return self.act(b),
                Some(Press::Zone(i)) => {
                    if let Some((now, z)) = self.zone_at((x, y))
                        && now == i
                        && z.w().max(z.h()) >= self.monitor.px(160)
                    {
                        let (axis, at) = self.cut(z);
                        self.remember();
                        self.layouts.list[self.index].tree.split(i, axis, at);
                    }
                }
                _ => {}
            },
            Mouse::Right => {
                if self.press.is_none()
                    && let Some((i, _)) = self.zone_at((x, y))
                {
                    self.remember();
                    self.layouts.list[self.index].tree.remove(i);
                }
            }
        }
        self.pointer();
        Outcome::Stay
    }

    fn pointer(&self) {
        let axis = match &self.press {
            Some(Press::Line(d)) => Some(d.axis),
            _ if self.bar().contains(self.mouse.0, self.mouse.1) => None,
            _ => self.line_at(self.mouse).map(|d| d.axis),
        };
        let id = match axis {
            Some(Axis::Cols) => IDC_SIZEWE,
            Some(Axis::Rows) => IDC_SIZENS,
            None => IDC_ARROW,
        };
        unsafe { SetCursor(LoadCursorW(None, id).ok()) };
    }

    fn act(&mut self, action: Do) -> Outcome {
        self.finish_rename();
        self.press = None;
        let n = self.layouts.list.len();
        match action {
            Do::Previous => self.index = (self.index + n - 1) % n,
            Do::Next => self.index = (self.index + 1) % n,
            Do::Rename => self.rename = Some(self.layouts.list[self.index].name.clone()),
            Do::New => {
                self.remember();
                let name = (n + 1..).map(|i| format!("Layout {i}")).find(|s| self.layouts.list.iter().all(|l| l.name != *s));
                self.layouts.list.push(Layout { name: name.unwrap_or_default(), tree: Node::Zone });
                self.index = n;
            }
            Do::Delete => {
                self.remember();
                self.layouts.delete(self.index);
                self.index = self.index.min(self.layouts.list.len() - 1);
            }
            Do::Undo => {
                if let Some((layouts, index)) = self.undo.pop() {
                    (self.layouts, self.index) = (layouts, index);
                }
            }
            Do::Save => return Outcome::Save,
            Do::Cancel => return Outcome::Cancel,
        }
        Outcome::Stay
    }

    fn finish_rename(&mut self) {
        if let Some(name) = self.rename.take() {
            let name = name.trim();
            if !name.is_empty() && name != self.layouts.list[self.index].name {
                self.remember();
                self.layouts.list[self.index].name = name.into();
            }
        }
    }

    pub fn typed(&mut self, c: char) {
        if let Some(name) = &mut self.rename
            && !c.is_control()
            && name.chars().count() < 28
        {
            name.push(c);
        }
    }

    pub fn key(&mut self, key: VIRTUAL_KEY) -> Outcome {
        if let Some(name) = &mut self.rename {
            match key {
                VK_RETURN => self.finish_rename(),
                VK_ESCAPE => self.rename = None,
                VK_BACK => {
                    name.pop();
                }
                _ => {}
            }
            return Outcome::Stay;
        }
        let action = match key {
            VK_LEFT => Do::Previous,
            VK_RIGHT | VK_TAB => Do::Next,
            VK_N => Do::New,
            VK_F2 => Do::Rename,
            VK_DELETE => Do::Delete,
            VK_Z if key_down(VK_CONTROL) => Do::Undo,
            VK_RETURN => Do::Save,
            VK_ESCAPE => Do::Cancel,
            _ => {
                if (VK_1.0..=VK_9.0).contains(&key.0) && ((key.0 - VK_1.0) as usize) < self.layouts.list.len() {
                    self.index = (key.0 - VK_1.0) as usize;
                }
                return Outcome::Stay;
            }
        };
        self.act(action)
    }

    pub fn paint(&self, canvas: &mut Canvas) {
        let _ = canvas.paint(self.hwnd, self.monitor.work, |p| self.draw(p));
    }

    fn draw(&self, p: &Painter) {
        let s = self.monitor.scale;
        let area = self.area();
        p.fill(area, 0.0, alpha([0.0, 0.0, 0.0], 0.72));
        let over_button = self.button_at(self.mouse);
        let over_bar = self.bar().contains(self.mouse.0, self.mouse.1);
        let line = match &self.press {
            Some(Press::Line(d)) => Some(d.clone()),
            _ if over_bar => None,
            _ => self.line_at(self.mouse),
        };
        for (i, z) in self.zones().into_iter().enumerate() {
            let hot = line.is_none() && !over_bar && z.contains(self.mouse.0, self.mouse.1);
            p.fill(z, 8.0 * s, alpha(NAVY, 0.92));
            if hot {
                p.fill(z, 8.0 * s, alpha(self.accent, 0.16));
            }
            p.stroke(z, 8.0 * s, 1.5 * s, alpha(if hot { self.accent } else { LINE }, 0.9));
            let (cx, cy) = z.center();
            let row = |top: f32, h: f32| Rect::new(z.l, cy + (top * s) as i32, z.r, cy + ((top + h) * s) as i32);
            p.text(&(i + 1).to_string(), row(-44.0, 56.0), 40.0 * s, alpha(WHITE, 0.9));
            p.text(&format!("{} × {}", z.w(), z.h()), row(14.0, 24.0), 14.0 * s, alpha(WHITE, 0.55));
            if hot && z.w().max(z.h()) >= self.monitor.px(160) {
                let (axis, at) = self.cut(z);
                let half = self.monitor.px(1).max(1);
                let r = match axis {
                    Axis::Cols => {
                        let x = z.l + (z.w() as f64 * at) as i32;
                        Rect::new(x - half, z.t, x + half, z.b)
                    }
                    Axis::Rows => {
                        let y = z.t + (z.h() as f64 * at) as i32;
                        Rect::new(z.l, y - half, z.r, y + half)
                    }
                };
                p.fill(r, 0.0, alpha(self.accent, 1.0));
                let (mx, my) = if axis == Axis::Cols { (r.l, (z.b - self.monitor.px(24)).min(area.b - self.monitor.px(80))) } else { (cx, r.t) };
                let tag = Rect::new(mx - self.monitor.px(44), my - self.monitor.px(13), mx + self.monitor.px(44), my + self.monitor.px(13));
                p.fill(tag, 6.0 * s, alpha(self.accent, 1.0));
                p.text(&format!("{:.0} / {:.0}", at * 100.0, 100.0 - at * 100.0), tag, 13.0 * s, alpha(WHITE, 1.0));
            }
        }
        if let Some(d) = line {
            p.fill(d.rect.grow(1), 3.0 * s, alpha(self.accent, 1.0));
        }
        let buttons = self.buttons();
        let bar = self.bar();
        p.fill(bar, 10.0 * s, alpha([0.01, 0.016, 0.04], 0.97));
        p.stroke(bar, 10.0 * s, 1.0 * s, alpha(LINE, 0.6));
        for (r, label, action) in &buttons {
            let hot = over_button == Some(*action);
            if *action == Do::Save {
                p.fill(*r, 6.0 * s, alpha(self.accent, if hot { 1.0 } else { 0.8 }));
            } else if hot || (*action == Do::Rename && self.rename.is_some()) {
                p.fill(*r, 6.0 * s, alpha(LINE, 0.35));
            }
            p.text(label, *r, 14.0 * s, alpha(WHITE, 0.95));
        }
        let (w, h) = (self.monitor.px(880).min(area.w()), self.monitor.px(34));
        let bottom = area.b - self.monitor.px(24);
        let hint = Rect::new((area.w() - w) / 2, bottom - h, (area.w() + w) / 2, bottom);
        p.fill(hint, 10.0 * s, alpha([0.01, 0.016, 0.04], 0.97));
        p.text(HINT, hint, 13.0 * s, alpha(WHITE, 0.75));
    }
}
