//! Settings ▸ Shortcut Mapper (Notepad++ `ShortcutMapper`) and the
//! text form of shortcuts used in settings ("Cmd+Shift+K", "Alt+F5").

use crate::app::App;
use crate::cmd::*;
use crate::dialogs::{self, Form};
use crate::menu::{CMD, CTRL, OPT, SHIFT};
use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::MainThreadOnly;
use objc2_app_kit::{NSControlTextDidChangeNotification, NSEventModifierFlags, NSMenu, NSMenuItem, NSPopUpButton, NSTextField};
use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter, NSString};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ptr::NonNull;
use std::rc::Rc;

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

// ---------------------------------------------------------------------------
// Key combinations (pure helpers)
// ---------------------------------------------------------------------------

/// A key equivalent: (key string as in `NSMenuItem.keyEquivalent`, CMD/SHIFT/OPT/CTRL bits).
pub type Combo = (String, u8);

/// Canonical form of a key combination for comparisons: lowercase key, an
/// uppercase letter meaning Shift (the AppKit key-equivalent convention).
pub fn normalize_combo(key: &str, mods: u8) -> Combo {
    let lower = key.to_lowercase();
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_uppercase() => (lower, mods | SHIFT),
        _ => (lower, mods),
    }
}

pub fn mods_from_flags(f: NSEventModifierFlags) -> u8 {
    let mut m = 0;
    if f.contains(NSEventModifierFlags::Command) {
        m |= CMD;
    }
    if f.contains(NSEventModifierFlags::Shift) {
        m |= SHIFT;
    }
    if f.contains(NSEventModifierFlags::Option) {
        m |= OPT;
    }
    if f.contains(NSEventModifierFlags::Control) {
        m |= CTRL;
    }
    m
}

/// Notepad++ `Shortcut::isValid`-like check: everything but function keys
/// needs Cmd, Ctrl or Alt (a bare letter would make the key untypable).
pub fn validate_combo(c: &Combo) -> Result<(), &'static str> {
    let Some(ch) = c.0.chars().next() else {
        return Err("No key given.");
    };
    let fkey = (0xF704..=0xF717).contains(&(ch as u32));
    if c.1 & (CMD | CTRL | OPT) == 0 && !fkey {
        return Err("A shortcut needs Cmd, Ctrl or Alt (function keys F1–F20 excepted).");
    }
    Ok(())
}

/// Indices of `combos` (except `skip`) that use the same key combination
/// as `combo` (ShortcutMapper::findKeyConflicts).
pub fn find_conflicts(combos: &[Option<Combo>], skip: usize, combo: &Combo) -> Vec<usize> {
    let want = normalize_combo(&combo.0, combo.1);
    combos
        .iter()
        .enumerate()
        .filter(|(i, c)| *i != skip && c.as_ref().is_some_and(|c| normalize_combo(&c.0, c.1) == want))
        .map(|(i, _)| i)
        .collect()
}

fn combo_text(c: &Option<Combo>) -> String {
    c.as_ref().map(|(k, m)| format_shortcut(k, *m)).unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Menu bar key equivalents
// ---------------------------------------------------------------------------

thread_local! {
    /// Original key equivalent of every menu item seen by `apply_to_menu`,
    /// keyed by item address (the weak reference guards against reuse).
    static ORIGINAL_KEYS: RefCell<HashMap<usize, (Weak<NSMenuItem>, Option<Combo>)>> = RefCell::new(HashMap::new());
}

/// The item's current key equivalent.
fn item_combo(item: &NSMenuItem) -> Option<Combo> {
    let k = item.keyEquivalent().to_string();
    if k.is_empty() {
        return None;
    }
    Some(normalize_combo(&k, mods_from_flags(item.keyEquivalentModifierMask())))
}

fn set_item_combo(item: &NSMenuItem, c: Option<&Combo>) {
    match c {
        Some((k, m)) => {
            item.setKeyEquivalent(&NSString::from_str(k));
            item.setKeyEquivalentModifierMask(crate::menu::flags(crate::menu::Mods(*m)));
        }
        None => item.setKeyEquivalent(&NSString::from_str("")),
    }
}

/// The item's built-in key equivalent (remembered the first time it is seen).
pub(crate) fn default_combo(item: &NSMenuItem) -> Option<Combo> {
    let key = item as *const NSMenuItem as usize;
    ORIGINAL_KEYS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some((w, c)) = m.get(&key) {
            if w.load().is_some_and(|r| std::ptr::eq(&*r, item)) {
                return c.clone();
            }
        }
        let c = item_combo(item);
        m.insert(key, (Weak::new(item), c.clone()));
        c
    })
}

