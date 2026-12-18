//! Editor right-click menu built from contextMenu.xml (Notepad++
//! `ContextMenu` + `NppParameters::getContextMenuFromXmlTree`).
//!
//! The file is re-read on every right-click (it is tiny), so edits made via
//! Settings ▸ Edit Popup ContextMenu apply without a restart. Items are
//! `<Item>` elements of `<NotepadPlus><ScintillaContextMenu>`:
//! * `id="N"`: a Notepad++ command id (menuCmdID.h), mapped to ours through
//!   `localization::CMD_TO_NPP` / `SEL_TO_NPP`; `id="0"` is a separator;
//! * `MenuEntryName` + `MenuItemName`: the first main-menu item with that
//!   (English) title below that top-level menu;
//! * `PluginEntryName` + `PluginCommandItemName` (a Notepad++ plugin
//!   command): ignored, Rusty Notepad has no plugins;
//! * `FolderName` (+ optional `TranslateID`) groups consecutive items in a
//!   submenu, `ItemNameAs` renames the item.
//!
//! Unresolvable items are skipped, like in Notepad++.

use crate::app::{with_app, App};
use crate::cmd::*;
use crate::scintilla_consts::*;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadOnly};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSScrollView, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSString};
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::NonNull;

/// Notepad++'s default contextMenu.xml (`CONTEXTMENU_XML_CONTENT`).
pub const DEFAULT_XML: &str = include_str!("../resources/contextMenu.xml");

/// The user's contextMenu.xml (created from the built-in one on first use).
pub fn user_file() -> PathBuf {
    crate::config::config_dir().join("contextMenu.xml")
}

/// `user_file()`, written from the built-in default if it doesn't exist yet.
pub fn ensure_user_file() -> PathBuf {
    let p = user_file();
    if !p.exists() {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&p, DEFAULT_XML);
    }
    p
}

/// FNV-1a hashes of the built-in contextMenu.xml of earlier versions. A
/// user file that still matches one of them was never edited, so it is
/// replaced by the current default (which gains new commands).
const OLD_DEFAULT_HASHES: &[u64] = &[0xd1b8_8447_1272_ac12, 0x1420_7eac_80d9_60a8, 0xcc05_3c22_0a1b_f705, 0x25a5_f4da_3120_123d];

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// At launch: bring an untouched copy of an older default up to date.
/// Edited files are left alone.
pub fn upgrade_user_file() {
    let p = user_file();
    if let Ok(bytes) = std::fs::read(&p) {
        if OLD_DEFAULT_HASHES.contains(&fnv1a(&bytes)) {
            let _ = std::fs::write(&p, DEFAULT_XML);
        }
    }
}

// ---------------------------------------------------------------------------
// contextMenu.xml parsing (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Notepad++ command id (0 = separator).
    Id(u32),
    Menu { entry: String, item: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CmItem {
    pub source: Source,
    pub folder: String,
    pub translate_id: String,
    pub name_as: String,
}

/// Items of `<ScintillaContextMenu>`; None if the XML can't be parsed or is
/// not a Notepad++ file.
pub fn parse(xml: &str) -> Option<Vec<CmItem>> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(xml, opts).ok()?;
    let root = doc.root_element();
    if !root.has_tag_name("NotepadPlus") {
        return None;
    }
    let mut out = Vec::new();
    let Some(cm) = root.children().find(|n| n.has_tag_name("ScintillaContextMenu")) else {
        return Some(out);
    };
    for n in cm.children().filter(|n| n.is_element() && n.has_tag_name("Item")) {
        let attr = |a: &str| n.attribute(a).unwrap_or("").to_string();
        let id = n.attribute("id").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(-1);
        let source = if id >= 0 {
            Source::Id(id as u32)
        } else {
            let (entry, item) = (attr("MenuEntryName"), attr("MenuItemName"));
            if !entry.is_empty() && !item.is_empty() {
                Source::Menu { entry, item }
            } else {
                continue;
            }
        };
        out.push(CmItem { source, folder: attr("FolderName"), translate_id: attr("TranslateID"), name_as: attr("ItemNameAs") });
    }
    Some(out)
}

/// `purgeMenuItemString` + case folding: drop a `\t…` shortcut part and `&`
/// accelerators, a trailing "…"/"...", and compare case-insensitively.
pub fn normalize_title(s: &str) -> String {
    let s = s.split('\t').next().unwrap_or("");
    let s = crate::localization::strip_accelerators(s);
    let s = s.trim();
    let s = s.strip_suffix('…').or_else(|| s.strip_suffix("...")).unwrap_or(s);
    s.trim().to_lowercase()
}

