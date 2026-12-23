//! What Splitsail does with each event.

use crate::editor::{Editor, Mouse, Outcome};
use crate::gfx::{Canvas, LINE, NAVY, WHITE, alpha};
use crate::panel::{Ask, Panel};
use crate::screen::{self, Monitor};
use crate::win;
use crate::{shell, shell::Event};
use std::collections::HashMap;
use std::path::PathBuf;
use splitsail_core::config::{Config, Layouts, parse_color};
use splitsail_core::geom::Rect;
use splitsail_core::hotkey;
use splitsail_core::select::{self, Dir};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Power::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_DRAG: usize = 1;
const TIMER_FLASH: usize = 2;
const TIMER_SCREENS: usize = 3;
const DIRS: [(Dir, VIRTUAL_KEY); 4] =
    [(Dir::Left, VK_LEFT), (Dir::Right, VK_RIGHT), (Dir::Up, VK_UP), (Dir::Down, VK_DOWN)];

/// A window that sits in one or more zones.
struct Snapped {
    screen: String,
    zones: Vec<usize>,
    old_size: (i32, i32),
}

struct Drag {
    hwnd: HWND,
    old_size: (i32, i32),
    /// Screen and zones picked now; `None` while the zones are hidden.
    pick: Option<(isize, Vec<usize>)>,
    /// Zones picked when Ctrl went down.
    anchor: Option<(isize, Vec<usize>)>,
}

#[derive(Clone, Copy)]
enum Action {
    Move(Dir),
    Extend(Dir),
    Layout(usize),
    Edit,
    Screens,
    Pin,
}

pub struct App {
    main: HWND,
    overlay: HWND,
    dir: PathBuf,
    config: Config,
    layouts: Layouts,
    monitors: Vec<Monitor>,
    canvas: Canvas,
    editor: Option<Editor>,
    panel: Option<Panel>,
    drag: Option<Drag>,
    snapped: HashMap<isize, Snapped>,
    pinned: Vec<isize>,
    awake: bool,
    keys: Vec<Action>,
}

