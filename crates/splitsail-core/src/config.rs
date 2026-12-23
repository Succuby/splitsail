//! Two files: `config.toml` belongs to the user and Splitsail never rewrites it;
//! `layouts.toml` is written by the layout editor.

use crate::layout::Node;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io, path::Path};

pub const DEFAULT_CONFIG: &str = r##"# Splitsail settings. After a change, choose "Reload settings" in the tray menu.

[zones]
# true: hold Shift while dragging a window to see the zones.
# false: zones always show, and Shift hides them.
hold_shift = true
# Pixels around and between zones.
gap = 8
# How close to the line between two zones the mouse must be to pick both.
reach = 24
# Give a window its old size back when you drag it out of a zone.
restore_size = true
# Move snapped windows along when the layout changes.
follow_layout = true
# Programs to leave alone, for example ["game.exe"].
exclude = []
# Highlight colour.
accent = "#2f6bff"

[keys]
# With the arrow keys: move the window to the next zone.
move_window = "ctrl+alt"
# With the arrow keys: stretch the window over the next zone too.
extend_window = "ctrl+alt+shift"
# With 1 to 9: switch layout on the screen under the mouse.
pick_layout = "win+ctrl+alt"
edit_layouts = "win+ctrl+alt+e"
# All screens: their size and zoom, and ready-made grids.
screens = "win+ctrl+alt+s"
always_on_top = "win+ctrl+t"
"##;

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub zones: Zones,
    pub keys: Keys,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Zones {
    pub hold_shift: bool,
    pub gap: i32,
    pub reach: i32,
    pub restore_size: bool,
    pub follow_layout: bool,
    pub exclude: Vec<String>,
    pub accent: String,
}

impl Default for Zones {
    fn default() -> Self {
        Self {
            hold_shift: true,
            gap: 8,
            reach: 24,
            restore_size: true,
            follow_layout: true,
            exclude: Vec::new(),
            accent: "#2f6bff".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Keys {
    pub move_window: String,
    pub extend_window: String,
    pub pick_layout: String,
    pub edit_layouts: String,
    pub screens: String,
    pub always_on_top: String,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            move_window: "ctrl+alt".into(),
            extend_window: "ctrl+alt+shift".into(),
            pick_layout: "win+ctrl+alt".into(),
            edit_layouts: "win+ctrl+alt+e".into(),
            screens: "win+ctrl+alt+s".into(),
            always_on_top: "win+ctrl+t".into(),
        }
    }
}

pub fn parse_color(s: &str) -> Option<[f32; 3]> {
    let n = s.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok())?;
    Some([16, 8, 0].map(|shift| ((n >> shift) & 255) as f32 / 255.0))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub name: String,
    pub tree: Node,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layouts {
    pub list: Vec<Layout>,
    /// Screen id to layout number.
    pub screens: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize)]
struct LayoutsFile {
    #[serde(default)]
    screens: BTreeMap<String, usize>,
    #[serde(default, rename = "layout")]
    layouts: Vec<LayoutEntry>,
}

#[derive(Serialize, Deserialize)]
struct LayoutEntry {
    name: String,
    split: String,
}

impl Default for Layouts {
    fn default() -> Self {
        let list = [
            ("Halves", "cols(50, 50)"),
            ("Main and stack", "cols(60, 40: rows(50, 50))"),
            ("Thirds", "cols(1, 1, 1)"),
            ("Focus", "cols(25, 50, 25)"),
            ("Quarters", "cols(50: rows(50, 50), 50: rows(50, 50))"),
        ];
        let list = list.map(|(n, t)| Layout { name: n.into(), tree: Node::parse(t).expect("built-in layout") });
        Self { list: list.into(), screens: BTreeMap::new() }
    }
}

impl Layouts {
    pub fn index_for(&self, screen: &str) -> usize {
        self.screens.get(screen).copied().filter(|&i| i < self.list.len()).unwrap_or(0)
    }