/// What a Notepad++ command id maps to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mapped {
    /// One of our command ids (menu item tag).
    Cmd(isize),
    /// A standard responder-chain action, by selector name ("cut:").
    Sel(&'static str),
}

/// Notepad++ ids that `CMD_TO_NPP` doesn't cover but the default
/// contextMenu.xml uses (Search ▸ Style One Token ▸ Using Nth Style).
const EXTRA_NPP: &[(isize, u32)] = &[
    (SEARCH_MARK_ONE_BASE + 1, 43062), // IDM_SEARCH_MARKONEEXT1
    (SEARCH_MARK_ONE_BASE + 2, 43063), // IDM_SEARCH_MARKONEEXT2
    (SEARCH_MARK_ONE_BASE + 3, 43064), // IDM_SEARCH_MARKONEEXT3
    (SEARCH_MARK_ONE_BASE + 4, 43065), // IDM_SEARCH_MARKONEEXT4
    (SEARCH_MARK_ONE_BASE + 5, 43066), // IDM_SEARCH_MARKONEEXT5
];

/// Notepad++ command id → our command (reverse `CMD_TO_NPP` / `SEL_TO_NPP`).
pub fn map_npp_id(id: u32) -> Option<Mapped> {
    if let Some((ours, _)) = crate::localization::CMD_TO_NPP.iter().chain(EXTRA_NPP).find(|(_, n)| *n == id) {
        return Some(Mapped::Cmd(*ours));
    }
    crate::localization::SEL_TO_NPP.iter().find(|(_, n)| *n == id).map(|(s, _)| Mapped::Sel(s))
}

/// A node of the popup menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Node<A> {
    Sep,
    Item { title: String, action: A },
    Folder { title: String, items: Vec<Node<A>> },
}

/// `ContextMenu::create`: resolved items (folder, None = separator) to a
/// menu tree. Consecutive items with the same folder name share a submenu;
/// top-level separators are dropped at either end and when doubled.
pub fn layout<A: Clone>(items: &[(String, Option<(String, A)>)]) -> Vec<Node<A>> {
    let mut out: Vec<Node<A>> = Vec::new();
    let mut folder: Option<(String, usize)> = None;
    let mut last_is_sep = false;
    let len = items.len();
    for (i, (fname, it)) in items.iter().enumerate() {
        if fname.is_empty() {
            folder = None;
        } else if folder.as_ref().is_none_or(|(n, _)| n != fname) {
            out.push(Node::Folder { title: fname.clone(), items: Vec::new() });
            folder = Some((fname.clone(), out.len() - 1));
        }
        let node = match it {
            None => Node::Sep,
            Some((title, a)) => Node::Item { title: title.clone(), action: a.clone() },
        };
        if let Some((_, fi)) = &folder {
            if let Node::Folder { items, .. } = &mut out[*fi] {
                items.push(node);
            }
            last_is_sep = false;
        } else if it.is_none() && (i == 0 || i == len - 1) {
            last_is_sep = true;
        } else if it.is_some() {
            out.push(node);
            last_is_sep = false;
        } else if !last_is_sep {
            out.push(node);
            last_is_sep = true;
        }
    }
    // A trailing separator can remain when the last items were folders.
    while matches!(out.last(), Some(Node::Sep)) {
        out.pop();
    }
    out
}

// ---------------------------------------------------------------------------
// Resolving against the menu bar
// ---------------------------------------------------------------------------

fn items_of(menu: &NSMenu) -> impl Iterator<Item = Retained<NSMenuItem>> + '_ {
    (0..menu.numberOfItems()).filter_map(move |i| menu.itemAtIndex(i))
}

fn title_matches(item: &NSMenuItem, want: &str) -> bool {
    normalize_title(&crate::localization::english_title(item)) == want || normalize_title(&item.title().to_string()) == want
}

/// First leaf item (depth first) satisfying `f`.
fn find_leaf(menu: &NSMenu, f: &dyn Fn(&NSMenuItem) -> bool) -> Option<Retained<NSMenuItem>> {
    for item in items_of(menu) {
        if item.isSeparatorItem() {
            continue;
        }
        if let Some(sub) = item.submenu() {
            if let Some(found) = find_leaf(&sub, f) {
                return Some(found);
            }
        } else if f(&item) {
            return Some(item);
        }
    }
    None
}

