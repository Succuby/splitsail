# Splitsail

Window tools for Windows 11 in one small program, written in Rust. Black and dark blue.

The idea comes from [Microsoft PowerToys](https://github.com/microsoft/PowerToys).
Splitsail is written from scratch and contains none of its code.

**Beta.** Works on the PC it was made on; not tried yet with several real screens.

## Install

Download `Splitsail.exe` from [Releases](https://github.com/Succuby/splitsail/releases) and run it.
There is nothing to install: it sits in the tray. To remove it, quit it there and delete the file and
`%APPDATA%\Splitsail`. It is not signed, so Windows may show a warning.

## What it does

**Screen splitting**
- Hold Shift while you drag a window: the zones show, and it fills the one you drop it on
- Drop it on the line between zones to fill both. Hold Ctrl to pick a longer row of zones
- Escape cancels. Drag a window out again and it gets its old size back
- Change the layout and the windows move along
- Each screen has its own layout

**Screens panel**
- A map of every connected screen with its resolution, zoom and refresh rate
- Equal grids in one click: 3, 5, 7, 9 or 15 zones, and 1, 2, 4, 6 or 8
- Knows how much room each screen really has. It suggests a grid for new screens and
  marks the ones whose zones would be too small
- One grid for all screens, or another on each
- Unplug a screen and plug it in again: it keeps its grid, and its windows go back

**Layout editor**
- Click a zone to split it, drag the lines, right-click to remove a zone
- Lines are pulled to halves, thirds and quarters
- Undo, rename, and as many layouts as you like

**Small tools**
- Keep a window on top of the others
- Keep the PC awake, from the tray menu

## Shortcuts

| Keys | |
|---|---|
| Ctrl+Alt+arrow | Move the window to the next zone, also across screens |
| Ctrl+Alt+Shift+arrow | Stretch it over the next zone |
| Win+Ctrl+Alt+1 to 9 | Switch layout |
| Win+Ctrl+Alt+S | Screens panel |
| Win+Ctrl+Alt+E | Layout editor |
| Win+Ctrl+T | Always on top, on or off |

All can be changed in `config.toml`. The tray menu opens its folder, `%APPDATA%\Splitsail`.

## Layouts are text

`layouts.toml` holds each layout as one line. The numbers are relative sizes:

    split = "cols(60, 40: rows(50, 50))"

is a wide zone on the left with two stacked on the right.

## Build

    .\build.ps1 -Test

makes `dist\splitsail.exe`. `crates/splitsail/examples/drag_check.rs` tests a running
Splitsail with the real mouse and keyboard.

- `crates/splitsail-core`: layouts, picking zones, settings. No Windows calls, so all of it is unit tested
- `crates/splitsail`: windows, drawing, input, tray

## Limits

- Windows does not let a normal program move windows that run as administrator.
  Run Splitsail as administrator for that
- Several screens and other zooms are tested only with pretend screens on one real one:
  `splitsail --pretend-screens 4` in a debug build. Not tried yet with real ones
- A program that refuses to be as small as its zone stays bigger, but is kept on its screen

## Compared with PowerToys

| PowerToys | Splitsail |
|---|---|
| FancyZones | Done. Not yet: reopen programs in their last zone, switch between windows in one zone |
| Always On Top | Done, without the lasting border |
| Awake | On and off. Not yet: timer |
| Color Picker, Screen Ruler, Text Extractor, Crop And Lock, ZoomIt | Next: these reuse the see-through overlay |
| Mouse Utilities, Alt Window Cycle, Grab And Move, Light Switch, Shortcut Guide, Quick Accent, Power Display | Later: small, each on its own |
| Command Palette / Run, Workspaces, Keyboard Manager, Advanced Paste, Peek | Later: large |
| PowerRename, Image Resizer, File Locksmith, New+, Hosts, Environment Variables, Registry Preview | Later: ordinary windows, a better fit for a file manager |
| File Explorer add-ons, Command Not Found, Mouse Without Borders | Not planned for now |

## License

Apache 2.0, see [LICENSE](LICENSE). Libraries inside: [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