/// Key of `settings.shortcuts` for a menu item: its command id (tag), or for
/// standard responder-chain items (Undo, Cut, …) minus the Notepad++ id.
pub(crate) fn item_command_key(item: &NSMenuItem) -> Option<isize> {
    let tag = item.tag();
    if tag != 0 {
        return Some(tag);
    }
    let action = item.action()?;
    let name = action.name().to_str().ok()?;
    crate::localization::SEL_TO_NPP.iter().find(|(s, _)| *s == name).map(|(_, n)| -(*n as isize))
}

/// Apply `overrides` (command key → shortcut text, "" = none) to `menu` and
/// its submenus; items without an override get their original key back.
pub(crate) fn apply_to_menu(menu: &NSMenu, overrides: &BTreeMap<isize, String>) {
    for i in 0..menu.numberOfItems() {
        let Some(item) = menu.itemAtIndex(i) else { continue };
        if item.isSeparatorItem() {
            continue;
        }
        if let Some(sub) = item.submenu() {
            apply_to_menu(&sub, overrides);
            continue;
        }
        let Some(k) = item_command_key(&item) else { continue };
        let default = default_combo(&item);
        let want = match overrides.get(&k) {
            Some(s) if s.trim().is_empty() => None,
            Some(s) => parse_shortcut(s).or(default),
            None => default,
        };
        if item_combo(&item) != want {
            set_item_combo(&item, want.as_ref());
        }
    }
}

/// Families rebuilt from other settings (recent files, open documents,
/// saved macros / run commands, UDLs): not listed under "Main menu".
fn is_dynamic_family(tag: isize) -> bool {
    (RECENT_BASE..RECENT_BASE + 1000).contains(&tag)
        || (TAB_BASE..TAB_BASE + 1000).contains(&tag)
        || (MACRO_SAVED_BASE..MACRO_SAVED_BASE + 100).contains(&tag)
        || (RUN_SAVED_BASE..RUN_SAVED_BASE + 100).contains(&tag)
        || (LANG_UDL_BASE..LANG_UDL_BASE + 1000).contains(&tag)
}

// ---------------------------------------------------------------------------
// Shortcut Mapper dialog
// ---------------------------------------------------------------------------

const CATEGORIES: [&str; 4] = ["Main menu", "Macros", "Run commands", "Plugin commands"];
const CAT_MAIN: usize = 0;
const CAT_MACRO: usize = 1;
const CAT_RUN: usize = 2;
const CAT_PLUGIN: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// Main menu or plugin item: key of `settings.shortcuts`.
    Cmd(isize),
    Macro(usize),
    Run(usize),
    /// Not editable (e.g. Quit, Hide); only used for conflict detection.
    Fixed,
}

#[derive(Clone, Debug)]
struct Entry {
    cat: usize,
    target: Target,
    path: String,
    default: Option<Combo>,
    current: Option<Combo>,
}

impl Entry {
    fn title(&self) -> String {
        match &self.current {
            Some(c) => format!("{}    [{}]", self.path, format_shortcut(&c.0, c.1)),
            None => self.path.clone(),
        }
    }
}

fn collect_menu_entries(menu: &NSMenu, path: &str, out: &mut Vec<Entry>) {
    for i in 0..menu.numberOfItems() {
        let Some(item) = menu.itemAtIndex(i) else { continue };
        if item.isSeparatorItem() {
            continue;
        }
        let title = item.title().to_string();
        let full = if path.is_empty() { title } else { format!("{path} ▸ {title}") };
        if let Some(sub) = item.submenu() {
            collect_menu_entries(&sub, &full, out);
            continue;
        }
        match item_command_key(&item) {
            Some(k) if is_dynamic_family(k) => {}
            Some(k) => {
                let cat = if (PLUGIN_BASE..PLUGIN_END).contains(&k) { CAT_PLUGIN } else { CAT_MAIN };
                out.push(Entry { cat, target: Target::Cmd(k), path: full, default: default_combo(&item), current: item_combo(&item) });
            }
            None => {
                if let Some(c) = item_combo(&item) {
                    out.push(Entry { cat: usize::MAX, target: Target::Fixed, path: full, default: Some(c.clone()), current: Some(c) });
                }
            }
        }
    }
}