/// `getCmdIdFromMenuEntryItemName`.
fn find_by_names(bar: &NSMenu, entry: &str, item: &str) -> Option<Retained<NSMenuItem>> {
    let (entry, item) = (normalize_title(entry), normalize_title(item));
    items_of(bar)
        .filter(|top| top.submenu().is_some() && title_matches(top, &entry))
        .find_map(|top| {
            let sub = top.submenu()?;
            find_leaf(&sub, &|it| title_matches(it, &item))
        })
}

fn action_name(item: &NSMenuItem) -> String {
    item.action().map(|a| a.name().to_string_lossy().into_owned()).unwrap_or_default()
}

/// Copy of a main-menu item for the popup (same command / action, key
/// equivalent shown, current check state).
fn popup_item(mtm: MainThreadMarker, title: &str, src: &NSMenuItem) -> Retained<NSMenuItem> {
    let item = if src.tag() != 0 {
        crate::menu::make_item(mtm, title, src.tag(), "", Default::default())
    } else {
        // Standard action (cut:, copy:, …) sent through the responder chain.
        unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), src.action(), &NSString::from_str("")) }
    };
    item.setKeyEquivalent(&src.keyEquivalent());
    item.setKeyEquivalentModifierMask(src.keyEquivalentModifierMask());
    item.setState(src.state());
    item
}

fn build_ns_menu(mtm: MainThreadMarker, title: &str, nodes: &[Node<Retained<NSMenuItem>>]) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    menu.setAutoenablesItems(true);
    for n in nodes {
        match n {
            Node::Sep => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            Node::Item { title, action } => menu.addItem(&popup_item(mtm, title, action)),
            Node::Folder { title, items } => {
                let sub = build_ns_menu(mtm, title, items);
                let it = NSMenuItem::new(mtm);
                it.setTitle(&NSString::from_str(title));
                it.setSubmenu(Some(&sub));
                menu.addItem(&it);
            }
        }
    }
    menu
}

impl App {
    /// Main-menu item for a contextMenu.xml entry.
    fn resolve_context_item(&self, src: &Source) -> Option<Retained<NSMenuItem>> {
        let bar = &self.menus.bar;
        match src {
            Source::Id(id) => match map_npp_id(*id) {
                Some(Mapped::Cmd(c)) => find_leaf(bar, &|it| it.tag() == c),
                Some(Mapped::Sel(s)) => find_leaf(bar, &|it| it.tag() == 0 && action_name(it) == s),
                // Our own command ids (all below Notepad++'s 40000+ range)
                // are accepted too.
                None if *id > 0 && *id < 40000 => {
                    find_leaf(bar, &|it| it.tag() == *id as isize)
                }
                None => None,
            },
            Source::Menu { entry, item } => find_by_names(bar, entry, item),
        }
    }

    /// Resolved (folder, item) list for `items`.
    fn resolve_context_items(&self, items: &[CmItem]) -> Vec<(String, Option<(String, Retained<NSMenuItem>)>)> {
        let lang = self.settings.ui_language.clone();
        let tr = if items.iter().any(|i| !i.translate_id.is_empty()) && !lang.is_empty() && lang != "english" {
            crate::localization::load(&lang)
        } else {
            None
        };
        let mut out = Vec::new();
        for it in items {
            let mut folder = it.folder.clone();
            if !it.translate_id.is_empty() {
                if let Some(t) = tr.as_ref().and_then(|t| t.get(&format!("MiscStrings/{}", it.translate_id))) {
                    folder = crate::localization::clean_label(&t);
                }
            }
            if it.source == Source::Id(0) {
                out.push((folder, None));
                continue;
            }
            let Some(src) = self.resolve_context_item(&it.source) else { continue };
            let title = if it.name_as.is_empty() { src.title().to_string() } else { it.name_as.clone() };
            out.push((folder, Some((title, src))));
        }
        out
    }

    /// The editor popup menu from the user's contextMenu.xml (or the
    /// built-in one when the file is missing, invalid or yields nothing).
    pub(crate) fn build_context_menu(&self) -> Option<Retained<NSMenu>> {
        let user = std::fs::read_to_string(user_file()).ok().and_then(|t| parse(&t));
        let mut resolved = user.map(|items| self.resolve_context_items(&items)).unwrap_or_default();
        if !resolved.iter().any(|(_, i)| i.is_some()) {
            resolved = self.resolve_context_items(&parse(DEFAULT_XML).unwrap_or_default());
        }
        let nodes = layout(&resolved);
        if nodes.is_empty() {
            return None;
        }
        Some(build_ns_menu(self.mtm, "", &nodes))
    }

