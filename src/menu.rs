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

pub fn flags(m: Mods) -> NSEventModifierFlags {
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
pub const KEY_F8: u32 = 0xF70B;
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
    pub bar: Retained<NSMenu>,
    pub recent: Retained<NSMenu>,
    pub window: Retained<NSMenu>,
    pub macros: Retained<NSMenu>,
    pub udl: Retained<NSMenu>,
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
        .item("Close All BUT Pinned Documents", FILE_CLOSEALL_BUT_PINNED)
        .item("Close All to the Left", FILE_CLOSEALL_TOLEFT)
        .item("Close All to the Right", FILE_CLOSEALL_TORIGHT)
        .item("Close All Unchanged", FILE_CLOSEALL_UNCHANGED);
    let containing = MenuBuilder::new(mtm, "Open Containing Folder");
    containing
        .item("Finder", FILE_REVEAL_IN_FINDER)
        .item("Terminal", FILE_OPEN_FOLDER_TERMINAL)
        .item("Folder as Workspace", FILE_CONTAINING_FOLDER_AS_WS);
    let file = MenuBuilder::new(mtm, "File");
    file.key("New", FILE_NEW, "n", CMD)
        .key("Open…", FILE_OPEN, "o", CMD)
        .sub("Open Recent", &recent)
        .key("Restore Recent Closed File", FILE_RESTORE_CLOSED, "t", CMD | SHIFT)
        .sub("Open Containing Folder", &containing)
        .item("Open in Default Viewer", FILE_OPEN_DEFAULT_VIEWER)
        .item("Open Folder as Workspace…", FILE_OPEN_FOLDER_AS_WS)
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
        .item("Save Session…", FILE_SAVE_SESSION)
        .sep()
        .key("Print…", FILE_PRINT, "p", CMD)
        .item("Print Now", FILE_PRINT_NOW);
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
        .item("Copy Current Directory Path", EDIT_COPY_DIRPATH)
        .item("Copy All Filenames", EDIT_COPY_ALL_NAMES)
        .item("Copy All File Paths", EDIT_COPY_ALL_PATHS);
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
        .item("Sort Lines In Locale Order Ascending", EDIT_SORT_LOCALE_ASC)
        .item("Sort Lines As Integers Ascending", EDIT_SORT_INT_ASC)
        .item("Sort Lines As Decimals (Comma) Ascending", EDIT_SORT_DECCOMMA_ASC)
        .item("Sort Lines As Decimals (Dot) Ascending", EDIT_SORT_DECDOT_ASC)
        .item("Sort Lines By Length Ascending", EDIT_SORT_LEN_ASC)
        .sep()
        .item("Sort Lines Lexicographically Descending", EDIT_SORT_LEX_DESC)
        .item("Sort Lines Lex. Descending Ignoring Case", EDIT_SORT_LEXCI_DESC)
        .item("Sort Lines In Locale Order Descending", EDIT_SORT_LOCALE_DESC)
        .item("Sort Lines As Integers Descending", EDIT_SORT_INT_DESC)
        .item("Sort Lines As Decimals (Comma) Descending", EDIT_SORT_DECCOMMA_DESC)
        .item("Sort Lines As Decimals (Dot) Descending", EDIT_SORT_DECDOT_DESC)
        .item("Sort Lines By Length Descending", EDIT_SORT_LEN_DESC);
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
        .item("Open Containing Folder in Finder", EDIT_OPEN_SELECTED_FOLDER)
        .item("Redact Selection █ (⌥: ●)", EDIT_REDACT)
        .item("Search on Internet", EDIT_SEARCH_ON_INTERNET)
        .item("Change Search Engine…", EDIT_CHANGE_SEARCH_ENGINE)
        .item("Duplicate Selection", EDIT_DUP_SELECTION);
    let autoc = MenuBuilder::new(mtm, "Auto-Completion");
    autoc
        .key("Function Completion", EDIT_FUNC_COMPLETION, " ", CTRL)
        .key("Word Completion", EDIT_WORD_COMPLETION, "\r", CTRL)
        .key("Function Parameters Hint", EDIT_PARAM_HINT, " ", CTRL | SHIFT)
        .key("Function Parameters Previous Hint", EDIT_PARAM_PREV, &key_char(KEY_UP), CTRL | OPT)
        .key("Function Parameters Next Hint", EDIT_PARAM_NEXT, &key_char(KEY_DOWN), CTRL | OPT)
        .key("Path Completion", EDIT_PATH_COMPLETION, " ", CTRL | OPT);
    let paste_sp = MenuBuilder::new(mtm, "Paste Special");
    paste_sp
        .item("Paste HTML Content", EDIT_PASTE_HTML)
        .item("Paste RTF Content", EDIT_PASTE_RTF)
        .sep()
        .item("Copy Binary Content", EDIT_COPY_BINARY)
        .item("Cut Binary Content", EDIT_CUT_BINARY)
        .item("Paste Binary Content", EDIT_PASTE_BINARY);
    let ms_all = MenuBuilder::new(mtm, "Multi-select All");
    let ms_next = MenuBuilder::new(mtm, "Multi-select Next");
    for (i, t) in ["Ignore Case & Whole Word", "Match Case Only", "Match Whole Word Only", "Match Case & Whole Word"].iter().enumerate() {
        ms_all.item(t, EDIT_MULTISEL_ALL_BASE + i as isize);
        ms_next.item(t, EDIT_MULTISEL_NEXT_BASE + i as isize);
    }
    let ro = MenuBuilder::new(mtm, "Read-Only in Rusty Notepad");
    ro.item("Read-Only on Current Document", EDIT_SET_READONLY)
        .item("Read-Only for All Documents", EDIT_READONLY_ALL)
        .item("Clear Read-Only for All Documents", EDIT_CLEAR_READONLY_ALL)
        .sep()
        .item("Locked Attribute in Finder", EDIT_SYSTEM_READONLY);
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
        .item("Begin/End Select", EDIT_BEGIN_END_SELECT)
        .item("Begin/End Select in Column Mode", EDIT_BEGIN_END_SELECT_COLUMN)
        .sep()
        .sub("Insert", &insert)
        .sub("Copy to Clipboard", &copy_to)
        .sub("Indent", &indent)
        .sub("Convert Case to", &case)
        .sub("Line Operations", &lines)
        .sub("Comment/Uncomment", &comment)
        .sub("Auto-Completion", &autoc)
        .sub("EOL Conversion", &eol)
        .sub("Blank Operations", &blank)
        .sub("Paste Special", &paste_sp)
        .sub("On Selection", &on_sel)
        .sep()
        .sub("Multi-select All", &ms_all)
        .sub("Multi-select Next", &ms_next)
        .item("Undo the Latest Added Multi-Select", EDIT_MULTISEL_UNDO)
        .item("Skip Current & Go to Next Multi-select", EDIT_MULTISEL_SKIP)
        .sep()
        .item("Column Mode…", EDIT_COLUMN_MODE_TIP)
        .key("Column Editor…", EDIT_COLUMN_EDITOR, "c", CMD | OPT)
        .item("Character Panel", EDIT_CHAR_PANEL)
        .item("Clipboard History", EDIT_CLIPBOARD_HISTORY)
        .sep()
        .sub("Read-Only in Rusty Notepad", &ro);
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
        .item("Paste to (Replace) Bookmarked Lines", SEARCH_BOOKMARK_PASTE)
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
    let mark_one = MenuBuilder::new(mtm, "Style One Token");
    let jump_up = MenuBuilder::new(mtm, "Jump Up");
    let jump_down = MenuBuilder::new(mtm, "Jump Down");
    let copy_styled = MenuBuilder::new(mtm, "Copy Styled Text");
    for n in 1..=5 {
        mark_one.item(&format!("Using {} Style", ordinal(n)), SEARCH_MARK_ONE_BASE + n);
        jump_up.item(&format!("{} Style", ordinal(n)), SEARCH_JUMP_UP_BASE + n);
        jump_down.item(&format!("{} Style", ordinal(n)), SEARCH_JUMP_DOWN_BASE + n);
        copy_styled.item(&format!("{} Style", ordinal(n)), SEARCH_COPY_STYLED_BASE + n);
    }
    jump_up.item("Find Mark Style", SEARCH_JUMP_UP_BASE);
    jump_down.item("Find Mark Style", SEARCH_JUMP_DOWN_BASE);
    copy_styled.item("All Styles", SEARCH_COPY_STYLED_BASE).item("Find Mark Style", SEARCH_COPY_STYLED_BASE + 6);
    let changes = MenuBuilder::new(mtm, "Change History");
    changes
        .item("Go to Next Change", SEARCH_CHANGED_NEXT)
        .item("Go to Previous Change", SEARCH_CHANGED_PREV)
        .item("Clear Change History", SEARCH_CLEAR_CHANGE_HISTORY);
    let search = MenuBuilder::new(mtm, "Search");
    search
        .key("Find…", SEARCH_FIND, "f", CMD)
        .key("Find in Files…", SEARCH_FIND_IN_FILES, "f", CMD | SHIFT)
        .key("Find Next", SEARCH_FIND_NEXT, "g", CMD)
        .key("Find Previous", SEARCH_FIND_PREV, "g", CMD | SHIFT)
        .key("Select and Find Next", SEARCH_SELECT_FIND_NEXT, &key_char(KEY_F3), CMD)
        .key("Select and Find Previous", SEARCH_SELECT_FIND_PREV, &key_char(KEY_F3), CMD | SHIFT)
        .key("Find (Volatile) Next", SEARCH_VOLATILE_NEXT, &key_char(KEY_F3), CMD | OPT)
        .key("Find (Volatile) Previous", SEARCH_VOLATILE_PREV, &key_char(KEY_F3), CMD | OPT | SHIFT)
        .key("Replace…", SEARCH_REPLACE, "f", CMD | OPT)
        .key("Incremental Search", SEARCH_INCREMENTAL, "i", CMD | OPT)
        .sep()
        .key("Search Results Window", SEARCH_TOGGLE_RESULTS, &key_char(KEY_F7), 0)
        .key("Next Search Result", SEARCH_NEXT_RESULT, &key_char(KEY_F4), 0)
        .key("Previous Search Result", SEARCH_PREV_RESULT, &key_char(KEY_F4), SHIFT)
        .sep()
        .key("Go To…", SEARCH_GOTO, "l", CMD)
        .key("Go to Matching Brace", SEARCH_GOTO_BRACE, "b", CMD)
        .key("Mark…", SEARCH_MARK, "m", CMD | OPT)
        .sub("Change History", &changes)
        .sep()
        .sub("Style All Occurrences of Token", &mark_style)
        .sub("Style One Token", &mark_one)
        .sub("Clear Style", &clear_style)
        .sub("Jump Up", &jump_up)
        .sub("Jump Down", &jump_down)
        .sub("Copy Styled Text", &copy_styled)
        .item("Clear All Marks", SEARCH_CLEAR_ALL_MARKS)
        .sep()
        .sub("Bookmark", &bookmark)
        .sep()
        .item("Find characters in range…", SEARCH_FIND_CHAR_RANGE);
    bar.sub("Search", &search);

    // --- View ------------------------------------------------------------
    let symbols = MenuBuilder::new(mtm, "Show Symbol");
    symbols
        .item("Show Space and Tab", VIEW_SHOW_WS)
        .item("Show End of Line", VIEW_SHOW_EOL)
        .item("Show Non-Printing Characters", VIEW_SHOW_NPC)
        .item("Show Control Characters & Unicode EOL", VIEW_SHOW_CC)
        .item("Show All Characters", VIEW_SHOW_ALL)
        .sep()
        .item("Show Indent Guide", VIEW_INDENT_GUIDE)
        .item("Show Wrap Symbol", VIEW_WRAP_SYMBOL);
    let zoom = MenuBuilder::new(mtm, "Zoom");
    zoom.key("Zoom In", VIEW_ZOOM_IN, "=", CMD)
        .key("Zoom Out", VIEW_ZOOM_OUT, "-", CMD)
        .key("Restore Default Zoom", VIEW_ZOOM_RESTORE, "0", CMD)
        .sep()
        .item("Synchronize Across Views", VIEW_ZOOM_SYNC);
    let move_clone = MenuBuilder::new(mtm, "Move/Clone Current Document");
    move_clone
        .item("Move to Other View", VIEW_MOVE_OTHER)
        .item("Clone to Other View", VIEW_CLONE_OTHER);
    let browsers = MenuBuilder::new(mtm, "View Current File in");
    for (i, b) in ["Safari", "Chrome", "Firefox", "Edge"].iter().enumerate() {
        browsers.item(b, VIEW_IN_BROWSER_BASE + i as isize);
    }
    let projects = MenuBuilder::new(mtm, "Project Panels");
    for i in 0..3 {
        projects.item(&format!("Project Panel {}", i + 1), VIEW_PANEL_BASE + 4 + i);
    }
    let fold_lvl = MenuBuilder::new(mtm, "Fold Level");
    let unfold_lvl = MenuBuilder::new(mtm, "Unfold Level");
    for n in 1..=8 {
        fold_lvl.key(&format!("{n}"), VIEW_FOLD_LEVEL_BASE + n, &n.to_string(), CMD | OPT);
        unfold_lvl.key(&format!("{n}"), VIEW_UNFOLD_LEVEL_BASE + n, &n.to_string(), CMD | OPT | SHIFT);
    }
    let tab = MenuBuilder::new(mtm, "Tab");
    for n in 1..=9 {
        tab.key(&format!("{} Tab", ["1st", "2nd", "3rd", "4th", "5th", "6th", "7th", "8th", "9th"][n - 1]), VIEW_TAB_N_BASE + n as isize, &n.to_string(), CTRL);
    }
    tab.item("First Tab", VIEW_TAB_FIRST)
        .item("Last Tab", VIEW_TAB_LAST)
        .key("Next Tab", VIEW_NEXT_TAB, "\t", CTRL)
        .key("Previous Tab", VIEW_PREV_TAB, "\t", CTRL | SHIFT)
        .sep()
        .item("Move to Start", VIEW_TAB_MOVE_START)
        .item("Move to End", VIEW_TAB_MOVE_END)
        .key("Move Tab Forward", VIEW_MOVE_TAB_FORWARD, &key_char(KEY_PGDN), CTRL | SHIFT)
        .key("Move Tab Backward", VIEW_MOVE_TAB_BACKWARD, &key_char(KEY_PGUP), CTRL | SHIFT)
        .sep()
        .item("Pin Tab", VIEW_TAB_PIN);
    tab.sep();
    for n in 1..=5 {
        tab.item(&format!("Apply Color {n}"), VIEW_TAB_COLOR_BASE + n);
    }
    tab.item("Remove Color", VIEW_TAB_COLOR_BASE);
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
        .item("Post-It", VIEW_POSTIT)
        .item("Distraction Free Mode", VIEW_DISTRACTION_FREE)
        .sep()
        .sub("View Current File in", &browsers)
        .sep()
        .sub("Show Symbol", &symbols)
        .sub("Zoom", &zoom)
        .sub("Move/Clone Current Document", &move_clone)
        .sub("Tab", &tab)
        .key("Word Wrap", VIEW_WRAP, "w", CMD | OPT)
        .key("Hex Editor", VIEW_HEX, "h", CMD | OPT | SHIFT)
        .item("Hex Editor Insert Mode", HEX_INSERT_MODE)
        .key("Focus on Another View", VIEW_FOCUS_OTHER, &key_char(KEY_F8), 0)
        .item("Hide Lines", VIEW_HIDE_LINES)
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
        .item("Summary…", VIEW_SUMMARY)
        .sep()
        .sub("Project Panels", &projects)
        .item("Folder as Workspace", VIEW_PANEL_BASE + 3)
        .item("Document Map", VIEW_PANEL_BASE + 1)
        .item("Document List", VIEW_PANEL_BASE + 2)
        .item("Function List", VIEW_PANEL_BASE)
        .item("Markdown Preview", VIEW_MDPREVIEW)
        .sep()
        .item("Synchronize Vertical Scrolling", VIEW_SYNC_V)
        .item("Synchronize Horizontal Scrolling", VIEW_SYNC_H)
        .sep()
        .item("Text Direction RTL", VIEW_RTL)
        .item("Text Direction LTR", VIEW_LTR)
        .sep()
        .item("Monitoring (tail -f)", VIEW_MONITOR);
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
    let udl = MenuBuilder::new(mtm, "User Defined Language");
    udl.menu.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    language.sep().sub("User Defined Language", &udl);
    bar.sub("Language", &language);

    // --- Settings --------------------------------------------------------
    let themes = MenuBuilder::new(mtm, "Style Theme");
    themes.item("Default", THEME_BASE).sep();
    for (i, n) in theme_names().iter().enumerate() {
        themes.item(n, THEME_BASE + 1 + i as isize);
    }
    let settings = MenuBuilder::new(mtm, "Settings");
    let import = MenuBuilder::new(mtm, "Import");
    import
        .item("Import style theme(s)…", SETTINGS_IMPORT_THEME)
        .item("Import User Defined Language(s)…", SETTINGS_IMPORT_UDL);
    settings
        .item("Preferences…", SETTINGS_PREFERENCES)
        .item("Print Settings…", SETTINGS_PRINT)
        .item("Style Configurator…", SETTINGS_STYLE_CONFIG)
        .sub("Style Theme", &themes)
        .item("Shortcut Mapper…", SETTINGS_SHORTCUT_MAPPER)
        .item("User Defined Language…", SETTINGS_UDL)
        .sep()
        .sub("Import", &import)
        .item("Edit Popup ContextMenu", SETTINGS_EDIT_CONTEXT_MENU)
        .item("Open Settings Folder", SETTINGS_OPEN_CONFIG_DIR);
    bar.sub("Settings", &settings);

    // --- Tools -----------------------------------------------------------
    let tools = MenuBuilder::new(mtm, "Tools");
    for (a, name) in ["MD5", "SHA-1", "SHA-256", "SHA-512"].iter().enumerate() {
        let m = MenuBuilder::new(mtm, name);
        let base = TOOL_HASH_BASE + a as isize * 3;
        m.item("Generate…", base).item("Generate from files…", base + 1).item("Generate from selection into clipboard", base + 2);
        tools.sub(name, &m);
    }
    tools.sep();
    let json = MenuBuilder::new(mtm, "JSON");
    json.item("Format JSON", TOOL_JSON_FORMAT)
        .item("Compress JSON", TOOL_JSON_COMPRESS)
        .item("Sort JSON Keys", TOOL_JSON_SORT)
        .sep()
        .item("Validate JSON", TOOL_JSON_VALIDATE)
        .item("Validate JSON Against Schema…", TOOL_JSON_SCHEMA_VALIDATE)
        .item("Generate JSON Schema", TOOL_JSON_SCHEMA_GENERATE)
        .sep()
        .item("Copy JSON Path", TOOL_JSON_COPY_PATH)
        .item("Copy JSON Pointer", TOOL_JSON_COPY_POINTER)
        .item("Go to JSON Path…", TOOL_JSON_GOTO_PATH)
        .sep()
        .item("Escape as JSON String", TOOL_JSON_ESCAPE)
        .item("Unescape JSON String", TOOL_JSON_UNESCAPE)
        .sep()
        .item("Convert JSON to YAML", TOOL_JSON_TO_YAML);
    tools.sub("JSON", &json);
    let yaml = MenuBuilder::new(mtm, "YAML");
    yaml.item("Format YAML", TOOL_YAML_FORMAT)
        .item("Sort YAML Keys", TOOL_YAML_SORT)
        .sep()
        .item("Validate YAML", TOOL_YAML_VALIDATE)
        .item("Validate YAML Against Schema…", TOOL_YAML_SCHEMA_VALIDATE)
        .item("Generate JSON Schema from YAML", TOOL_YAML_SCHEMA_GENERATE)
        .sep()
        .item("Copy YAML Path", TOOL_YAML_COPY_PATH)
        .item("Go to YAML Path…", TOOL_YAML_GOTO_PATH)
        .sep()
        .item("Convert YAML to JSON", TOOL_YAML_TO_JSON);
    tools.sub("YAML", &yaml);
    let xml = MenuBuilder::new(mtm, "XML");
    xml.item("Format XML", TOOL_XML_FORMAT)
        .item("Linearize XML", TOOL_XML_LINEARIZE)
        .sep()
        .item("Check XML Syntax", TOOL_XML_CHECK)
        .item("Validate XML Against Schema…", TOOL_XML_VALIDATE)
        .sep()
        .item("Evaluate XPath…", TOOL_XML_XPATH)
        .item("Copy XPath", TOOL_XML_COPY_XPATH)
        .sep()
        .item("Escape XML Entities", TOOL_XML_ESCAPE)
        .item("Unescape XML Entities", TOOL_XML_UNESCAPE)
        .sep()
        .item("Convert XML to JSON", TOOL_XML_TO_JSON);
    tools.sub("XML", &xml);
    bar.sub("Tools", &tools);

    // --- Macro -----------------------------------------------------------
    let macro_m = MenuBuilder::new(mtm, "Macro");
    macro_m
        .key("Start Recording", MACRO_START, "r", CMD | SHIFT)
        .key("Stop Recording", MACRO_STOP, "r", CMD | SHIFT | OPT)
        .key("Playback", MACRO_PLAY, "p", CMD | SHIFT)
        .item("Save Current Recorded Macro…", MACRO_SAVE)
        .item("Run a Macro Multiple Times…", MACRO_RUN_MULTI)
        .item("Delete Saved Macro…", MACRO_DELETE)
        .sep();
    macro_m.menu.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    bar.sub("Macro", &macro_m);

    // --- Window ----------------------------------------------------------
    let window = MenuBuilder::new(mtm, "Window");
    window.menu.setDelegate(Some(ProtocolObject::from_ref(delegate)));
    let sort = MenuBuilder::new(mtm, "Sort By");
    for (i, t) in [
        "Name A to Z",
        "Name Z to A",
        "Path A to Z",
        "Path Z to A",
        "Type A to Z",
        "Type Z to A",
        "Content Length Ascending",
        "Content Length Descending",
        "Modified Time Ascending",
        "Modified Time Descending",
    ]
    .iter()
    .enumerate()
    {
        sort.item(t, WINDOW_SORT_BASE + i as isize);
    }
    window
        .std("Minimize", sel!(performMiniaturize:), "m", CMD)
        .std("Zoom", sel!(performZoom:), "", 0)
        .sep()
        .sub("Sort By", &sort)
        .key("Windows…", WINDOW_WINDOWS, "w", CMD | OPT | SHIFT)
        .item("Recent Window", WINDOW_RECENT)
        .sep();
    bar.sub("Window", &window);

    app.setMainMenu(Some(&bar.menu));
    app.setWindowsMenu(Some(&window.menu));

    Menus {
        bar: bar.menu.clone(),
        recent: recent.menu.clone(),
        window: window.menu.clone(),
        macros: macro_m.menu.clone(),
        udl: udl.menu.clone(),
    }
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