fn raw(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn handle(raw: isize) -> HWND {
    HWND(raw as *mut _)
}

impl App {
    pub fn new(main: HWND, overlay: HWND, dir: PathBuf) -> windows::core::Result<Self> {
        let mut app = Self {
            main,
            overlay,
            dir,
            config: Config::default(),
            layouts: Layouts::default(),
            monitors: screen::measure(),
            canvas: Canvas::new()?,
            editor: None,
            panel: None,
            drag: None,
            snapped: HashMap::new(),
            pinned: Vec::new(),
            awake: false,
            keys: Vec::new(),
        };
        app.reload();
        Ok(app)
    }

    fn accent(&self) -> [f32; 3] {
        parse_color(&self.config.zones.accent).unwrap_or([0.18, 0.42, 1.0])
    }

    fn reload(&mut self) {
        let mut problems = Vec::new();
        match Config::load(&self.dir.join("config.toml")) {
            Ok(c) => self.config = c,
            Err(e) => problems.push(format!("config.toml was not used: {e}")),
        }
        let path = self.dir.join("layouts.toml");
        match Layouts::load(&path) {
            Ok(l) => self.layouts = l,
            Err(e) => {
                // The editor writes this file, so keep what the user had.
                let _ = std::fs::copy(&path, self.dir.join("layouts.bad.toml"));
                problems.push(format!("layouts.toml was not used: {e}"));
            }
        }
        self.adopt_screens(false);
        self.register_keys(&mut problems);
        if !problems.is_empty() {
            shell::notify(self.main, "Check the Splitsail settings", &problems.join("\n"));
        }
    }

    fn register_keys(&mut self, problems: &mut Vec<String>) {
        for id in 0..self.keys.len() {
            let _ = unsafe { UnregisterHotKey(Some(self.main), id as i32) };
        }
        self.keys.clear();
        let k = self.config.keys.clone();
        let mut wanted: Vec<(String, u32, u32, Action)> = Vec::new();
        let mut mods = |text: &str| hotkey::parse_mods(text).map_err(|e| problems.push(e)).ok();
        if let Some(m) = mods(&k.move_window) {
            wanted.extend(DIRS.map(|(d, key)| (format!("{}+arrow", k.move_window), m, key.0 as u32, Action::Move(d))));
        }
        if let Some(m) = mods(&k.extend_window) {
            wanted.extend(DIRS.map(|(d, key)| (format!("{}+arrow", k.extend_window), m, key.0 as u32, Action::Extend(d))));
        }
        if let Some(m) = mods(&k.pick_layout) {
            wanted.extend((0..9).map(|i| (format!("{}+{}", k.pick_layout, i + 1), m, 0x31 + i as u32, Action::Layout(i))));
        }
        for (text, action) in [(&k.edit_layouts, Action::Edit), (&k.screens, Action::Screens), (&k.always_on_top, Action::Pin)] {
            match hotkey::parse(text) {
                Ok(h) => wanted.push((text.clone(), h.mods, h.key, action)),
                Err(e) => problems.push(e),
            }
        }
        let mut taken = Vec::new();
        for (text, mods, key, action) in wanted {
            let id = self.keys.len() as i32;
            if unsafe { RegisterHotKey(Some(self.main), id, HOT_KEY_MODIFIERS(mods), key) }.is_ok() {
                self.keys.push(action);
            } else if !taken.contains(&text) {
                taken.push(text);
            }
        }
        if !taken.is_empty() {
            problems.push(format!("Already used by another program: {}", taken.join(", ")));
        }
    }

    /// Returns false when Splitsail should close.
    pub fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::DragStart(h) => self.drag_start(handle(h)),
            Event::DragEnd(h) => self.drag_end(handle(h)),
            Event::Timer(TIMER_DRAG) => self.drag_tick(),
            Event::Timer(TIMER_FLASH) => {
                self.stop_timer(TIMER_FLASH);
                if self.drag.is_none() {
                    self.hide_overlay();
                }
            }
            Event::Timer(TIMER_SCREENS) if self.drag.is_none() => {
                self.stop_timer(TIMER_SCREENS);
                self.look_at_screens();
            }
            Event::Timer(_) => {}
            Event::Hotkey(id) => match self.keys.get(id).copied() {
                Some(Action::Move(d)) => self.keyboard(d, false),
                Some(Action::Extend(d)) => self.keyboard(d, true),
                Some(Action::Layout(i)) => self.pick_layout(i),
                Some(Action::Edit) => self.edit(),
                Some(Action::Screens) => self.screens_panel(),
                Some(Action::Pin) => self.pin(),
                None => {}
            },
            // Windows sends several of these and moves windows around meanwhile, so wait for quiet.
            Event::ScreensChanged => self.timer(TIMER_SCREENS, 500),
            Event::Tray => return self.menu(),
            Event::Edit => self.edit(),
            Event::Screens => self.screens_panel(),
            Event::Layout(i) => self.pick_layout(i),
            Event::Reload => self.reload(),
            Event::Quit => return false,
            Event::Mouse(kind, x, y) if self.panel.is_some() => self.panel_event(|p, s| p.mouse(kind, x, y, s)),
            Event::Key(k) if self.panel.is_some() => self.panel_event(|p, s| p.key(VIRTUAL_KEY(k), s)),
            Event::Mouse(kind, x, y) => self.editor_event(|e| e.mouse(kind, x, y), kind == Mouse::Down, kind == Mouse::Up),
            Event::Key(k) => self.editor_event(|e| e.key(VIRTUAL_KEY(k)), false, false),
            Event::Char(c) => self.editor_event(
                |e| {
                    e.typed(c);
                    Outcome::Stay
                },
                false,
                false,
            ),
        }
        true
    }

    pub fn close(&mut self) {
        for &h in &self.pinned {
            win::set_topmost(handle(h), false);
        }
        self.set_awake(false);
    }

    fn timer(&self, id: usize, ms: u32) {
        unsafe { SetTimer(Some(self.main), id, ms, None) };
    }

    fn stop_timer(&self, id: usize) {
        let _ = unsafe { KillTimer(Some(self.main), id) };
    }

    fn monitor(&self, handle: isize) -> Option<&Monitor> {
        self.monitors.iter().find(|m| m.handle == handle).or(self.monitors.first())
    }

    /// The screen a point is on, or the nearest one.
    fn screen_at(&self, (x, y): (i32, i32)) -> Option<&Monitor> {
        self.monitors.iter().min_by_key(|m| m.full.distance2(x, y))
    }

    fn zones(&self, m: &Monitor) -> Vec<Rect> {
        self.layouts.list[self.layouts.index_for(&m.id)].tree.zones(m.work, m.px(self.config.zones.gap))
    }

    // Screens

    /// Measures the screens again and acts if anything about them changed.
    fn look_at_screens(&mut self) {
        let now = screen::measure();
        if now.is_empty() || now == self.monitors {
            return;
        }
        self.monitors = now;
        self.close_editor();
        self.adopt_screens(true);
        self.follow(None);
        if let Some(p) = self.panel.take() {
            let _ = unsafe { DestroyWindow(p.hwnd) };
            self.screens_panel();
            if let Some(new) = self.panel.as_mut().filter(|_| self.monitors.iter().any(|m| m.id == p.selected)) {
                new.selected = p.selected;
            }
            self.paint_panel();
        }
    }

    /// Gives screens Splitsail has not seen before a grid that suits them.
    fn adopt_screens(&mut self, tell: bool) {
        let mut new = Vec::new();
        for m in &self.monitors {
            if !self.layouts.screens.contains_key(&m.id) {
                let grid = m.shape().suggest();
                let index = self.layouts.find_or_add(grid.name(), grid.tree());
                self.layouts.screens.insert(m.id.clone(), index);
                new.push(format!("{}, {}: {}", m.name, m.size_text(), self.layouts.list[index].name));
            }
        }
        if !new.is_empty() {
            self.save_layouts();
            if tell {
                shell::notify(self.main, "New screen", &new.join("\n"));
            }
        }
    }

    fn screens_panel(&mut self) {
        if let Some(p) = &self.panel {
            let _ = unsafe { SetForegroundWindow(p.hwnd) };
            return;
        }
        if self.editor.is_some() || self.drag.is_some() {
            return;
        }
        self.look_at_screens();
        let Some(m) = self.screen_at(win::cursor()).cloned() else { return };
        let Ok(hwnd) = shell::editor_window(m.work) else { return };
        self.panel = Some(Panel::new(hwnd, m, self.accent()));
        self.paint_panel();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    fn paint_panel(&mut self) {
        if let Some(p) = &self.panel {
            p.paint(&mut self.canvas, &self.monitors, &self.layouts);
        }
    }

    fn close_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            let _ = unsafe { DestroyWindow(p.hwnd) };
        }
    }

    fn panel_event(&mut self, f: impl FnOnce(&mut Panel, &[Monitor]) -> Ask) {
        let Some(p) = &mut self.panel else { return };
        let ask = f(p, &self.monitors);
        let id = p.selected.clone();
        let (now, count) = (self.layouts.index_for(&id), self.layouts.list.len());
        let index = match ask {
            Ask::Nothing => return self.paint_panel(),
            Ask::Close => return self.close_panel(),
            Ask::Edit => {
                self.close_panel();
                if let Some(m) = self.monitors.iter().find(|m| m.id == id).cloned() {
                    self.edit_on(m);
                }
                return;
            }
            Ask::Grid(g) => self.layouts.find_or_add(g.name(), g.tree()),
            Ask::Previous => (now + count - 1) % count,
            Ask::Next => (now + 1) % count,
            Ask::UseOnAll => now,
        };
        for m in &self.monitors {
            if ask == Ask::UseOnAll || m.id == id {
                self.layouts.screens.insert(m.id.clone(), index);
            }
        }
        self.save_layouts();
        self.follow((ask != Ask::UseOnAll).then_some(id.as_str()));
        self.paint_panel();
    }

    // Dragging with the mouse

    fn drag_start(&mut self, hwnd: HWND) {
        if self.editor.is_some() || self.panel.is_some() || !win::manageable(hwnd, &self.config.zones.exclude) {
            return;
        }
        // Not every change of zoom is announced, so measure before it matters.
        self.look_at_screens();
        if win::resizing() {
            self.snapped.remove(&raw(hwnd));
            return;
        }
        self.drag = Some(Drag { hwnd, old_size: win::normal_size(hwnd), pick: None, anchor: None });
        self.timer(TIMER_DRAG, 15);
        self.drag_tick();
    }

    fn drag_tick(&mut self) {
        let Some(mut drag) = self.drag.take() else { return self.stop_timer(TIMER_DRAG) };
        if !win::alive(drag.hwnd) {
            self.stop_timer(TIMER_DRAG);
            return self.hide_overlay();
        }
        let pick = (win::key_down(VK_SHIFT) == self.config.zones.hold_shift)
            .then(|| self.pick_at_mouse(&mut drag))
            .flatten();
        if pick != drag.pick {
            match &pick {
                Some((screen, zones)) => self.show_overlay(*screen, zones, Some(drag.hwnd)),
                None => self.hide_overlay(),
            }
            drag.pick = pick;
        }
        self.drag = Some(drag);
    }

    fn pick_at_mouse(&self, drag: &mut Drag) -> Option<(isize, Vec<usize>)> {
        let (x, y) = win::cursor();
        let m = self.screen_at((x, y))?;
        let zones = self.zones(m);
        let mut picked = select::at_point(&zones, x, y, m.px(self.config.zones.reach));
        if win::key_down(VK_CONTROL) {
            let anchor = drag.anchor.get_or_insert_with(|| (m.handle, picked.clone()));
            if anchor.0 == m.handle {
                picked.extend(&anchor.1);
                picked = select::span(&zones, &picked);
            }
        } else {
            drag.anchor = None;
        }
        Some((m.handle, picked))
    }

    fn drag_end(&mut self, hwnd: HWND) {
        if self.drag.as_ref().is_none_or(|d| d.hwnd != hwnd) {
            return;
        }
        // Escape ends the drag with the button still down: then nothing should move.
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let cancelled = win::key_down(if swapped { VK_RBUTTON } else { VK_LBUTTON }) || win::key_down(VK_ESCAPE);
        self.drag_tick();
        self.stop_timer(TIMER_DRAG);
        self.hide_overlay();
        let Some(drag) = self.drag.take() else { return };
        // Maximized here means dropped on the top edge, or a browser tab that joined another window.
        if cancelled || !win::alive(hwnd) || unsafe { IsZoomed(hwnd).as_bool() } {
            return;
        }
        let before = self.snapped.remove(&raw(hwnd));
        match drag.pick {
            Some((screen, zones)) => {
                let old_size = before.map_or(drag.old_size, |s| s.old_size);
                self.snap(hwnd, screen, zones, old_size);
            }
            None => {
                if let Some(s) = before.filter(|_| self.config.zones.restore_size) {
                    win::resize_under_mouse(hwnd, s.old_size);
                }
            }
        }
    }

    fn snap(&mut self, hwnd: HWND, screen: isize, zones: Vec<usize>, old_size: (i32, i32)) {
        let Some(m) = self.monitor(screen) else { return };
        let Some(to) = select::bounds(&self.zones(m), &zones) else { return };
        let (screen, area) = (m.id.clone(), m.work);
        if !win::place(hwnd, to, area) {
            shell::notify(
                self.main,
                "Windows did not let Splitsail move that window",
                "It probably runs as administrator. Run Splitsail as administrator to move it too.",
            );
            return;
        }
        self.snapped.retain(|h, _| win::alive(handle(*h)));
        self.snapped.insert(raw(hwnd), Snapped { screen, zones, old_size });
    }

    // Keyboard

    fn keyboard(&mut self, dir: Dir, extend: bool) {
        let hwnd = unsafe { GetForegroundWindow() };
        if self.editor.is_some() || self.panel.is_some() || self.drag.is_some() || !win::manageable(hwnd, &self.config.zones.exclude) {
            return;
        }
        let Some(home) = self.screen_at(win::visible_rect(hwnd).center()) else { return };
        let home_zones = self.zones(home);
        let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
        let known = self.snapped.get(&raw(hwnd)).filter(|s| s.screen == home.id && !zoomed);
        let current = known.map(|s| s.zones.clone()).unwrap_or_default();
        let old_size = known.map_or_else(|| win::normal_size(hwnd), |s| s.old_size);
        let (cx, cy) = win::visible_rect(hwnd).center();
        let from = select::bounds(&home_zones, &current).unwrap_or(Rect::new(cx, cy, cx + 1, cy + 1));

        let target = if extend && !current.is_empty() {
            select::neighbour(&home_zones, from, dir).map(|next| {
                let mut all = current.clone();
                all.push(next);
                (home.handle, select::span(&home_zones, &all))
            })
        } else {
            // All screens together, so the arrows walk from one screen to the next.
            let (mut owners, mut rects) = (Vec::new(), Vec::new());
            for m in &self.monitors {
                for (i, z) in self.zones(m).into_iter().enumerate() {
                    owners.push((m.handle, i));
                    rects.push(z);
                }
            }
            select::neighbour(&rects, from, dir).map(|i| (owners[i].0, vec![owners[i].1]))
        };
        let target = target.or_else(|| current.is_empty().then(|| (home.handle, select::at_point(&home_zones, cx, cy, 0))));
        if let Some((screen, zones)) = target {
            self.snap(hwnd, screen, zones, old_size);
        }
    }

    // Layouts

    fn pick_layout(&mut self, index: usize) {
        let Some(m) = self.screen_at(win::cursor()) else { return };
        if index >= self.layouts.list.len() || self.editor.is_some() || self.panel.is_some() {
            return;
        }
        let (id, screen) = (m.id.clone(), m.handle);
        self.layouts.screens.insert(id.clone(), index);
        self.save_layouts();
        self.follow(Some(&id));
        self.show_overlay(screen, &[], None);
        self.timer(TIMER_FLASH, 700);
    }

    fn save_layouts(&self) {
        if let Err(e) = self.layouts.save(&self.dir.join("layouts.toml")) {
            shell::notify(self.main, "The layouts could not be saved", &e.to_string());
        }
    }

    /// Puts snapped windows back on their zones after the zones changed.
    fn follow(&mut self, screen: Option<&str>) {
        self.snapped.retain(|h, _| win::alive(handle(*h)));
        if !self.config.zones.follow_layout {
            return;
        }
        let mut moves = Vec::new();
        for (h, s) in &mut self.snapped {
            if screen.is_some_and(|id| id != s.screen) {
                continue;
            }
            let Some(m) = self.monitors.iter().find(|m| m.id == s.screen) else { continue };
            let layout = &self.layouts.list[self.layouts.index_for(&m.id)];
            let zones = layout.tree.zones(m.work, m.px(self.config.zones.gap));
            // A layout with fewer zones: the extra windows share the last one.
            s.zones.iter_mut().for_each(|z| *z = (*z).min(zones.len() - 1));
            s.zones.dedup();
            if let Some(to) = select::bounds(&zones, &s.zones) {
                moves.push((*h, to, m.work));
            }
        }
        for (h, to, area) in moves {
            let hwnd = handle(h);
            if unsafe { !IsIconic(hwnd).as_bool() && !IsZoomed(hwnd).as_bool() } {
                win::place(hwnd, to, area);
            }
        }
    }

    fn show_overlay(&mut self, screen: isize, picked: &[usize], below: Option<HWND>) {
        let Some(m) = self.monitor(screen).cloned() else { return };
        let (zones, accent, s) = (self.zones(&m), self.accent(), m.scale);
        let _ = self.canvas.paint(self.overlay, m.work, |p| {
            for (i, z) in zones.iter().enumerate() {
                let z = z.offset(-m.work.l, -m.work.t);
                let hot = picked.contains(&i);
                p.fill(z, 8.0 * s, if hot { alpha(accent, 0.55) } else { alpha(NAVY, 0.60) });
                p.stroke(z, 8.0 * s, 2.0 * s, if hot { alpha(accent, 1.0) } else { alpha(LINE, 0.8) });
                p.text(&(i + 1).to_string(), z, 44.0 * s, alpha(WHITE, 0.9));
            }
        });
        self.reveal_overlay(below);
    }

    fn reveal_overlay(&self, below: Option<HWND>) {
        let after = below.unwrap_or(HWND_TOPMOST);
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        let _ = unsafe { SetWindowPos(self.overlay, Some(after), 0, 0, 0, 0, flags) };
    }

    fn hide_overlay(&self) {
        let _ = unsafe { ShowWindow(self.overlay, SW_HIDE) };
    }

    // Editor

    fn edit(&mut self) {
        if let Some(e) = &self.editor {
            let _ = unsafe { SetForegroundWindow(e.hwnd) };
            return;
        }
        self.close_panel();
        if let Some(m) = self.screen_at(win::cursor()).cloned() {
            self.edit_on(m);
        }
    }

    fn edit_on(&mut self, m: Monitor) {
        let Ok(hwnd) = shell::editor_window(m.work) else { return };
        let editor = Editor::new(hwnd, m, self.layouts.clone(), self.config.zones.gap, self.accent());
        editor.paint(&mut self.canvas);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        self.editor = Some(editor);
    }

    fn editor_event(&mut self, f: impl FnOnce(&mut Editor) -> Outcome, press: bool, release: bool) {
        let Some(e) = &mut self.editor else { return };
        if press {
            unsafe { SetCapture(e.hwnd) };
        }
        if release {
            let _ = unsafe { ReleaseCapture() };
        }
        match f(e) {
            Outcome::Stay => e.paint(&mut self.canvas),
            Outcome::Cancel => self.close_editor(),
            Outcome::Save => {
                let id = e.monitor.id.clone();
                self.layouts = e.layouts.clone();
                self.layouts.screens.insert(id, e.index);
                self.close_editor();
                self.save_layouts();
                self.follow(None);
            }
        }
    }

    fn close_editor(&mut self) {
        if let Some(e) = self.editor.take() {
            let _ = unsafe { DestroyWindow(e.hwnd) };
        }
    }

    // Small tools

    fn pin(&mut self) {
        let hwnd = unsafe { GetForegroundWindow() };
        if !win::manageable(hwnd, &[]) {
            return;
        }
        let on = !win::is_topmost(hwnd);
        if !win::set_topmost(hwnd, on) {
            return;
        }
        self.pinned.retain(|h| *h != raw(hwnd) && win::alive(handle(*h)));
        if on {
            self.pinned.push(raw(hwnd));
        }
        let (area, accent) = (win::visible_rect(hwnd), self.accent());
        let s = self.screen_at(win::visible_rect(hwnd).center()).map_or(1.0, |m| m.scale);
        let label = if on { "On top" } else { "Not on top" };
        let _ = self.canvas.paint(self.overlay, area, |p| {
            let all = Rect::new(0, 0, area.w(), area.h());
            let (cx, cy) = all.center();
            let tag = Rect::new(cx - (70.0 * s) as i32, cy - (20.0 * s) as i32, cx + (70.0 * s) as i32, cy + (20.0 * s) as i32);
            p.stroke(all, 8.0 * s, 4.0 * s, alpha(if on { accent } else { LINE }, 1.0));
            p.fill(tag, 10.0 * s, alpha(NAVY, 0.95));
            p.text(label, tag, 16.0 * s, alpha(WHITE, 1.0));
        });
        self.reveal_overlay(None);
        self.timer(TIMER_FLASH, 700);
    }

    fn set_awake(&mut self, on: bool) {
        self.awake = on;
        let mut state = ES_CONTINUOUS;
        if on {
            state |= ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED;
        }
        unsafe { SetThreadExecutionState(state) };
    }

    fn menu(&mut self) -> bool {
        const EDIT: usize = 1;
        const AWAKE: usize = 2;
        const SETTINGS: usize = 3;
        const RELOAD: usize = 4;
        const QUIT: usize = 5;
        const SCREENS: usize = 6;
        const LAYOUT: usize = 100;
        let current = self.screen_at(win::cursor()).map(|m| self.layouts.index_for(&m.id));
        let mut items: Vec<(usize, String, bool)> =
            self.layouts.list.iter().enumerate().map(|(i, l)| (LAYOUT + i, l.name.clone(), Some(i) == current)).collect();
        items.extend([
            (0, String::new(), false),
            (SCREENS, "Screens and grids…".into(), false),
            (EDIT, "Edit layouts…".into(), false),
            (0, String::new(), false),
            (AWAKE, "Keep the PC awake".into(), self.awake),
            (0, String::new(), false),
            (SETTINGS, "Open settings folder".into(), false),
            (RELOAD, "Reload settings".into(), false),
            (QUIT, "Quit Splitsail".into(), false),
        ]);
        match shell::popup_menu(self.main, &items) {
            EDIT => self.edit(),
            SCREENS => self.screens_panel(),
            AWAKE => self.set_awake(!self.awake),
            SETTINGS => shell::open_folder(&self.dir),
            RELOAD => self.reload(),
            QUIT => return false,
            n if n >= LAYOUT => self.pick_layout(n - LAYOUT),
            _ => {}
        }
        true
    }
}