    /// Right-click (or Ctrl+click) in the window: if it hits an editor view,
    /// make that view active, place the caret and return the menu to show.
    fn prepare_context_menu(&mut self, event: &NSEvent) -> Option<(Retained<NSMenu>, Retained<NSView>)> {
        let win = event.window(self.mtm)?;
        if !std::ptr::eq(&*win, &*self.window) {
            return None;
        }
        let loc = event.locationInWindow();
        let pane = if view_hit(&self.sci.view, loc) {
            self.active_pane
        } else if self.is_split() && view_hit(&self.other.sci.view, loc) {
            self.active_pane ^ 1
        } else {
            return None;
        };
        if pane != self.active_pane {
            self.activate_pane(pane);
        }
        self.place_caret_for_context_click(loc);
        self.sci.set_focus();
        let menu = self.build_context_menu()?;
        Some((menu, self.sci.view.clone()))
    }

    /// Scintilla moves the caret to a right-click outside the selection.
    fn place_caret_for_context_click(&self, loc: NSPoint) {
        let view: &AnyObject = &self.sci.view;
        let content: Option<Retained<NSView>> = unsafe { msg_send![view, content] };
        let scroll: Option<Retained<NSScrollView>> = unsafe { msg_send![view, scrollView] };
        let (Some(content), Some(scroll)) = (content, scroll) else { return };
        // Same conversion as ScintillaCocoa::ConvertPoint (the content view
        // is flipped, so y grows downwards).
        let p = content.convertPoint_fromView(loc, None);
        let origin = scroll.contentView().bounds().origin;
        let (x, y) = (p.x - origin.x, p.y - origin.y);
        let s = &self.sci;
        let pos = s.send(SCI_POSITIONFROMPOINT, x as isize as usize, y as isize);
        if pos < 0 {
            return;
        }
        let inside = (0..s.call(SCI_GETSELECTIONS).max(0) as usize).any(|i| {
            let a = s.send(SCI_GETSELECTIONNSTART, i, 0);
            let b = s.send(SCI_GETSELECTIONNEND, i, 0);
            a < b && a <= pos && pos <= b
        });
        if !inside {
            s.send(SCI_SETEMPTYSELECTION, pos as usize, 0);
        }
    }
}

fn view_hit(view: &NSView, loc: NSPoint) -> bool {
    if view.isHiddenOrHasHiddenAncestor() {
        return false;
    }
    let p = view.convertPoint_fromView(loc, None);
    view.mouse_inRect(p, view.bounds())
}

