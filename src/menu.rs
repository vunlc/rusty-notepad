//! Main menu, organised like Notepad++'s (File, Edit, Search, View,
//! Encoding, Language, Settings, Macro, Window, Help) with macOS key
//! equivalents (⌘ where Notepad++ uses Ctrl).

use crate::cmd::*;
use crate::encoding::charset_groups;
use crate::langs::menu_langs;
use crate::styles::theme_names;
use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};

pub const CMD: u8 = 1;
pub const SHIFT: u8 = 2;
pub const OPT: u8 = 4;
pub const CTRL: u8 = 8;

#[derive(Default, Clone, Copy)]
pub struct Mods(pub u8);

fn flags(m: Mods) -> NSEventModifierFlags {
    let mut f = NSEventModifierFlags(0);
    if m.0 & CMD != 0 {
        f |= NSEventModifierFlags::Command;
    }
    if m.0 & SHIFT != 0 {
        f |= NSEventModifierFlags::Shift;
    }
    if m.0 & OPT != 0 {
        f |= NSEventModifierFlags::Option;
    }
    if m.0 & CTRL != 0 {
        f |= NSEventModifierFlags::Control;
    }
    f
}

pub fn key_char(c: u32) -> String {
    char::from_u32(c).map(|c| c.to_string()).unwrap_or_default()
}

pub const KEY_F2: u32 = 0xF705;
pub const KEY_F3: u32 = 0xF706;
pub const KEY_F4: u32 = 0xF707;
pub const KEY_F7: u32 = 0xF70A;
pub const KEY_UP: u32 = 0xF700;
pub const KEY_DOWN: u32 = 0xF701;
pub const KEY_PGUP: u32 = 0xF72C;
pub const KEY_PGDN: u32 = 0xF72D;

/// Create a menu item targeting the app delegate's `command:` action.
pub fn make_item(mtm: MainThreadMarker, title: &str, tag: isize, key: &str, mods: Mods) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(sel!(command:)),
            &NSString::from_str(key),
        )
    };
    item.setTag(tag);
    if !key.is_empty() {
        item.setKeyEquivalentModifierMask(flags(mods));
    }
    crate::app::DELEGATE.with(|d| {
        if let Some(d) = d.get() {
            unsafe { item.setTarget(Some(d)) };
        }
    });
    item
}

/// Item sending a standard responder-chain action (nil target).
fn std_item(mtm: MainThreadMarker, title: &str, action: Sel, key: &str, mods: Mods) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::from_str(key))
    };
    if !key.is_empty() {
        item.setKeyEquivalentModifierMask(flags(mods));
    }
    item
}

pub struct MenuBuilder {
    mtm: MainThreadMarker,
    pub menu: Retained<NSMenu>,
}

impl MenuBuilder {
    pub fn new(mtm: MainThreadMarker, title: &str) -> Self {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        menu.setAutoenablesItems(true);
        MenuBuilder { mtm, menu }
    }
    pub fn item(&self, title: &str, tag: isize) -> &Self {
        self.menu.addItem(&make_item(self.mtm, title, tag, "", Mods(0)));
        self
    }
    pub fn key(&self, title: &str, tag: isize, key: &str, mods: u8) -> &Self {
        self.menu.addItem(&make_item(self.mtm, title, tag, key, Mods(mods)));
        self
    }
    pub fn std(&self, title: &str, action: Sel, key: &str, mods: u8) -> &Self {
        self.menu.addItem(&std_item(self.mtm, title, action, key, Mods(mods)));
        self
    }
    pub fn sep(&self) -> &Self {
        self.menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        self
    }
    pub fn sub(&self, title: &str, sub: &MenuBuilder) -> &Self {
        let item = NSMenuItem::new(self.mtm);
        item.setTitle(&NSString::from_str(title));
        item.setSubmenu(Some(&sub.menu));
        self.menu.addItem(&item);
        self
    }
}

pub struct Menus {
    pub recent: Retained<NSMenu>,
    pub window: Retained<NSMenu>,
}

