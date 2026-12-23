//! The Screens panel: a map of all screens, and grids to put on them.

use crate::editor::Mouse;
use crate::gfx::{Canvas, Color, LINE, NAVY, Painter, WHITE, alpha};
use crate::screen::Monitor;
use splitsail_core::config::Layouts;
use splitsail_core::geom::Rect;
use splitsail_core::layout::Node;
use splitsail_core::screens::{self, Grid};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, LoadCursorW, SetCursor};

/// Size of the panel at 100% zoom.
const SIZE: (i32, i32) = (1120, 744);
const BLACK: [f32; 3] = [0.01, 0.016, 0.04];

/// What the user asked for, about the selected screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    Nothing,
    Close,
    Grid(Grid),
    /// The layout before or after the current one.
    Previous,
    Next,
    Edit,
    UseOnAll,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    Screen(usize),
    Button(&'static str, Ask),
    /// Shows the name of the current layout.
    Name,
}

pub struct Panel {
    pub hwnd: HWND,
    /// The screen the panel itself is on.
    pub host: Monitor,
    /// Id of the screen being managed.
    pub selected: String,
    accent: [f32; 3],
    mouse: (i32, i32),
    pressed: Option<Item>,
}

impl Panel {
    pub fn new(hwnd: HWND, host: Monitor, accent: [f32; 3]) -> Self {
        Self { hwnd, selected: host.id.clone(), host, accent, mouse: (-1, -1), pressed: None }
    }

    /// The zoom of the screen, or less if the panel would not fit on it.
    fn scale(&self) -> f32 {
        let fit = |have: i32, need: i32| have as f32 / (need + 24) as f32;
        self.host.scale.min(fit(self.host.work.w(), SIZE.0)).min(fit(self.host.work.h(), SIZE.1))
    }

    /// A place in the panel, given at 100% zoom.
    fn at(&self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        let s = self.scale();
        let px = |v: i32| (v as f32 * s).round() as i32;
        let left = (self.host.work.w() - px(SIZE.0)) / 2;
        let top = (self.host.work.h() - px(SIZE.1)) / 2;
        Rect::new(left + px(x), top + px(y), left + px(x + w), top + px(y + h))
    }