thread_local! {
    static MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Returns true when the event was consumed (a popup was shown).
fn on_mouse_down(event: &NSEvent) -> bool {
    let ty = event.r#type();
    let ctrl_click = ty == NSEventType::LeftMouseDown && event.modifierFlags().contains(NSEventModifierFlags::Control);
    if ty != NSEventType::RightMouseDown && !ctrl_click {
        return false;
    }
    // Build the menu with the app borrowed, then release it before the menu
    // tracks: its actions call with_app again.
    let Some(Some((menu, view))) = with_app(|a| a.prepare_context_menu(event)) else {
        return false;
    };
    NSMenu::popUpContextMenu_withEvent_forView(&menu, event, &view);
    true
}

/// Install the local event monitor that shows the editor context menu
/// (Scintilla's own popup is disabled with SCI_USEPOPUP).
pub fn install_monitor() {
    let block = RcBlock::new(|ev: NonNull<NSEvent>| -> *mut NSEvent {
        let event = unsafe { ev.as_ref() };
        if on_mouse_down(event) {
            std::ptr::null_mut()
        } else {
            ev.as_ptr()
        }
    });
    let mask = NSEventMask::RightMouseDown | NSEventMask::LeftMouseDown;
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
    MONITOR.with(|m| *m.borrow_mut() = monitor);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_defaults_are_recognised() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        // The current default must not be listed as "old", or user files
        // would be rewritten on every launch for nothing.
        assert!(!OLD_DEFAULT_HASHES.contains(&fnv1a(DEFAULT_XML.as_bytes())));
    }

    #[test]
    fn default_xml_parses() {
        let items = parse(DEFAULT_XML).expect("default contextMenu.xml");
        assert_eq!(items[0].source, Source::Menu { entry: "Edit".into(), item: "Cut".into() });
        assert!(items.iter().filter(|i| i.source == Source::Id(0)).count() >= 4);
        let folder: Vec<_> = items.iter().filter(|i| i.folder == "Style all occurrences of token").collect();
        assert_eq!(folder.len(), 5);
        assert_eq!(folder[0].translate_id, "contextMenu-styleAlloccurrencesOfToken");
        assert_eq!(folder[0].source, Source::Id(43022));
        assert!(!items.iter().any(|i| i.folder == "Plugin commands"));
        assert!(items.iter().any(|i| i.source == Source::Menu { entry: "View".into(), item: "Hide lines".into() }));
        assert!(items.iter().any(|i| i.source == Source::Menu { entry: "View".into(), item: "Markdown Preview".into() }));
        assert_eq!(items.iter().filter(|i| i.folder == "JSON").count(), 12);
        assert_eq!(items.iter().filter(|i| i.folder == "YAML").count(), 8);
    }

    #[test]
    fn parse_edge_cases() {
        let xml = r#"<NotepadPlus><ScintillaContextMenu>
            <Item id="0"/>
            <Item id="42001" ItemNameAs="Snip"/>
            <Item MenuEntryName="Edit"/>
            <Item id="bogus" MenuEntryName="Edit" MenuItemName="Paste"/>
            <Item PluginEntryName="P" PluginCommandItemName="C" FolderName="F"/>
            <Other id="1"/>
        </ScintillaContextMenu></NotepadPlus>"#;
        let items = parse(xml).unwrap();
        assert_eq!(items.len(), 3, "incomplete and plugin items skipped");
        assert_eq!(items[0].source, Source::Id(0));
        assert_eq!(items[1].name_as, "Snip");
        assert_eq!(items[2].source, Source::Menu { entry: "Edit".into(), item: "Paste".into() });
        assert_eq!(parse("<Other/>"), None);
        assert_eq!(parse("not xml"), None);
        assert_eq!(parse("<NotepadPlus/>"), Some(vec![]));
    }

    #[test]
    fn title_normalisation() {
        assert_eq!(normalize_title("&Open..."), "open");
        assert_eq!(normalize_title("Find…"), "find");
        assert_eq!(normalize_title("Select &All\tCtrl+A"), "select all");
        assert_eq!(normalize_title("  Hide Lines "), "hide lines");
        assert_eq!(normalize_title("Copy && Paste"), "copy & paste");
        assert_eq!(normalize_title("Select all"), normalize_title("Select All"));
    }

    #[test]
    fn id_mapping() {
        assert_eq!(map_npp_id(41001), Some(Mapped::Cmd(FILE_NEW)));
        assert_eq!(map_npp_id(43022), Some(Mapped::Cmd(SEARCH_MARK_STYLE_BASE + 1)));
        assert_eq!(map_npp_id(43032), Some(Mapped::Cmd(SEARCH_CLEAR_STYLE_BASE)));
        assert_eq!(map_npp_id(43064), Some(Mapped::Cmd(SEARCH_MARK_ONE_BASE + 3)));
        assert_eq!(map_npp_id(42001), Some(Mapped::Sel("cut:")));
        assert_eq!(map_npp_id(42007), Some(Mapped::Sel("selectAll:")));
        assert_eq!(map_npp_id(1), None);
    }

    #[test]
    fn layout_folders_and_separators() {
        let it = |f: &str, t: &str| (f.to_string(), Some((t.to_string(), t.to_string())));
        let sep = |f: &str| (f.to_string(), None::<(String, String)>);
        let items = vec![
            sep(""), // leading separator dropped
            it("", "Cut"),
            sep(""),
            sep(""), // doubled separator dropped
            it("Styles", "1"),
            it("Styles", "2"),
            sep("Styles"), // kept inside a folder
            it("Styles", "3"),
            it("", "Upper"),
            it("Styles", "4"), // same name again later: a new folder
            sep(""),
            it("", "Hide"),
            sep(""), // trailing separator dropped
        ];
        let n = layout(&items);
        let item = |t: &str| Node::Item { title: t.to_string(), action: t.to_string() };
        assert_eq!(
            n,
            vec![
                item("Cut"),
                Node::Sep,
                Node::Folder { title: "Styles".into(), items: vec![item("1"), item("2"), Node::Sep, item("3")] },
                item("Upper"),
                Node::Folder { title: "Styles".into(), items: vec![item("4")] },
                Node::Sep,
                item("Hide"),
            ]
        );
        // Separators around skipped (unresolved) items collapse.
        assert_eq!(layout(&[it("", "A"), sep(""), sep(""), it("", "B")]), vec![item("A"), Node::Sep, item("B")]);
        assert!(layout::<String>(&[sep(""), sep("")]).is_empty());
    }
}