    /// The number of the layout with these zones. Adds it if there is none.
    pub fn find_or_add(&mut self, name: String, tree: Node) -> usize {
        // As text, so a layout read back from the file still counts as the same.
        let text = tree.to_string();
        self.list.iter().position(|l| l.tree.to_string() == text).unwrap_or_else(|| {
            self.list.push(Layout { name, tree });
            self.list.len() - 1
        })
    }

    /// Deletes a layout and keeps the other screens on the one they had.
    pub fn delete(&mut self, index: usize) -> bool {
        if self.list.len() < 2 || index >= self.list.len() {
            return false;
        }
        self.list.remove(index);
        self.screens.retain(|_, i| *i != index);
        self.screens.values_mut().filter(|i| **i > index).for_each(|i| *i -= 1);
        true
    }

    pub fn from_toml(text: &str) -> Result<Self, String> {
        let file: LayoutsFile = toml::from_str(text).map_err(|e| e.to_string())?;
        let list = file
            .layouts
            .into_iter()
            .map(|l| Ok(Layout { tree: Node::parse(&l.split).map_err(|e| format!("layout \"{}\": {e}", l.name))?, name: l.name }))
            .collect::<Result<Vec<_>, String>>()?;
        if list.is_empty() {
            return Ok(Self::default());
        }
        Ok(Self { list, screens: file.screens })
    }

    pub fn to_toml(&self) -> String {
        let layouts = self.list.iter().map(|l| LayoutEntry { name: l.name.clone(), split: l.tree.to_string() }).collect();
        toml::to_string(&LayoutsFile { screens: self.screens.clone(), layouts }).expect("layouts are plain data")
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Writes beside the file first, so a crash cannot leave half a file.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let temp = path.with_extension("toml.new");
        fs::write(&temp, self.to_toml())?;
        fs::rename(temp, path)
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::write(path, DEFAULT_CONFIG).map_err(|e| e.to_string())?;
                DEFAULT_CONFIG.into()
            }
            Err(e) => return Err(e.to_string()),
        };
        let mut c: Config = toml::from_str(&text).map_err(|e| e.to_string())?;
        c.zones.gap = c.zones.gap.clamp(0, 100);
        c.zones.reach = c.zones.reach.clamp(0, 200);
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_defaults_match_the_built_in_ones() {
        assert_eq!(toml::from_str::<Config>(DEFAULT_CONFIG).unwrap(), Config::default());
        assert_eq!(toml::from_str::<Config>("").unwrap(), Config::default());
        assert!(toml::from_str::<Config>("[zones]\ngpa = 3").is_err());
    }

    #[test]
    fn layouts_round_trip() {
        let mut l = Layouts::default();
        l.screens.insert(r"\\?\DISPLAY#X".into(), 2);
        let back = Layouts::from_toml(&l.to_toml()).unwrap();
        assert_eq!(back.to_toml(), l.to_toml());
        assert_eq!(back.index_for(r"\\?\DISPLAY#X"), 2);
        assert_eq!(back.index_for("other"), 0);
    }

    #[test]
    fn deleting_keeps_other_screens_in_place() {
        let mut l = Layouts { screens: [("a".into(), 1), ("b".into(), 3)].into(), ..Default::default() };
        assert!(l.delete(1));
        assert_eq!((l.index_for("a"), l.index_for("b")), (0, 2));
    }

    #[test]
    fn presets_are_added_once() {
        let mut l = Layouts::default();
        let thirds = Node::parse("cols(1, 1, 1)").unwrap();
        assert_eq!(l.find_or_add("x".into(), thirds), 2);
        let nine = Node::parse("rows(1: cols(1, 1, 1), 1: cols(1, 1, 1), 1: cols(1, 1, 1))").unwrap();
        let n = l.find_or_add("Nine".into(), nine.clone());
        let mut l = Layouts::from_toml(&l.to_toml()).unwrap();
        assert_eq!(l.find_or_add("Nine".into(), nine), n);
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#ff0000"), Some([1.0, 0.0, 0.0]));
        assert_eq!(parse_color("red"), None);
        assert_eq!(parse_color("#ééé"), None);
    }
}