/// "Main menu  |  Edit ▸ Copy  ( Cmd+C )" lines for the items other than
/// `idx` that use `combo`.
fn conflict_lines(entries: &[Entry], idx: usize, combo: &Combo) -> Vec<String> {
    let combos: Vec<Option<Combo>> = entries.iter().map(|e| e.current.clone()).collect();
    find_conflicts(&combos, idx, combo)
        .into_iter()
        .map(|i| {
            let e = &entries[i];
            let cat = CATEGORIES.get(e.cat).copied().unwrap_or("System");
            format!("{cat}  |  {}  ( {} )", e.path, combo_text(&e.current))
        })
        .collect()
}

/// Controls of one run of the mapper dialog (shared with its callbacks,
/// which must not touch the App: it is borrowed while the dialog runs).
struct MapperUi {
    cat: Retained<NSPopUpButton>,
    cmd: Retained<NSPopUpButton>,
    filter: Retained<NSTextField>,
    shortcut: Retained<NSTextField>,
    info: Retained<NSTextField>,
    entries: Rc<RefCell<Vec<Entry>>>,
    visible: RefCell<Vec<usize>>,
    mtm: MainThreadMarker,
}

impl MapperUi {
    fn selected(&self) -> Option<usize> {
        let i = self.cmd.indexOfSelectedItem();
        if i < 0 {
            return None;
        }
        self.visible.borrow().get(i as usize).copied()
    }

    /// Refill the command list for the category and filter; keep `keep`
    /// selected when it is still listed.
    fn populate(&self, keep: Option<usize>) {
        let cat = self.cat.indexOfSelectedItem().max(0) as usize;
        let filter = self.filter.stringValue().to_string().to_lowercase();
        let entries = self.entries.borrow();
        let vis: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.cat == cat)
            .filter(|(_, e)| filter.is_empty() || e.path.to_lowercase().contains(&filter) || combo_text(&e.current).to_lowercase().contains(&filter))
            .map(|(i, _)| i)
            .collect();
        self.cmd.removeAllItems();
        if let Some(menu) = self.cmd.menu() {
            // Added through the menu: NSPopUpButton.addItemWithTitle drops duplicates.
            for &i in &vis {
                let it = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(self.mtm), &NSString::from_str(&entries[i].title()), None, &NSString::from_str(""))
                };
                menu.addItem(&it);
            }
        }
        if let Some(pos) = keep.and_then(|k| vis.iter().position(|&i| i == k)) {
            self.cmd.selectItemAtIndex(pos as isize);
        } else if !vis.is_empty() {
            self.cmd.selectItemAtIndex(0);
        }
        drop(entries);
        *self.visible.borrow_mut() = vis;
        self.show_detail();
    }

    /// Shortcut field and conflict info for the selected command.
    fn show_detail(&self) {
        let entries = self.entries.borrow();
        let (text, info) = match self.selected() {
            Some(i) => {
                let e = &entries[i];
                let info = match &e.current {
                    None => String::new(),
                    Some(c) => {
                        let lines = conflict_lines(&entries, i, c);
                        if lines.is_empty() {
                            "No shortcut conflicts for this item.".to_string()
                        } else {
                            format!("Conflict: {}", lines.join(";  "))
                        }
                    }
                };
                (combo_text(&e.current), info)
            }
            None => (String::new(), "No command matches the filter.".to_string()),
        };
        self.shortcut.setStringValue(&NSString::from_str(&text));
        self.info.setStringValue(&NSString::from_str(&info));
    }
}