pub fn build_main_menu(mtm: MainThreadMarker, delegate: &crate::ui::AppDelegate) -> Menus {
    let app = NSApplication::sharedApplication(mtm);
    let bar = MenuBuilder::new(mtm, "");

    // --- Application menu ------------------------------------------------
    let appm = MenuBuilder::new(mtm, "Rusty Notepad");
    appm.item("About Rusty Notepad", HELP_ABOUT)
        .sep()
        .key("Preferences…", SETTINGS_PREFERENCES, ",", CMD)
        .sep()
        .std("Hide Rusty Notepad", sel!(hide:), "h", CMD)
        .std("Hide Others", sel!(hideOtherApplications:), "h", CMD | OPT)
        .std("Show All", sel!(unhideAllApplications:), "", 0)
        .sep()
        .std("Quit Rusty Notepad", sel!(terminate:), "q", CMD);
    bar.sub("Rusty Notepad", &appm);

    // --- File ------------------------------------------------------------
    let recent = MenuBuilder::new(mtm, "Recent Files");
    recent.menu.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    let close_more = MenuBuilder::new(mtm, "Close Multiple Documents");
    close_more
        .item("Close All BUT Current Document", FILE_CLOSEALL_BUT_CURRENT)
        .item("Close All to the Left", FILE_CLOSEALL_TOLEFT)
        .item("Close All to the Right", FILE_CLOSEALL_TORIGHT)
        .item("Close All Unchanged", FILE_CLOSEALL_UNCHANGED);
    let file = MenuBuilder::new(mtm, "File");
    file.key("New", FILE_NEW, "n", CMD)
        .key("Open…", FILE_OPEN, "o", CMD)
        .sub("Open Recent", &recent)
        .key("Restore Recent Closed File", FILE_RESTORE_CLOSED, "t", CMD | SHIFT)
        .item("Reveal in Finder", FILE_REVEAL_IN_FINDER)
        .item("Open Containing Folder in Terminal", FILE_OPEN_FOLDER_TERMINAL)
        .key("Reload from Disk", FILE_RELOAD, "r", CMD | OPT)
        .sep()
        .key("Save", FILE_SAVE, "s", CMD)
        .key("Save As…", FILE_SAVEAS, "s", CMD | SHIFT)
        .item("Save a Copy As…", FILE_SAVECOPYAS)
        .key("Save All", FILE_SAVEALL, "s", CMD | OPT)
        .item("Rename…", FILE_RENAME)
        .item("Move to Trash…", FILE_DELETE)
        .sep()
        .key("Close", FILE_CLOSE, "w", CMD)
        .key("Close All", FILE_CLOSEALL, "w", CMD | SHIFT)
        .sub("Close Multiple Documents", &close_more)
        .sep()
        .item("Load Session…", FILE_LOAD_SESSION)
        .item("Save Session…", FILE_SAVE_SESSION);
    bar.sub("File", &file);

    // --- Edit ------------------------------------------------------------
    let insert = MenuBuilder::new(mtm, "Insert");
    insert
        .item("Date Time (short)", EDIT_INSERT_DATETIME_SHORT)
        .item("Date Time (long)", EDIT_INSERT_DATETIME_LONG)
        .item("Date Time (customized)", EDIT_INSERT_DATETIME_CUSTOM);
    let copy_to = MenuBuilder::new(mtm, "Copy to Clipboard");
    copy_to
        .item("Copy Current Full File Path", EDIT_COPY_FULLPATH)
        .item("Copy Current Filename", EDIT_COPY_FILENAME)
        .item("Copy Current Directory Path", EDIT_COPY_DIRPATH);
    let indent = MenuBuilder::new(mtm, "Indent");
    indent.key("Increase Line Indent", EDIT_INDENT, "]", CMD).key("Decrease Line Indent", EDIT_UNINDENT, "[", CMD);
    let case = MenuBuilder::new(mtm, "Convert Case to");
    case.key("UPPERCASE", EDIT_UPPER, "u", CMD | SHIFT)
        .key("lowercase", EDIT_LOWER, "u", CMD | CTRL)
        .item("Proper Case", EDIT_PROPER)
        .item("Proper Case (blend)", EDIT_PROPER_BLEND)
        .item("Sentence case", EDIT_SENTENCE)
        .item("Sentence case (blend)", EDIT_SENTENCE_BLEND)
        .item("iNVERT cASE", EDIT_INVERT)
        .item("ranDOm CasE", EDIT_RANDOM_CASE);
    let lines = MenuBuilder::new(mtm, "Line Operations");
    lines
        .key("Duplicate Current Line", EDIT_DUP_LINE, "d", CMD)
        .key("Delete Current Line", EDIT_DELETE_LINE, "k", CMD | SHIFT)
        .item("Remove Duplicate Lines", EDIT_REMOVE_DUP)
        .item("Remove Consecutive Duplicate Lines", EDIT_REMOVE_CONSEC_DUP)
        .item("Split Lines", EDIT_SPLIT_LINES)
        .key("Join Lines", EDIT_JOIN_LINES, "j", CMD)
        .key("Move Up Current Line", EDIT_MOVE_UP, &key_char(KEY_UP), CTRL | SHIFT)
        .key("Move Down Current Line", EDIT_MOVE_DOWN, &key_char(KEY_DOWN), CTRL | SHIFT)
        .item("Transpose Current Line", EDIT_TRANSPOSE)
        .item("Remove Empty Lines", EDIT_REMOVE_EMPTY)
        .item("Remove Empty Lines (Containing Blank characters)", EDIT_REMOVE_EMPTY_BLANK)
        .key("Insert Blank Line Above Current", EDIT_BLANK_ABOVE, "\r", CMD | OPT)
        .key("Insert Blank Line Below Current", EDIT_BLANK_BELOW, "\r", CMD | OPT | SHIFT)
        .sep()
        .item("Reverse Line Order", EDIT_SORT_REVERSE)
        .item("Randomize Line Order", EDIT_SORT_RANDOM)
        .sep()
        .item("Sort Lines Lexicographically Ascending", EDIT_SORT_LEX_ASC)
        .item("Sort Lines Lex. Ascending Ignoring Case", EDIT_SORT_LEXCI_ASC)
        .item("Sort Lines As Integers Ascending", EDIT_SORT_INT_ASC)
        .item("Sort Lines As Decimals (Comma) Ascending", EDIT_SORT_DECCOMMA_ASC)
        .item("Sort Lines As Decimals (Dot) Ascending", EDIT_SORT_DECDOT_ASC)
        .sep()
        .item("Sort Lines Lexicographically Descending", EDIT_SORT_LEX_DESC)
        .item("Sort Lines Lex. Descending Ignoring Case", EDIT_SORT_LEXCI_DESC)
        .item("Sort Lines As Integers Descending", EDIT_SORT_INT_DESC)
        .item("Sort Lines As Decimals (Comma) Descending", EDIT_SORT_DECCOMMA_DESC)
        .item("Sort Lines As Decimals (Dot) Descending", EDIT_SORT_DECDOT_DESC);
    let comment = MenuBuilder::new(mtm, "Comment/Uncomment");
    comment
        .key("Toggle Single Line Comment", EDIT_TOGGLE_COMMENT, "/", CMD)
        .item("Single Line Comment", EDIT_COMMENT)
        .item("Single Line Uncomment", EDIT_UNCOMMENT)
        .key("Block Comment", EDIT_BLOCK_COMMENT, "/", CMD | SHIFT)
        .item("Block Uncomment", EDIT_BLOCK_UNCOMMENT);
    let eol = MenuBuilder::new(mtm, "EOL Conversion");
    eol.item("Windows (CR LF)", EDIT_EOL_CRLF).item("Unix (LF)", EDIT_EOL_LF).item("Macintosh (CR)", EDIT_EOL_CR);
    let blank = MenuBuilder::new(mtm, "Blank Operations");
    blank
        .item("Trim Trailing Space", EDIT_TRIM_TRAILING)
        .item("Trim Leading Space", EDIT_TRIM_LEADING)
        .item("Trim Leading and Trailing Space", EDIT_TRIM_BOTH)
        .item("EOL to Space", EDIT_EOL_TO_SPACE)
        .item("Trim Both and EOL to Space", EDIT_TRIM_ALL_EOL_TO_SPACE)
        .sep()
        .item("TAB to Space", EDIT_TAB_TO_SPACE)
        .item("Space to TAB (All)", EDIT_SPACE_TO_TAB_ALL)
        .item("Space to TAB (Leading)", EDIT_SPACE_TO_TAB_LEADING);
    let on_sel = MenuBuilder::new(mtm, "On Selection");
    on_sel
        .item("Open File", EDIT_OPEN_SELECTED_FILE)
        .item("Search on Internet", EDIT_SEARCH_ON_INTERNET)
        .item("Duplicate Selection", EDIT_DUP_SELECTION);
    let edit = MenuBuilder::new(mtm, "Edit");
    edit.std("Undo", sel!(undo:), "z", CMD)
        .std("Redo", sel!(redo:), "z", CMD | SHIFT)
        .sep()
        .std("Cut", sel!(cut:), "x", CMD)
        .std("Copy", sel!(copy:), "c", CMD)
        .std("Paste", sel!(paste:), "v", CMD)
        .std("Delete", sel!(delete:), "", 0)
        .std("Select All", sel!(selectAll:), "a", CMD)
        .key("Select All Between Matching Braces", EDIT_SELECT_BETWEEN_BRACES, "b", CMD | OPT)
        .sep()
        .sub("Insert", &insert)
        .sub("Copy to Clipboard", &copy_to)
        .sub("Indent", &indent)
        .sub("Convert Case to", &case)
        .sub("Line Operations", &lines)
        .sub("Comment/Uncomment", &comment)
        .key("Word Completion", EDIT_WORD_COMPLETION, "\r", CTRL)
        .sub("EOL Conversion", &eol)
        .sub("Blank Operations", &blank)
        .sub("On Selection", &on_sel)
        .sep()
        .key("Column Editor…", EDIT_COLUMN_EDITOR, "c", CMD | OPT)
        .item("Read-Only", EDIT_SET_READONLY);
    bar.sub("Edit", &edit);

    // --- Search ----------------------------------------------------------
    let bookmark = MenuBuilder::new(mtm, "Bookmark");
    bookmark
        .key("Toggle Bookmark", SEARCH_BOOKMARK_TOGGLE, &key_char(KEY_F2), CMD)
        .key("Next Bookmark", SEARCH_BOOKMARK_NEXT, &key_char(KEY_F2), 0)
        .key("Previous Bookmark", SEARCH_BOOKMARK_PREV, &key_char(KEY_F2), SHIFT)
        .item("Clear All Bookmarks", SEARCH_BOOKMARK_CLEAR)
        .item("Cut Bookmarked Lines", SEARCH_BOOKMARK_CUT)
        .item("Copy Bookmarked Lines", SEARCH_BOOKMARK_COPY)
        .item("Remove Bookmarked Lines", SEARCH_BOOKMARK_REMOVE)
        .item("Remove Non-Bookmarked Lines", SEARCH_BOOKMARK_REMOVE_UNMARKED)
        .item("Inverse Bookmark", SEARCH_BOOKMARK_INVERSE);
    let mark_style = MenuBuilder::new(mtm, "Style All Occurrences of Token");
    let clear_style = MenuBuilder::new(mtm, "Clear Style");
    for n in 1..=5 {
        mark_style.item(&format!("Using {} Style", ordinal(n)), SEARCH_MARK_STYLE_BASE + n);
        clear_style.item(&format!("Clear {} Style", ordinal(n)), SEARCH_CLEAR_STYLE_BASE + n);
    }
    clear_style.item("Clear all Styles", SEARCH_CLEAR_STYLE_BASE);
    let search = MenuBuilder::new(mtm, "Search");
    search
        .key("Find…", SEARCH_FIND, "f", CMD)
        .key("Find in Files…", SEARCH_FIND_IN_FILES, "f", CMD | SHIFT)
        .key("Find Next", SEARCH_FIND_NEXT, "g", CMD)
        .key("Find Previous", SEARCH_FIND_PREV, "g", CMD | SHIFT)
        .key("Select and Find Next", SEARCH_SELECT_FIND_NEXT, &key_char(KEY_F3), CMD)
        .key("Select and Find Previous", SEARCH_SELECT_FIND_PREV, &key_char(KEY_F3), CMD | SHIFT)
        .key("Replace…", SEARCH_REPLACE, "f", CMD | OPT)
        .key("Mark…", SEARCH_MARK, "m", CMD | OPT)
        .sep()
        .key("Search Results Window", SEARCH_TOGGLE_RESULTS, &key_char(KEY_F7), 0)
        .key("Next Search Result", SEARCH_NEXT_RESULT, &key_char(KEY_F4), 0)
        .key("Previous Search Result", SEARCH_PREV_RESULT, &key_char(KEY_F4), SHIFT)
        .sep()
        .key("Go To…", SEARCH_GOTO, "l", CMD)
        .key("Go to Matching Brace", SEARCH_GOTO_BRACE, "b", CMD)
        .sep()
        .sub("Style All Occurrences of Token", &mark_style)
        .sub("Clear Style", &clear_style)
        .item("Clear All Marks", SEARCH_CLEAR_ALL_MARKS)
        .sub("Bookmark", &bookmark);
    bar.sub("Search", &search);

    // --- View ------------------------------------------------------------
    let symbols = MenuBuilder::new(mtm, "Show Symbol");
    symbols
        .item("Show Space and Tab", VIEW_SHOW_WS)
        .item("Show End of Line", VIEW_SHOW_EOL)
        .item("Show All Characters", VIEW_SHOW_ALL)
        .item("Show Indent Guide", VIEW_INDENT_GUIDE);
    let zoom = MenuBuilder::new(mtm, "Zoom");
    zoom.key("Zoom In", VIEW_ZOOM_IN, "=", CMD).key("Zoom Out", VIEW_ZOOM_OUT, "-", CMD).key("Restore Default Zoom", VIEW_ZOOM_RESTORE, "0", CMD);
    let fold_lvl = MenuBuilder::new(mtm, "Fold Level");
    let unfold_lvl = MenuBuilder::new(mtm, "Unfold Level");
    for n in 1..=8 {
        fold_lvl.key(&format!("{n}"), VIEW_FOLD_LEVEL_BASE + n, &n.to_string(), CMD | OPT);
        unfold_lvl.key(&format!("{n}"), VIEW_UNFOLD_LEVEL_BASE + n, &n.to_string(), CMD | OPT | SHIFT);
    }
    let tab = MenuBuilder::new(mtm, "Tab");
    tab.key("Next Tab", VIEW_NEXT_TAB, "\t", CTRL)
        .key("Previous Tab", VIEW_PREV_TAB, "\t", CTRL | SHIFT)
        .key("Move Tab Forward", VIEW_MOVE_TAB_FORWARD, &key_char(KEY_PGDN), CTRL | SHIFT)
        .key("Move Tab Backward", VIEW_MOVE_TAB_BACKWARD, &key_char(KEY_PGUP), CTRL | SHIFT);
    let margins = MenuBuilder::new(mtm, "Margins");
    margins
        .item("Line Numbers", VIEW_LINE_NUMBERS)
        .item("Bookmark Margin", VIEW_BOOKMARK_MARGIN)
        .item("Change History", VIEW_CHANGE_HISTORY)
        .item("Folding Margin", VIEW_FOLD_MARGIN)
        .item("Vertical Edge…", VIEW_EDGE);
    let view = MenuBuilder::new(mtm, "View");
    view.item("Always on Top", VIEW_ALWAYS_ON_TOP)
        .key("Toggle Full Screen Mode", VIEW_FULLSCREEN, "f", CMD | CTRL)
        .sep()
        .sub("Show Symbol", &symbols)
        .sub("Zoom", &zoom)
        .sub("Tab", &tab)
        .key("Word Wrap", VIEW_WRAP, "w", CMD | OPT)
        .sep()
        .key("Fold All", VIEW_FOLD_ALL, "0", CMD | OPT)
        .key("Unfold All", VIEW_UNFOLD_ALL, "0", CMD | OPT | SHIFT)
        .item("Collapse Current Level", VIEW_FOLD_CURRENT)
        .item("Uncollapse Current Level", VIEW_UNFOLD_CURRENT)
        .sub("Collapse Level", &fold_lvl)
        .sub("Uncollapse Level", &unfold_lvl)
        .sep()
        .sub("Margins", &margins)
        .item("Highlight Current Line", VIEW_CURRENT_LINE)
        .item("Smart Highlighting", VIEW_SMART_HIGHLIGHT)
        .item("Tab Bar", VIEW_TAB_BAR)
        .item("Status Bar", VIEW_STATUS_BAR)
        .sep()
        .item("Summary…", VIEW_SUMMARY);
    bar.sub("View", &view);

    // --- Encoding --------------------------------------------------------
    let charsets = MenuBuilder::new(mtm, "Character sets");
    let conv_charsets = MenuBuilder::new(mtm, "Character sets");
    let mut idx = 0;
    for (group, list) in charset_groups() {
        let g = MenuBuilder::new(mtm, group);
        let cg = MenuBuilder::new(mtm, group);
        for (name, _) in list {
            g.item(name, CHARSET_BASE + idx);
            cg.item(name, CHARSET_CONV_BASE + idx);
            idx += 1;
        }
        charsets.sub(group, &g);
        conv_charsets.sub(group, &cg);
    }
    let encoding = MenuBuilder::new(mtm, "Encoding");
    encoding
        .item("ANSI", ENC_ANSI)
        .item("UTF-8", ENC_UTF8)
        .item("UTF-8-BOM", ENC_UTF8_BOM)
        .item("UTF-16 BE BOM", ENC_UTF16BE)
        .item("UTF-16 LE BOM", ENC_UTF16LE)
        .sub("Character sets", &charsets)
        .sep()
        .item("Convert to ANSI", ENC_CONV_ANSI)
        .item("Convert to UTF-8", ENC_CONV_UTF8)
        .item("Convert to UTF-8-BOM", ENC_CONV_UTF8_BOM)
        .item("Convert to UTF-16 BE BOM", ENC_CONV_UTF16BE)
        .item("Convert to UTF-16 LE BOM", ENC_CONV_UTF16LE)
        .sub("Convert to Character set", &conv_charsets);
    bar.sub("Encoding", &encoding);

    // --- Language --------------------------------------------------------
    let language = MenuBuilder::new(mtm, "Language");
    language.item("None (Normal Text)", LANG_NONE).sep();
    let mut current_letter = None;
    let mut letter_menu: Option<MenuBuilder> = None;
    for (i, l) in menu_langs().iter().enumerate() {
        let letter = l.short.chars().next().unwrap_or('?').to_ascii_uppercase();
        if current_letter != Some(letter) {
            if let (Some(m), Some(c)) = (letter_menu.take(), current_letter) {
                language.sub(&c.to_string(), &m);
            }
            current_letter = Some(letter);
            letter_menu = Some(MenuBuilder::new(mtm, &letter.to_string()));
        }
        if let Some(m) = &letter_menu {
            m.item(l.short, LANG_BASE + i as isize);
        }
    }
    if let (Some(m), Some(c)) = (letter_menu, current_letter) {
        language.sub(&c.to_string(), &m);
    }
    bar.sub("Language", &language);

    // --- Settings --------------------------------------------------------
    let themes = MenuBuilder::new(mtm, "Style Theme");
    themes.item("Default", THEME_BASE).sep();
    for (i, n) in theme_names().iter().enumerate() {
        themes.item(n, THEME_BASE + 1 + i as isize);
    }
    let settings = MenuBuilder::new(mtm, "Settings");
    settings
        .item("Preferences…", SETTINGS_PREFERENCES)
        .sub("Style Theme", &themes)
        .item("Open Settings Folder", SETTINGS_OPEN_CONFIG_DIR);
    bar.sub("Settings", &settings);

    // --- Macro -----------------------------------------------------------
    let macro_m = MenuBuilder::new(mtm, "Macro");
    macro_m
        .key("Start Recording", MACRO_START, "r", CMD | SHIFT)
        .key("Stop Recording", MACRO_STOP, "r", CMD | SHIFT | OPT)
        .key("Playback", MACRO_PLAY, "p", CMD | SHIFT)
        .item("Run a Macro Multiple Times…", MACRO_RUN_MULTI);
    bar.sub("Macro", &macro_m);

    // --- Window ----------------------------------------------------------
    let window = MenuBuilder::new(mtm, "Window");
    window.menu.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    window.std("Minimize", sel!(performMiniaturize:), "m", CMD).std("Zoom", sel!(performZoom:), "", 0).sep();
    bar.sub("Window", &window);

    // --- Help ------------------------------------------------------------
    let help = MenuBuilder::new(mtm, "Help");
    help.item("Rusty Notepad Home", HELP_HOMEPAGE).item("Notepad++ Project Home", HELP_NPP_HOME).sep().item("About Rusty Notepad", HELP_ABOUT);
    bar.sub("Help", &help);

    app.setMainMenu(Some(&bar.menu));
    app.setWindowsMenu(Some(&window.menu));
    app.setHelpMenu(Some(&help.menu));

    Menus { recent: recent.menu.clone(), window: window.menu.clone() }
}

fn ordinal(n: isize) -> &'static str {
    match n {
        1 => "1st",
        2 => "2nd",
        3 => "3rd",
        4 => "4th",
        _ => "5th",
    }
}

/// Flattened charset list matching CHARSET_BASE indices.
pub fn charset_by_index(i: usize) -> Option<&'static encoding_rs::Encoding> {
    charset_groups().into_iter().flat_map(|(_, l)| l.into_iter().map(|(_, e)| e)).nth(i)
}
