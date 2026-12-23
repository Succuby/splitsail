//! Shortcuts written as text, such as `win+ctrl+t`.

pub const ALT: u32 = 1;
pub const CTRL: u32 = 2;
pub const SHIFT: u32 = 4;
pub const WIN: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub mods: u32,
    pub key: u32,
}

fn modifier(s: &str) -> Option<u32> {
    Some(match s {
        "alt" => ALT,
        "ctrl" => CTRL,
        "shift" => SHIFT,
        "win" => WIN,
        _ => return None,
    })
}

fn key(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = s.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    Some(match s {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" => 0x0D,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2D,
        "delete" => 0x2E,
        _ => return None,
    })
}

/// Modifiers alone, for settings that add their own keys (arrows, digits).
pub fn parse_mods(text: &str) -> Result<u32, String> {
    let text = text.to_ascii_lowercase();
    text.split('+').try_fold(0, |all, p| {
        modifier(p.trim()).map(|m| all | m).ok_or_else(|| format!("\"{}\" is not alt, ctrl, shift or win", p.trim()))
    })
}

pub fn parse(text: &str) -> Result<Hotkey, String> {
    let (mods, last) = text.rsplit_once('+').ok_or_else(|| format!("\"{text}\" needs a modifier such as ctrl"))?;
    let last = last.trim().to_ascii_lowercase();
    let key = key(&last).ok_or_else(|| format!("\"{last}\" is not a key Splitsail knows"))?;
    Ok(Hotkey { mods: parse_mods(mods)?, key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(parse("Win+Ctrl+T"), Ok(Hotkey { mods: WIN | CTRL, key: 0x54 }));
        assert_eq!(parse("alt + f12"), Ok(Hotkey { mods: ALT, key: 0x7B }));
        assert_eq!(parse_mods("ctrl+alt"), Ok(CTRL | ALT));
        for bad in ["t", "ctrl+", "hyper+t", "ctrl+f25", "ctrl+é", ""] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