impl App {
    /// Settings ▸ Shortcut Mapper (Notepad++ `ShortcutMapper`).
    pub(crate) fn show_shortcut_mapper(&mut self) {
        let mtm = self.mtm;
        self.apply_shortcuts();
        let mut list = Vec::new();
        collect_menu_entries(&self.menus.bar, "", &mut list);
        for (i, m) in self.settings.macros.iter().enumerate() {
            let c = parse_shortcut(&m.shortcut);
            list.push(Entry { cat: CAT_MACRO, target: Target::Macro(i), path: m.name.clone(), default: None, current: c });
        }
        for (i, r) in self.settings.run_commands.iter().enumerate() {
            let c = parse_shortcut(&r.shortcut);
            list.push(Entry { cat: CAT_RUN, target: Target::Run(i), path: r.name.clone(), default: None, current: c });
        }
        let entries = Rc::new(RefCell::new(list));
        let mut cat = CAT_MAIN;
        let mut filter = String::new();
        let mut keep: Option<usize> = None;
        loop {
            let mut f = Form::new(
                mtm,
                "Shortcut Mapper",
                "Choose a command, type its new shortcut (e.g. Cmd+Shift+K, Alt+F5, Ctrl+Space) and click Modify.",
                640.0,
            );
            let cats: Vec<String> = CATEGORIES.iter().map(|s| s.to_string()).collect();
            let cat_i = f.popup("Category:", &cats, cat);
            let filter_i = f.field("Filter:", &filter, 530.0);
            let cmd_i = f.popup("Command:", &[], 0);
            let sc_i = f.field("Shortcut:", "", 220.0);
            let info_i = f.field("", "", 640.0);
            let ui = Rc::new(MapperUi {
                cat: f.popup_ref(cat_i),
                cmd: f.popup_ref(cmd_i),
                filter: f.field_ref(filter_i),
                shortcut: f.field_ref(sc_i),
                info: f.field_ref(info_i),
                entries: entries.clone(),
                visible: RefCell::new(Vec::new()),
                mtm,
            });
            ui.info.setEditable(false);
            ui.info.setSelectable(true);
            ui.info.setBordered(false);
            ui.info.setDrawsBackground(false);
            ui.populate(keep);
            {
                let ui = ui.clone();
                f.on_change(cat_i, move || ui.populate(None));
            }
            {
                let ui = ui.clone();
                f.on_change(cmd_i, move || ui.show_detail());
            }
            // Live filtering as the user types.
            let center = NSNotificationCenter::defaultCenter();
            let block = {
                let ui = ui.clone();
                RcBlock::new(move |_n: NonNull<NSNotification>| {
                    let sel = ui.selected();
                    ui.populate(sel);
                })
            };
            let observer = unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(NSControlTextDidChangeNotification), Some(&ui.filter), None, &block)
            };
            let button = f.run(&["Modify", "Clear", "Reset to Default", "Close"]);
            unsafe { center.removeObserver(AsRef::<objc2::runtime::AnyObject>::as_ref(&*observer)) };
            cat = ui.cat.indexOfSelectedItem().max(0) as usize;
            filter = ui.filter.stringValue().to_string();
            let sel = ui.selected();
            let text = ui.shortcut.stringValue().to_string();
            keep = sel;
            let Some(i) = sel else {
                if button >= 3 {
                    break;
                }
                continue;
            };
            match button {
                0 => self.mapper_modify(&entries, i, &text),
                1 => self.mapper_set(&entries, i, None),
                2 => {
                    let d = entries.borrow()[i].default.clone();
                    self.mapper_set(&entries, i, d);
                }
                _ => break,
            }
        }
    }

    fn mapper_modify(&mut self, entries: &Rc<RefCell<Vec<Entry>>>, i: usize, text: &str) {
        let mtm = self.mtm;
        if text.trim().is_empty() {
            self.mapper_set(entries, i, None);
            return;
        }
        let Some(combo) = parse_shortcut(text) else {
            dialogs::alert(
                mtm,
                "Invalid shortcut",
                &format!("\"{}\" is not a valid shortcut.\nUse modifiers Cmd, Ctrl, Alt, Shift and a key, e.g. Cmd+Shift+K, Alt+F5, Ctrl+Space, Cmd+Up.", text.trim()),
                &["OK"],
                true,
            );
            return;
        };
        if let Err(msg) = validate_combo(&combo) {
            dialogs::alert(mtm, "Invalid shortcut", msg, &["OK"], true);
            return;
        }
        let lines = conflict_lines(&entries.borrow(), i, &combo);
        if !lines.is_empty() {
            let r = dialogs::alert(
                mtm,
                "CONFLICT FOUND!",
                &format!("{} is already used by:\n\n{}\n\nAssign it anyway?", format_shortcut(&combo.0, combo.1), lines.join("\n")),
                &["Assign Anyway", "Cancel"],
                true,
            );
            if r != 0 {
                return;
            }
        }
        self.mapper_set(entries, i, Some(combo));
    }

    /// Store a new shortcut for entry `i`, save the settings and re-apply.
    fn mapper_set(&mut self, entries: &Rc<RefCell<Vec<Entry>>>, i: usize, combo: Option<Combo>) {
        let e = entries.borrow()[i].clone();
        let text = combo_text(&combo);
        match e.target {
            Target::Cmd(id) => {
                if combo == e.default {
                    self.settings.shortcuts.remove(&id);
                } else {
                    self.settings.shortcuts.insert(id, text);
                }
            }
            Target::Macro(n) => {
                if let Some(m) = self.settings.macros.get_mut(n) {
                    m.shortcut = text;
                }
            }
            Target::Run(n) => {
                if let Some(r) = self.settings.run_commands.get_mut(n) {
                    r.shortcut = text;
                }
            }
            Target::Fixed => return,
        }
        entries.borrow_mut()[i].current = combo;
        let _ = self.settings.save();
        let run = self.menus.run.clone();
        self.fill_run_menu(&run);
        let mac = self.menus.macros.clone();
        self.fill_macro_menu(&mac);
        self.apply_shortcuts();
    }

    /// Apply `settings.shortcuts` (command id → shortcut text) to the menu bar.
    pub(crate) fn apply_shortcuts(&mut self) {
        ORIGINAL_KEYS.with(|m| m.borrow_mut().retain(|_, (w, _)| w.load().is_some()));
        apply_to_menu(&self.menus.bar, &self.settings.shortcuts);
    }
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

    #[test]
    fn normalize_and_validate() {
        assert_eq!(normalize_combo("S", CMD), ("s".to_string(), CMD | SHIFT));
        assert_eq!(normalize_combo("s", CMD | SHIFT), ("s".to_string(), CMD | SHIFT));
        assert_eq!(normalize_combo("\u{F705}", 0), ("\u{F705}".to_string(), 0));
        assert!(validate_combo(&("k".into(), CMD)).is_ok());
        assert!(validate_combo(&("\u{F708}".into(), 0)).is_ok(), "bare F5 allowed");
        assert!(validate_combo(&("k".into(), SHIFT)).is_err(), "Shift+K alone is typing");
        assert!(validate_combo(&("".into(), CMD)).is_err());
    }

    #[test]
    fn conflicts() {
        let combos = vec![
            Some(("s".to_string(), CMD)),
            Some(("S".to_string(), CMD)), // = Cmd+Shift+S
            None,
            Some(("s".to_string(), CMD | SHIFT)),
            Some(("s".to_string(), CMD)),
        ];
        assert_eq!(find_conflicts(&combos, 0, &("s".into(), CMD)), vec![4]);
        assert_eq!(find_conflicts(&combos, 1, &("s".into(), CMD | SHIFT)), vec![3]);
        assert_eq!(find_conflicts(&combos, 9, &("S".into(), CMD)), vec![1, 3]);
        assert!(find_conflicts(&combos, 0, &("k".into(), CMD)).is_empty());
        // Entries without a shortcut never conflict.
        let entries = vec![
            Entry { cat: CAT_MAIN, target: Target::Cmd(1), path: "File ▸ Save".into(), default: None, current: Some(("s".into(), CMD)) },
            Entry { cat: CAT_MACRO, target: Target::Macro(0), path: "m".into(), default: None, current: None },
            Entry { cat: CAT_RUN, target: Target::Run(0), path: "Run it".into(), default: None, current: Some(("s".into(), CMD)) },
        ];
        assert_eq!(conflict_lines(&entries, 0, &("s".into(), CMD)), vec!["Run commands  |  Run it  ( Cmd+S )".to_string()]);
    }
}