    fn current<'a>(&self, screens: &'a [Monitor]) -> Option<(usize, &'a Monitor)> {
        screens.iter().enumerate().find(|m| m.1.id == self.selected).or(screens.iter().enumerate().next())
    }

    fn items(&self, screens: &[Monitor]) -> Vec<(Rect, Item)> {
        let full: Vec<Rect> = screens.iter().map(|m| m.full).collect();
        let map = screens::map(&full, self.at(32, 84, 1056, 250));
        let mut out: Vec<(Rect, Item)> = map.into_iter().enumerate().map(|(i, r)| (r, Item::Screen(i))).collect();
        let upright = self.current(screens).is_some_and(|m| m.1.shape().upright());
        for (row, grids) in screens::presets(upright).into_iter().enumerate() {
            for (i, g) in grids.into_iter().enumerate() {
                let r = self.at(32 + i as i32 * 152, 412 + row as i32 * 136, 144, 108);
                out.push((r, Item::Button("", Ask::Grid(g))));
            }
        }
        for (x, w, item) in [
            (32, 40, Item::Button("‹", Ask::Previous)),
            (78, 230, Item::Name),
            (314, 40, Item::Button("›", Ask::Next)),
            (378, 150, Item::Button("Edit this layout", Ask::Edit)),
            (540, 180, Item::Button("Use on all screens", Ask::UseOnAll)),
            (988, 100, Item::Button("Done", Ask::Close)),
        ] {
            out.push((self.at(x, 684, w, 38), item));
        }
        out
    }

    fn hit(&self, screens: &[Monitor]) -> Option<Item> {
        self.items(screens).into_iter().find(|i| i.0.contains(self.mouse.0, self.mouse.1)).map(|i| i.1)
    }

    pub fn mouse(&mut self, kind: Mouse, x: i32, y: i32, screens: &[Monitor]) -> Ask {
        self.mouse = (x, y);
        unsafe { SetCursor(LoadCursorW(None, IDC_ARROW).ok()) };
        let hit = self.hit(screens);
        match kind {
            Mouse::Down => {
                self.pressed = hit;
                if !self.at(0, 0, SIZE.0, SIZE.1).contains(x, y) {
                    return Ask::Close;
                }
            }
            Mouse::Up if hit == self.pressed.take() => match hit {
                Some(Item::Screen(i)) => self.selected = screens[i].id.clone(),
                Some(Item::Button(_, ask)) => return ask,
                _ => {}
            },
            _ => {}
        }
        Ask::Nothing
    }

    pub fn key(&mut self, key: VIRTUAL_KEY, screens: &[Monitor]) -> Ask {
        let now = self.current(screens).map_or(0, |m| m.0);
        let select = match key {
            VK_ESCAPE | VK_RETURN => return Ask::Close,
            VK_LEFT => return Ask::Previous,
            VK_RIGHT => return Ask::Next,
            VK_E => return Ask::Edit,
            VK_A => return Ask::UseOnAll,
            VK_TAB => (now + 1) % screens.len().max(1),
            _ => (key.0 as usize).wrapping_sub(VK_1.0 as usize),
        };
        if let Some(m) = screens.get(select) {
            self.selected = m.id.clone();
        }
        Ask::Nothing
    }

    pub fn paint(&self, canvas: &mut Canvas, screens: &[Monitor], layouts: &Layouts) {
        let _ = canvas.paint(self.hwnd, self.host.work, |p| self.draw(p, screens, layouts));
    }

    fn zones(&self, p: &Painter, tree: &Node, r: Rect, fill: Color, line: Color) {
        let s = self.scale();
        for z in tree.zones(r, 0) {
            let z = z.grow(-(1.0 * s).round().max(1.0) as i32);
            p.fill(z, 2.0 * s, fill);
            p.stroke(z, 2.0 * s, s.max(1.0), line);
        }
    }

    fn draw(&self, p: &Painter, screens: &[Monitor], layouts: &Layouts) {
        let s = self.scale();
        p.fill(Rect::new(0, 0, self.host.work.w(), self.host.work.h()), 0.0, alpha([0.0; 3], 0.55));
        let card = self.at(0, 0, SIZE.0, SIZE.1);
        p.fill(card, 14.0 * s, alpha(BLACK, 0.98));
        p.stroke(card, 14.0 * s, 1.0 * s, alpha(LINE, 0.6));
        p.text("Screens", self.at(32, 14, 1056, 34), 22.0 * s, alpha(WHITE, 1.0));
        let count = match screens.len() {
            1 => "1 screen connected".to_string(),
            n => format!("{n} screens connected   ·   click one to manage it"),
        };
        p.text(&count, self.at(32, 48, 1056, 22), 13.0 * s, alpha(WHITE, 0.6));

        let Some((number, screen)) = self.current(screens) else { return };
        let shape = screen.shape();
        let (w, h) = shape.room();
        let info = format!(
            "{}  {}   ·   {} × {} pixels   ·   {:.0}% zoom   ·   room like {} × {}   ·   {} Hz   ·   {}",
            number + 1,
            screen.name,
            screen.full.w(),
            screen.full.h(),
            screen.scale * 100.0,
            w,
            h,
            screen.hertz,
            if shape.upright() { "upright" } else { "wide" },
        );
        p.text(&info, self.at(32, 344, 1056, 24), 13.0 * s, alpha(WHITE, 0.9));
        p.text("Equal grids, odd numbers", self.at(32, 384, 1056, 22), 13.0 * s, alpha(WHITE, 0.6));
        p.text("Full screen, and even numbers", self.at(32, 522, 1056, 22), 13.0 * s, alpha(WHITE, 0.6));

        let hover = self.hit(screens);
        let current = &layouts.list[layouts.index_for(&screen.id)];
        let current_text = current.tree.to_string();
        let suggested = shape.suggest();
        for (r, item) in self.items(screens) {
            let hot = hover == Some(item);
            match item {
                Item::Screen(i) => {
                    let m = &screens[i];
                    let picked = i == number;
                    let r = r.grow(-(3.0 * s) as i32);
                    p.fill(r, 6.0 * s, alpha(NAVY, 1.0));
                    let line = alpha(if picked { self.accent } else { LINE }, 0.55);
                    let tree = &layouts.list[layouts.index_for(&m.id)].tree;
                    self.zones(p, tree, r.grow(-(3.0 * s) as i32), alpha(self.accent, if picked { 0.20 } else { 0.07 }), line);
                    let edge = if picked { alpha(self.accent, 1.0) } else { alpha(LINE, if hot { 1.0 } else { 0.7 }) };
                    p.stroke(r, 6.0 * s, if picked { 3.0 } else { 1.5 } * s, edge);
                    let (_, cy) = r.center();
                    let line = |top: f32, h: f32| Rect::new(r.l, cy + (top * s) as i32, r.r, cy + ((top + h) * s) as i32);
                    // A plate, so the lines of the zones do not run through the words.
                    let (cx, _) = r.center();
                    let half = ((74.0 * s) as i32).min(r.w() / 2 - (4.0 * s) as i32);
                    let plate = Rect::new(cx - half, cy - (38.0 * s) as i32, cx + half, cy + (40.0 * s) as i32);
                    p.fill(plate, 6.0 * s, alpha(BLACK, 0.85));
                    p.text(&(i + 1).to_string(), line(-38.0, 38.0), 28.0 * s, alpha(WHITE, 1.0));
                    p.text(&m.name, line(0.0, 18.0), 12.0 * s, alpha(WHITE, 0.95));
                    p.text(&m.size_text(), line(18.0, 18.0), 11.0 * s, alpha(WHITE, 0.75));
                }
                Item::Button(_, Ask::Grid(g)) => {
                    let tree = g.tree();
                    let on = tree.to_string() == current_text;
                    let fits = shape.fits(&tree);
                    let ink = if fits || on { 1.0 } else { 0.45 };
                    p.fill(r, 8.0 * s, if on { alpha(self.accent, 0.28) } else { alpha(NAVY, 1.0) });
                    let edge = if on || hot { alpha(self.accent, 1.0) } else { alpha(LINE, 0.4) };
                    p.stroke(r, 8.0 * s, if on { 2.0 } else { 1.0 } * s, edge);
                    let (cx, _) = r.center();
                    let (half, tall) = if shape.upright() { (17.0 * s, 52.0 * s) } else { (43.0 * s, 48.0 * s) };
                    let top = r.t + (8.0 * s) as i32;
                    let picture = Rect::new(cx - half as i32, top, cx + half as i32, top + tall as i32);
                    self.zones(p, &tree, picture, alpha(self.accent, 0.45 * ink), alpha(WHITE, 0.45 * ink));
                    let line = |y: f32| Rect::new(r.l, r.t + (y * s) as i32, r.r, r.t + ((y + 18.0) * s) as i32);
                    p.text(&g.name(), line(64.0), 12.5 * s, alpha(WHITE, 0.95 * ink));
                    let note = match (on, g == suggested, fits) {
                        (true, ..) => "In use",
                        (_, true, _) => "Suggested",
                        (.., false) => "Tight on this screen",
                        _ => "",
                    };
                    p.text(note, line(83.0), 11.0 * s, alpha(WHITE, 0.6 * ink.max(0.8)));
                }
                Item::Button(label, ask) => {
                    let main = ask == Ask::Close;
                    let fill = match (main, hot) {
                        (true, hot) => alpha(self.accent, if hot { 1.0 } else { 0.8 }),
                        (false, true) => alpha(LINE, 0.45),
                        (false, false) => alpha(LINE, 0.2),
                    };
                    p.fill(r, 7.0 * s, fill);
                    p.text(label, r, 13.5 * s, alpha(WHITE, 0.95));
                }
                Item::Name => {
                    p.stroke(r, 7.0 * s, 1.0 * s, alpha(LINE, 0.5));
                    p.text(&current.name, r, 13.5 * s, alpha(WHITE, 0.95));
                }
            }
        }
    }
}
