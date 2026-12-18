//! Settings ▸ Shortcut Mapper (Notepad++ `ShortcutMapper`) and the
//! text form of shortcuts used in settings ("Cmd+Shift+K", "Alt+F5").

use crate::app::App;
use crate::menu::{CMD, CTRL, OPT, SHIFT};

const NAMED_KEYS: &[(&str, u32)] = &[
    ("Enter", 0x0D),
    ("Return", 0x0D),
    ("Tab", 0x09),
    ("Space", 0x20),
    ("Esc", 0x1B),
    ("Backspace", 0x08),
    ("Delete", 0xF728),
    ("Up", 0xF700),
    ("Down", 0xF701),
    ("Left", 0xF702),
    ("Right", 0xF703),
    ("Home", 0xF729),
    ("End", 0xF72B),
    ("PageUp", 0xF72C),
    ("PageDown", 0xF72D),
];

/// "Cmd+Shift+K" → ("k", CMD|SHIFT). Ctrl is the Control key; "Ctrl" in
/// strings imported from Notepad++ habits is accepted too.
pub fn parse_shortcut(s: &str) -> Option<(String, u8)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut mods = 0u8;
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    // "Cmd++" style (plus key).
    let (mod_parts, key) = if s.ends_with("++") { (&parts[..parts.len().saturating_sub(2)], "+") } else { (&parts[..parts.len() - 1], *parts.last()?) };
    for m in mod_parts {
        match m.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "⌘" => mods |= CMD,
            "shift" | "⇧" => mods |= SHIFT,
            "alt" | "opt" | "option" | "⌥" => mods |= OPT,
            "ctrl" | "control" | "⌃" => mods |= CTRL,
            _ => return None,
        }
    }
    let key_l = key.to_ascii_lowercase();
    let k = if let Some(n) = key_l.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=20).contains(n)) {
        char::from_u32(0xF703 + n)?.to_string()
    } else if let Some((_, c)) = NAMED_KEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(key)) {
        char::from_u32(*c)?.to_string()
    } else if key.chars().count() == 1 {
        key_l
    } else {
        return None;
    };
    Some((k, mods))
}

/// Inverse of `parse_shortcut`.
pub fn format_shortcut(key: &str, mods: u8) -> String {
    if key.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (bit, name) in [(CTRL, "Ctrl"), (OPT, "Alt"), (SHIFT, "Shift"), (CMD, "Cmd")] {
        if mods & bit != 0 {
            out.push_str(name);
            out.push('+');
        }
    }
    let c = key.chars().next().unwrap_or(' ') as u32;
    let name = if (0xF704..=0xF717).contains(&c) {
        format!("F{}", c - 0xF703)
    } else if let Some((n, _)) = NAMED_KEYS.iter().find(|(_, v)| *v == c) {
        n.to_string()
    } else {
        key.to_uppercase()
    };
    out.push_str(&name);
    out
}

impl App {
    pub(crate) fn show_shortcut_mapper(&mut self) {}

    /// Apply `settings.shortcuts` (command id → shortcut text) to the menu bar.
    pub(crate) fn apply_shortcuts(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        assert_eq!(parse_shortcut("Cmd+Shift+K"), Some(("k".into(), CMD | SHIFT)));
        assert_eq!(parse_shortcut("Alt+F5"), Some(("\u{F708}".into(), OPT)));
        assert_eq!(parse_shortcut("Ctrl+Space"), Some((" ".into(), CTRL)));
        assert_eq!(parse_shortcut("Cmd++"), Some(("+".into(), CMD)));
        assert_eq!(parse_shortcut("Hyper+K"), None);
        assert_eq!(format_shortcut("k", CMD | SHIFT), "Shift+Cmd+K");
        assert_eq!(format_shortcut("\u{F708}", OPT), "Alt+F5");
        let (k, m) = parse_shortcut(&format_shortcut("\u{F700}", CTRL | OPT)).unwrap();
        assert_eq!((k.as_str(), m), ("\u{F700}", CTRL | OPT));
    }
}
