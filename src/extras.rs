//! Smaller Notepad++ commands that don't belong to a bigger feature:
//! multi-select, Begin/End Select, change-history navigation, styled-token
//! navigation and copying, Paste Special, read-only for all documents,
//! hide lines, Monitoring (tail -f), View in browser, Post-It and
//! Distraction Free modes, Window ▸ Sort By, hashing tools, Help items.

use crate::app::{indic_mark_style, App, INDIC_FOUND, MARK_BOOKMARK};
use crate::cmd::*;
use crate::dialogs;
use crate::scintilla_consts::*;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSPasteboard, NSPasteboardTypeString, NSWindowStyleMask};
use objc2_foundation::{NSData, NSString};
use std::path::PathBuf;

/// Marker on the line before a hidden block (View ▸ Hide Lines).
pub const MARK_HIDDEN: usize = 19;
const BINARY_PB_TYPE: &str = "org.rusty-notepad.binary";

/// Saved window state while in Post-It mode.
pub struct PostIt {
    pub mask: NSWindowStyleMask,
    pub tab: bool,
    pub status: bool,
}

// CommonCrypto (libSystem) digests.
extern "C" {
    fn CC_MD5(data: *const u8, len: u32, md: *mut u8) -> *mut u8;
    fn CC_SHA1(data: *const u8, len: u32, md: *mut u8) -> *mut u8;
    fn CC_SHA256(data: *const u8, len: u32, md: *mut u8) -> *mut u8;
    fn CC_SHA512(data: *const u8, len: u32, md: *mut u8) -> *mut u8;
}

/// Hex digest; algo 0 MD5, 1 SHA-1, 2 SHA-256, 3 SHA-512 (Tools menu).
pub fn hash_hex(algo: usize, data: &[u8]) -> String {
    let mut out = [0u8; 64];
    let n = [16, 20, 32, 64][algo.min(3)];
    // CommonCrypto takes a 32-bit length; larger inputs are rare in an editor.
    let len = data.len().min(u32::MAX as usize) as u32;
    unsafe {
        match algo {
            0 => CC_MD5(data.as_ptr(), len, out.as_mut_ptr()),
            1 => CC_SHA1(data.as_ptr(), len, out.as_mut_ptr()),
            2 => CC_SHA256(data.as_ptr(), len, out.as_mut_ptr()),
            _ => CC_SHA512(data.as_ptr(), len, out.as_mut_ptr()),
        };
    }
    out[..n].iter().map(|b| format!("{b:02x}")).collect()
}

pub const HASH_NAMES: [&str; 4] = ["MD5", "SHA-1", "SHA-256", "SHA-512"];

impl App {
    /// The file name under the caret (NPPM_GETFILENAMEATCURSOR).
    pub(crate) fn filename_at_cursor(&self) -> String {
        let s = &self.sci;
        let pos = s.current_pos();
        let line = s.line_from_pos(pos);
        let start = s.line_start(line);
        let text = s.line_text(line);
        let col = pos - start;
        let ok = |c: char| c.is_alphanumeric() || "._-/~:\\+%@".contains(c);
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut a = chars.iter().position(|(i, _)| *i >= col).unwrap_or(chars.len());
        let mut b = a;
        while a > 0 && ok(chars[a - 1].1) {
            a -= 1;
        }
        while b < chars.len() && ok(chars[b].1) {
            b += 1;
        }
        chars[a..b].iter().map(|(_, c)| c).collect()
    }

    /// Monitoring (tail -f): reload monitored files that changed.
    pub(crate) fn monitor_tick(&mut self) {
        for i in 0..self.docs.len() {
            if !self.docs[i].monitoring {
                continue;
            }
            let Some(p) = self.docs[i].path.clone() else { continue };
            let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            if mtime.is_some() && mtime != self.docs[i].mtime {
                let prev = self.cur;
                self.switch_to(i);
                self.reload_current(false, None);
                let end = self.sci.length();
                self.sci.goto_pos(end);
                if prev != i && prev < self.docs.len() {
                    self.switch_to(prev);
                }
            }
        }
    }
}

impl App {
    /// Commands added for the remaining Notepad++ features.
    pub(crate) fn run_command_ext(&mut self, id: isize) {
        let mtm = self.mtm;
        match id {
            // ---------------- File ----------------
            FILE_OPEN_FOLDER_AS_WS => {
                if let Some(d) = dialogs::choose_dir(mtm, None) {
                    self.add_workspace_folder(&d);
                }
            }
            FILE_CONTAINING_FOLDER_AS_WS => {
                if let Some(d) = self.current_doc().path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf()) {
                    self.add_workspace_folder(&d);
                }
            }
            FILE_OPEN_DEFAULT_VIEWER => {
                if let Some(p) = self.current_doc().path.clone() {
                    let _ = std::process::Command::new("open").arg(&p).spawn();
                }
            }
            FILE_CLOSEALL_BUT_PINNED => {
                let ids = self.docs.iter().filter(|d| !d.pinned).map(|d| d.id).collect();
                self.close_docs(ids);
            }
            FILE_PRINT => self.print_document(true),
            FILE_PRINT_NOW => self.print_document(false),

            // ---------------- Edit ----------------
            EDIT_BEGIN_END_SELECT | EDIT_BEGIN_END_SELECT_COLUMN => self.begin_end_select(id == EDIT_BEGIN_END_SELECT_COLUMN),
            EDIT_COPY_ALL_NAMES | EDIT_COPY_ALL_PATHS => {
                let mut names: Vec<String> = Vec::new();
                for d in self.docs.iter().chain(self.other.docs.iter()) {
                    names.push(if id == EDIT_COPY_ALL_NAMES { d.display_name() } else { d.full_name() });
                }
                names.dedup();
                self.copy_to_clipboard(&names.join("\n"));
            }
            EDIT_FUNC_COMPLETION | EDIT_PARAM_HINT | EDIT_PARAM_PREV | EDIT_PARAM_NEXT | EDIT_PATH_COMPLETION => self.autocomplete_command(id),
            EDIT_PASTE_HTML | EDIT_PASTE_RTF => {
                let ty = if id == EDIT_PASTE_HTML { "public.html" } else { "public.rtf" };
                let pb = NSPasteboard::generalPasteboard();
                let text = pb
                    .dataForType(&NSString::from_str(ty))
                    .map(|d| String::from_utf8_lossy(&d.to_vec()).to_string())
                    .or_else(|| pb.stringForType(&NSString::from_str(ty)).map(|s| s.to_string()));
                if let Some(t) = text {
                    self.sci.send_str(SCI_REPLACESEL, 0, &t);
                }
            }
            EDIT_COPY_BINARY | EDIT_CUT_BINARY => {
                let (a, b) = self.sci.selection();
                if b > a {
                    let bytes = self.sci.text_bytes(a, b);
                    let pb = NSPasteboard::generalPasteboard();
                    pb.clearContents();
                    let data = NSData::with_bytes(&bytes);
                    pb.setData_forType(Some(&data), &NSString::from_str(BINARY_PB_TYPE));
                    let lossy = String::from_utf8_lossy(&bytes).replace('\0', "");
                    unsafe { pb.setString_forType(&NSString::from_str(&lossy), NSPasteboardTypeString) };
                    if id == EDIT_CUT_BINARY {
                        self.sci.send_str(SCI_REPLACESEL, 0, "");
                    }
                }
            }
            EDIT_PASTE_BINARY => {
                let pb = NSPasteboard::generalPasteboard();
                let bytes = pb.dataForType(&NSString::from_str(BINARY_PB_TYPE)).map(|d| d.to_vec());
                let bytes = bytes.or_else(|| unsafe { pb.stringForType(NSPasteboardTypeString) }.map(|s| s.to_string().into_bytes()));
                if let Some(b) = bytes {
                    self.sci.call(SCI_BEGINUNDOACTION);
                    self.sci.send_str(SCI_REPLACESEL, 0, "");
                    self.sci.send(SCI_ADDTEXT, b.len(), b.as_ptr() as isize);
                    self.sci.call(SCI_ENDUNDOACTION);
                }
            }
            EDIT_OPEN_SELECTED_FOLDER => {
                let sel = self.sci.selected_text();
                let mut p = PathBuf::from(sel.trim());
                if p.is_relative() {
                    if let Some(dir) = self.current_doc().path.as_ref().and_then(|x| x.parent()) {
                        p = dir.join(p);
                    }
                }
                if p.exists() {
                    self.reveal_in_finder(&p);
                }
            }
            EDIT_REDACT => {
                // ⌥ (Shift in Notepad++) redacts with ● instead of █.
                let alt = NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Option);
                let mark = if alt { '●' } else { '█' };
                let s = &self.sci;
                let n = s.call(SCI_GETSELECTIONS) as usize;
                s.call(SCI_BEGINUNDOACTION);
                for i in 0..n {
                    let a = s.send(SCI_GETSELECTIONNSTART, i, 0) as usize;
                    let b = s.send(SCI_GETSELECTIONNEND, i, 0) as usize;
                    if b <= a {
                        continue;
                    }
                    let t = s.text_range(a, b);
                    let red: String = t.chars().map(|c| if c == '\r' || c == '\n' { c } else { mark }).collect();
                    s.send(SCI_SETTARGETRANGE, a, b as isize);
                    s.send_bytes(SCI_REPLACETARGET, red.as_bytes());
                }
                s.call(SCI_ENDUNDOACTION);
            }
            EDIT_CHANGE_SEARCH_ENGINE => {
                let cur = self.settings.search_engine.clone();
                let text = "URL used by \"Search on Internet\"; $(CURRENT_WORD) is replaced by the selection.\n\n\
                            DuckDuckGo: https://duckduckgo.com/?q=$(CURRENT_WORD)\n\
                            Google: https://www.google.com/search?q=$(CURRENT_WORD)\n\
                            Bing: https://www.bing.com/search?q=$(CURRENT_WORD)\n\
                            Wikipedia: https://en.wikipedia.org/wiki/Special:Search?search=$(CURRENT_WORD)";
                if let Some(v) = dialogs::prompt(mtm, "Change Search Engine", text, &cur) {
                    if v.contains("$(CURRENT_WORD)") {
                        self.settings.search_engine = v;
                    }
                }
            }
            _ if (EDIT_MULTISEL_ALL_BASE..EDIT_MULTISEL_ALL_BASE + 4).contains(&id) => self.multi_select((id - EDIT_MULTISEL_ALL_BASE) as u8, true),
            _ if (EDIT_MULTISEL_NEXT_BASE..EDIT_MULTISEL_NEXT_BASE + 4).contains(&id) => self.multi_select((id - EDIT_MULTISEL_NEXT_BASE) as u8, false),
            EDIT_MULTISEL_UNDO => {
                let s = &self.sci;
                if s.call(SCI_GETSELECTIONS) > 1 {
                    let main = s.call(SCI_GETMAINSELECTION) as usize;
                    s.send(SCI_DROPSELECTIONN, main, 0);
                }
            }
            EDIT_MULTISEL_SKIP => {
                let s = &self.sci;
                let main = s.call(SCI_GETMAINSELECTION) as usize;
                let before = s.call(SCI_GETSELECTIONS);
                s.call(SCI_MULTIPLESELECTADDNEXT);
                if s.call(SCI_GETSELECTIONS) > before {
                    s.send(SCI_DROPSELECTIONN, main, 0);
                }
            }
            EDIT_COLUMN_MODE_TIP => dialogs::info(
                mtm,
                "Column Mode Tip",
                "There are 3 ways to switch to column-select mode:\n\n\
                 1. (Keyboard and Mouse) Hold ⌥ (Option) while left-click dragging.\n\n\
                 2. (Keyboard only) Hold ⌥ + Shift while using the arrow keys.\n\n\
                 3. (Keyboard or Mouse) Put the caret at the desired start of column block position, then run \
                 Edit ▸ Begin/End Select in Column Mode; move the caret to the desired end of column block \
                 position, then run Edit ▸ Begin/End Select in Column Mode again.",
            ),
            EDIT_CHAR_PANEL => self.toggle_panel(crate::panels::CHARPANEL),
            EDIT_CLIPBOARD_HISTORY => self.toggle_panel(crate::panels::CLIPBOARD),
            EDIT_READONLY_ALL | EDIT_CLEAR_READONLY_ALL => {
                let ro = id == EDIT_READONLY_ALL;
                for d in self.docs.iter_mut().chain(self.other.docs.iter_mut()) {
                    d.read_only = ro;
                }
                self.sci.send(SCI_SETREADONLY, ro as usize, 0);
                if self.is_split() {
                    self.other.sci.send(SCI_SETREADONLY, ro as usize, 0);
                }
            }
            EDIT_SYSTEM_READONLY => {
                if let Some(p) = self.current_doc().path.clone() {
                    if let Ok(meta) = std::fs::metadata(&p) {
                        let mut perm = meta.permissions();
                        let now = !perm.readonly();
                        #[allow(clippy::permissions_set_readonly_false)]
                        perm.set_readonly(now);
                        if std::fs::set_permissions(&p, perm).is_ok() {
                            self.docs[self.cur].read_only = now;
                            self.sci.send(SCI_SETREADONLY, now as usize, 0);
                        }
                    }
                }
            }

            // ---------------- Search ----------------
            SEARCH_VOLATILE_NEXT | SEARCH_VOLATILE_PREV => self.volatile_find(id == SEARCH_VOLATILE_NEXT),
            SEARCH_INCREMENTAL => self.show_incremental_search(),
            SEARCH_CHANGED_NEXT | SEARCH_CHANGED_PREV => self.goto_change(id == SEARCH_CHANGED_NEXT),
            SEARCH_CLEAR_CHANGE_HISTORY => {
                let r = dialogs::alert(
                    mtm,
                    "Clear Change History",
                    "Clearing the change history also clears the undo history of the document. Continue?",
                    &["Clear", "Cancel"],
                    true,
                );
                if r == 0 {
                    self.sci.send(SCI_SETCHANGEHISTORY, 0, 0);
                    self.sci.call(SCI_EMPTYUNDOBUFFER);
                    let flags = if self.settings.show_change_history { SC_CHANGE_HISTORY_ENABLED | SC_CHANGE_HISTORY_MARKERS } else { 0 };
                    self.sci.send(SCI_SETCHANGEHISTORY, flags as usize, 0);
                }
            }
            SEARCH_BOOKMARK_PASTE => {
                let clip = unsafe { NSPasteboard::generalPasteboard().stringForType(NSPasteboardTypeString) }.map(|s| s.to_string());
                let Some(clip) = clip else { return };
                let s = &self.sci;
                let mut lines = Vec::new();
                let mut line = 0isize;
                loop {
                    let l = s.send(SCI_MARKERNEXT, line as usize, 1 << MARK_BOOKMARK);
                    if l < 0 {
                        break;
                    }
                    lines.push(l as usize);
                    line = l + 1;
                }
                s.call(SCI_BEGINUNDOACTION);
                for &l in lines.iter().rev() {
                    let a = s.line_start(l);
                    let b = s.line_end(l);
                    s.send(SCI_SETTARGETRANGE, a, b as isize);
                    s.send_bytes(SCI_REPLACETARGET, clip.trim_end_matches(['\r', '\n']).as_bytes());
                }
                s.call(SCI_ENDUNDOACTION);
            }
            SEARCH_FIND_CHAR_RANGE => self.find_char_range(),
            _ if (SEARCH_MARK_ONE_BASE + 1..=SEARCH_MARK_ONE_BASE + 5).contains(&id) => {
                let s = &self.sci;
                let (mut a, mut b) = s.selection();
                if a == b {
                    a = s.send(SCI_WORDSTARTPOSITION, a, 1) as usize;
                    b = s.send(SCI_WORDENDPOSITION, b, 1) as usize;
                }
                if b > a {
                    s.send(SCI_SETINDICATORCURRENT, indic_mark_style((id - SEARCH_MARK_ONE_BASE) as usize), 0);
                    s.send(SCI_INDICATORFILLRANGE, a, (b - a) as isize);
                }
            }
            _ if (SEARCH_JUMP_UP_BASE..=SEARCH_JUMP_UP_BASE + 5).contains(&id) => self.jump_to_style((id - SEARCH_JUMP_UP_BASE) as usize, false),
            _ if (SEARCH_JUMP_DOWN_BASE..=SEARCH_JUMP_DOWN_BASE + 5).contains(&id) => self.jump_to_style((id - SEARCH_JUMP_DOWN_BASE) as usize, true),
            _ if (SEARCH_COPY_STYLED_BASE..=SEARCH_COPY_STYLED_BASE + 6).contains(&id) => {
                let n = (id - SEARCH_COPY_STYLED_BASE) as usize;
                let inds: Vec<usize> = match n {
                    0 => (1..=5).map(indic_mark_style).collect(),
                    6 => vec![INDIC_FOUND],
                    k => vec![indic_mark_style(k)],
                };
                let mut ranges = Vec::new();
                for ind in inds {
                    ranges.extend(self.indicator_ranges(ind));
                }
                ranges.sort();
                let eol = self.docs[self.cur].eol.as_str();
                let text: Vec<String> = ranges.iter().map(|&(a, b)| self.sci.text_range(a, b)).collect();
                if !text.is_empty() {
                    self.copy_to_clipboard(&text.join(eol));
                }
            }

            // ---------------- View ----------------
            VIEW_POSTIT => self.toggle_postit(),
            VIEW_DISTRACTION_FREE => self.toggle_distraction_free(),
            _ if (VIEW_IN_BROWSER_BASE..VIEW_IN_BROWSER_BASE + 4).contains(&id) => {
                if let Some(p) = self.current_doc().path.clone() {
                    let app = ["Safari", "Google Chrome", "Firefox", "Microsoft Edge"][(id - VIEW_IN_BROWSER_BASE) as usize];
                    let ok = std::process::Command::new("open").arg("-a").arg(app).arg(&p).status().map(|s| s.success()).unwrap_or(false);
                    if !ok {
                        dialogs::info(mtm, "View Current File in", &format!("{app} could not be launched."));
                    }
                }
            }
            VIEW_SHOW_NPC => {
                self.settings.show_npc = !self.settings.show_npc;
                self.apply_view_settings();
            }
            VIEW_SHOW_CC => {
                self.settings.show_cc_unicode_eol = !self.settings.show_cc_unicode_eol;
                self.apply_view_settings();
            }
            VIEW_WRAP_SYMBOL => {
                self.settings.show_wrap_symbol = !self.settings.show_wrap_symbol;
                self.apply_view_settings();
            }
            VIEW_ZOOM_SYNC => self.settings.zoom_sync = !self.settings.zoom_sync,
            VIEW_MOVE_OTHER => self.move_to_other_view(false),
            VIEW_CLONE_OTHER => self.move_to_other_view(true),
            VIEW_MOVE_NEW_INSTANCE | VIEW_OPEN_NEW_INSTANCE => self.open_in_new_instance(id == VIEW_MOVE_NEW_INSTANCE),
            _ if (VIEW_TAB_N_BASE + 1..=VIEW_TAB_N_BASE + 9).contains(&id) => {
                let i = (id - VIEW_TAB_N_BASE - 1) as usize;
                if i < self.docs.len() {
                    self.switch_to(i);
                }
            }
            VIEW_TAB_FIRST => self.switch_to(0),
            VIEW_TAB_LAST => {
                let n = self.docs.len() - 1;
                self.switch_to(n);
            }
            VIEW_TAB_MOVE_START => self.move_tab(self.cur, 0),
            VIEW_TAB_MOVE_END => {
                let n = self.docs.len() - 1;
                self.move_tab(self.cur, n);
            }
            _ if (VIEW_TAB_COLOR_BASE..=VIEW_TAB_COLOR_BASE + 5).contains(&id) => {
                let c = (id - VIEW_TAB_COLOR_BASE) as u8;
                self.docs[self.cur].tab_color = if c == 0 { None } else { Some(c) };
            }
            VIEW_TAB_PIN => {
                let pinned = !self.docs[self.cur].pinned;
                self.docs[self.cur].pinned = pinned;
                // Pinned tabs stay at the front.
                let n_pinned = self.docs.iter().filter(|d| d.pinned).count();
                let to = if pinned { n_pinned - 1 } else { n_pinned };
                let from = self.cur;
                if from != to && to < self.docs.len() {
                    self.move_tab(from, to);
                }
            }
            VIEW_FOCUS_OTHER => self.focus_other_view(),
            VIEW_HIDE_LINES => self.hide_lines(),
            _ if (VIEW_PANEL_BASE..VIEW_PANEL_BASE + 9).contains(&id) => {
                let pid = crate::panels::PANEL_IDS[(id - VIEW_PANEL_BASE) as usize];
                self.toggle_panel(pid);
            }
            VIEW_SYNC_V => {
                self.sync_v = !self.sync_v;
                self.reset_scroll_tracking();
            }
            VIEW_SYNC_H => {
                self.sync_h = !self.sync_h;
                self.reset_scroll_tracking();
            }
            VIEW_RTL | VIEW_LTR => {
                let mode = if id == VIEW_RTL { SC_BIDIRECTIONAL_R2L } else { SC_BIDIRECTIONAL_DISABLED };
                self.sci.send(SCI_SETBIDIRECTIONAL, mode as usize, 0);
            }
            VIEW_MONITOR => {
                let d = &mut self.docs[self.cur];
                if d.path.is_none() {
                    return;
                }
                d.monitoring = !d.monitoring;
                let on = d.monitoring;
                // Notepad++ makes a monitored document read-only.
                self.sci.send(SCI_SETREADONLY, (on || self.docs[self.cur].read_only) as usize, 0);
                if on {
                    self.reload_current(false, None);
                    let end = self.sci.length();
                    self.sci.goto_pos(end);
                }
            }

            // ---------------- Settings ----------------
            SETTINGS_STYLE_CONFIG => self.show_style_configurator(),
            SETTINGS_PRINT => self.show_print_settings(),
            SETTINGS_SHORTCUT_MAPPER => self.show_shortcut_mapper(),
            SETTINGS_UDL => self.show_udl_dialog(),
            SETTINGS_IMPORT_PLUGIN => self.import_plugins(),
            SETTINGS_IMPORT_THEME => self.import_files("themes", "Import style theme(s)", "The theme(s) will be listed in Settings ▸ Style Theme after a restart."),
            SETTINGS_IMPORT_UDL => {
                self.import_files("userDefineLangs", "Import User Defined Language(s)", "");
                self.reload_udls();
            }
            SETTINGS_EDIT_CONTEXT_MENU => {
                let p = crate::context_menu::ensure_user_file();
                self.open_paths(&[p]);
                self.set_status_message("contextMenu.xml changes apply at the next right-click in the editor");
            }
            SETTINGS_OPEN_PLUGINS_DIR => {
                let d = crate::plugins_host::plugins_dir();
                let _ = std::fs::create_dir_all(&d);
                let _ = std::process::Command::new("open").arg(&d).spawn();
            }

            // ---------------- Tools ----------------
            _ if (TOOL_HASH_BASE..TOOL_HASH_BASE + 12).contains(&id) => {
                let n = (id - TOOL_HASH_BASE) as usize;
                self.hash_tool(n / 3, n % 3);
            }

            // ---------------- Macro / Run ----------------
            MACRO_SAVE => self.save_macro(),
            MACRO_DELETE => self.delete_macro(),
            _ if (MACRO_SAVED_BASE..MACRO_SAVED_BASE + 100).contains(&id) => self.play_saved_macro((id - MACRO_SAVED_BASE) as usize),
            RUN_RUN => self.run_dialog(),
            RUN_MANAGE => self.manage_run_commands(),
            _ if (RUN_SAVED_BASE..RUN_SAVED_BASE + 100).contains(&id) => {
                if let Some(c) = self.settings.run_commands.get((id - RUN_SAVED_BASE) as usize).cloned() {
                    self.run_user_command(&c.command);
                }
            }
            _ if (LANG_UDL_BASE..LANG_UDL_BASE + 1000).contains(&id) => self.set_udl_by_index((id - LANG_UDL_BASE) as usize),
            LANG_UDL_FOLDER => {
                let d = crate::config::config_dir().join("userDefineLangs");
                let _ = std::fs::create_dir_all(&d);
                let _ = std::process::Command::new("open").arg(&d).spawn();
            }

            // ---------------- Window ----------------
            _ if (WINDOW_SORT_BASE..WINDOW_SORT_BASE + 10).contains(&id) => self.sort_tabs((id - WINDOW_SORT_BASE) as u8),
            WINDOW_WINDOWS => self.show_windows_dialog(),
            WINDOW_RECENT => {
                if let Some(id) = self.mru.iter().rev().nth(1).copied() {
                    if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                        self.switch_to(i);
                    }
                }
            }

            // ---------------- Help ----------------
            HELP_CMDLINE => dialogs::info(mtm, "Command Line Arguments", crate::cmdline::HELP),
            HELP_MANUAL => self.open_url("https://npp-user-manual.org/"),
            HELP_FORUM => self.open_url("https://community.notepad-plus-plus.org/"),
            HELP_DEBUG_INFO => self.debug_info(),
            _ if crate::cmd::is_panel_command(id) => self.panel_command(id),
            _ if (INCSEARCH_BASE..INCSEARCH_BASE + 20).contains(&id) => self.incremental_search_command(id),
            _ => {}
        }
    }

    /// Plugins menu and the other menus whose items come from settings.
    pub(crate) fn build_dynamic_main_menus(&mut self) {
        let mtm = self.mtm;
        let pm = self.menus.plugins.clone();
        pm.removeAllItems();
        crate::plugins_host::build_menu(mtm, &pm);
        if crate::plugins_host::count() > 0 {
            pm.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
        }
        pm.addItem(&crate::menu::make_item(mtm, "Open Plugins Folder…", SETTINGS_OPEN_PLUGINS_DIR, "", Default::default()));
        pm.addItem(&crate::menu::make_item(mtm, "Import Plugin(s)…", SETTINGS_IMPORT_PLUGIN, "", Default::default()));
        let run = self.menus.run.clone();
        self.fill_run_menu(&run);
        let mac = self.menus.macros.clone();
        self.fill_macro_menu(&mac);
        let udl = self.menus.udl.clone();
        self.fill_udl_menu(&udl);
        self.apply_shortcuts();
        crate::localization::refresh_menu(&self.menus.bar);
    }

    /// Settings ▸ Preferences ▸ Localization (nativeLang files).
    pub(crate) fn apply_ui_language(&mut self) {
        let tr = crate::localization::load(&self.settings.ui_language);
        crate::localization::apply_to_menu(&self.menus.bar, tr.as_ref());
        crate::plugins_host::notify(crate::plugins::nppm::NPPN_NATIVELANGCHANGED, 0);
    }

    pub(crate) fn fill_run_menu(&self, menu: &objc2_app_kit::NSMenu) {
        let mtm = self.mtm;
        menu.removeAllItems();
        menu.addItem(&crate::menu::make_item(mtm, "Run…", RUN_RUN, "\u{F708}", Default::default()));
        menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
        for (i, c) in self.settings.run_commands.iter().enumerate() {
            let (k, m) = crate::shortcuts::parse_shortcut(&c.shortcut).unwrap_or_default();
            menu.addItem(&crate::menu::make_item(mtm, &c.name, RUN_SAVED_BASE + i as isize, &k, crate::menu::Mods(m)));
        }
        if !self.settings.run_commands.is_empty() {
            menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
        }
        menu.addItem(&crate::menu::make_item(mtm, "Modify Shortcut/Delete Command…", RUN_MANAGE, "", Default::default()));
    }

    pub(crate) fn fill_macro_menu(&self, menu: &objc2_app_kit::NSMenu) {
        let mtm = self.mtm;
        // The first 7 items (commands + separator) are static.
        while menu.numberOfItems() > 7 {
            menu.removeItemAtIndex(7);
        }
        for (i, m) in self.settings.macros.iter().enumerate() {
            let (k, md) = crate::shortcuts::parse_shortcut(&m.shortcut).unwrap_or_default();
            menu.addItem(&crate::menu::make_item(mtm, &m.name, MACRO_SAVED_BASE + i as isize, &k, crate::menu::Mods(md)));
        }
    }

    /// Edit ▸ Begin/End Select (in Column Mode).
    fn begin_end_select(&mut self, column: bool) {
        let pos = self.sci.current_pos();
        match self.begin_select.take() {
            None => {
                self.begin_select = Some((pos, column));
                self.set_status_message("Begin/End Select: start position set");
            }
            Some((start, col)) => {
                if col || column {
                    self.sci.send(SCI_SETSELECTIONMODE, SC_SEL_RECTANGLE as usize, 0);
                    self.sci.send(SCI_SETRECTANGULARSELECTIONANCHOR, start, 0);
                    self.sci.send(SCI_SETRECTANGULARSELECTIONCARET, pos, 0);
                } else {
                    self.sci.set_sel(start, pos);
                }
            }
        }
    }

    /// Multi-select All / Next (flags: 0 ignore case & whole word,
    /// 1 match case, 2 whole word, 3 match case & whole word).
    fn multi_select(&mut self, flags: u8, all: bool) {
        let s = &self.sci;
        let (a, b) = s.selection();
        if a == b {
            let ws = s.send(SCI_WORDSTARTPOSITION, a, 1) as usize;
            let we = s.send(SCI_WORDENDPOSITION, a, 1) as usize;
            if we <= ws {
                return;
            }
            s.set_sel(ws, we);
            if !all {
                return;
            }
        }
        let mut sf = 0;
        if flags == 1 || flags == 3 {
            sf |= SCFIND_MATCHCASE;
        }
        if flags != 1 {
            sf |= SCFIND_WHOLEWORD;
        }
        if flags == 0 {
            sf = SCFIND_WHOLEWORD;
        }
        s.send(SCI_SETSEARCHFLAGS, sf as usize, 0);
        s.call(SCI_TARGETWHOLEDOCUMENT);
        if all {
            s.call(SCI_MULTIPLESELECTADDEACH);
        } else {
            s.call(SCI_MULTIPLESELECTADDNEXT);
        }
        let main = s.call(SCI_GETMAINSELECTION) as usize;
        let caret = s.send(SCI_GETSELECTIONNCARET, main, 0) as usize;
        s.send(SCI_SCROLLRANGE, caret, caret as isize);
    }

    /// Search ▸ Find (Volatile) Next/Previous: the selection or word, case
    /// sensitive, without touching the Find history.
    fn volatile_find(&mut self, forward: bool) {
        let word = self.selection_or_word();
        if word.is_empty() {
            return;
        }
        let s = &self.sci;
        let (a, b) = s.selection();
        let len = s.length();
        s.send(SCI_SETSEARCHFLAGS, SCFIND_MATCHCASE as usize, 0);
        let try_range = |from: usize, to: usize| {
            s.send(SCI_SETTARGETRANGE, from, to as isize);
            s.send_bytes(SCI_SEARCHINTARGET, word.as_bytes())
        };
        let mut r = if forward { try_range(b, len) } else { try_range(a, 0) };
        if r < 0 {
            r = if forward { try_range(0, len) } else { try_range(len, 0) };
        }
        if r >= 0 {
            let e = s.call(SCI_GETTARGETEND) as usize;
            s.set_sel(r as usize, e);
            s.send(SCI_SCROLLRANGE, r as usize, e as isize);
        }
    }

    /// Search ▸ Change History ▸ Go to Next/Previous Change.
    fn goto_change(&mut self, next: bool) {
        let s = &self.sci;
        let mask = (1 << SC_MARKNUM_HISTORY_REVERTED_TO_ORIGIN) | (1 << SC_MARKNUM_HISTORY_SAVED) | (1 << SC_MARKNUM_HISTORY_MODIFIED) | (1 << SC_MARKNUM_HISTORY_REVERTED_TO_MODIFIED);
        let lines = s.line_count();
        let cur = s.line_from_pos(s.current_pos());
        let marked = |l: usize| s.send(SCI_MARKERGET, l, 0) & mask != 0;
        let target = if next {
            // Skip the rest of the current block, then find the next one.
            let mut l = cur;
            while l < lines && marked(l) {
                l += 1;
            }
            let n = s.send(SCI_MARKERNEXT, l, mask);
            if n >= 0 {
                Some(n as usize)
            } else {
                let n = s.send(SCI_MARKERNEXT, 0, mask);
                (n >= 0).then_some(n as usize)
            }
        } else {
            let mut l = cur as isize;
            while l >= 0 && marked(l as usize) {
                l -= 1;
            }
            let p = if l >= 0 { s.send(SCI_MARKERPREVIOUS, l as usize, mask) } else { -1 };
            let p = if p >= 0 { p } else { s.send(SCI_MARKERPREVIOUS, lines, mask) };
            // Go to the start of that block.
            (p >= 0).then(|| {
                let mut b = p as usize;
                while b > 0 && marked(b - 1) {
                    b -= 1;
                }
                b
            })
        };
        if let Some(l) = target {
            s.send(SCI_ENSUREVISIBLEENFORCEPOLICY, l, 0);
            s.goto_pos(s.line_start(l));
        }
    }

    /// Search ▸ Find characters in range.
    fn find_char_range(&mut self) {
        let Some(v) = dialogs::prompt(
            self.mtm,
            "Find characters in range",
            "Range of byte values to find, e.g. \"128-255\" (non-ASCII) or \"0-127\" (ASCII). Prefix with \"-\" to search backwards.",
            &self.find_char_range_last,
        ) else {
            return;
        };
        self.find_char_range_last = v.clone();
        let (back, spec) = match v.trim().strip_prefix('-') {
            Some(r) => (true, r.to_string()),
            None => (false, v.trim().to_string()),
        };
        let mut it = spec.split('-').map(|x| x.trim().parse::<u32>());
        let (Some(Ok(lo)), Some(Ok(hi))) = (it.next(), it.next()) else {
            dialogs::info(self.mtm, "Find characters in range", "Please enter a range such as 128-255.");
            return;
        };
        let s = &self.sci;
        let text = s.text();
        let bytes = text.as_bytes();
        let (a, b) = s.selection();
        // A UTF-8 character is "in range" by its code point.
        let found = if !back {
            text.char_indices().find(|(i, c)| *i >= b && (lo..=hi).contains(&(*c as u32))).or_else(|| text.char_indices().find(|(_, c)| (lo..=hi).contains(&(*c as u32))))
        } else {
            text.char_indices().rev().find(|(i, c)| *i < a && (lo..=hi).contains(&(*c as u32))).or_else(|| text.char_indices().rev().find(|(_, c)| (lo..=hi).contains(&(*c as u32))))
        };
        let _ = bytes;
        match found {
            Some((i, c)) => {
                s.set_sel(i, i + c.len_utf8());
                s.send(SCI_SCROLLRANGE, i, (i + c.len_utf8()) as isize);
            }
            None => self.set_status_message("Find characters in range: not found"),
        }
    }

    /// (start, end) of every range of indicator `ind`.
    pub(crate) fn indicator_ranges(&self, ind: usize) -> Vec<(usize, usize)> {
        let s = &self.sci;
        let len = s.length();
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos < len {
            if s.send(SCI_INDICATORVALUEAT, ind, pos as isize) != 0 {
                let end = s.send(SCI_INDICATOREND, ind, pos as isize) as usize;
                let end = if end <= pos { len } else { end };
                out.push((pos, end));
                pos = end;
            } else {
                let next = s.send(SCI_INDICATOREND, ind, pos as isize) as usize;
                if next <= pos {
                    break;
                }
                pos = next;
            }
        }
        out
    }

    /// Search ▸ Jump Up/Down: style n (0 = Find Mark Style).
    fn jump_to_style(&mut self, n: usize, down: bool) {
        let ind = if n == 0 { INDIC_FOUND } else { indic_mark_style(n) };
        let ranges = self.indicator_ranges(ind);
        if ranges.is_empty() {
            return;
        }
        let (a, b) = self.sci.selection();
        let target = if down {
            ranges.iter().find(|r| r.0 >= b).or(ranges.first())
        } else {
            ranges.iter().rev().find(|r| r.1 <= a).or(ranges.last())
        };
        if let Some(&(x, y)) = target {
            self.sci.set_sel(x, y);
            self.sci.send(SCI_SCROLLRANGE, x, y as isize);
        }
    }

    /// View ▸ Hide Lines: hide the selected lines; a marker on the line
    /// above shows them again when clicked.
    fn hide_lines(&mut self) {
        let s = &self.sci;
        let (a, b) = s.selection();
        let first = s.line_from_pos(a);
        let mut last = s.line_from_pos(b);
        if last > first && b == s.line_start(last) {
            last -= 1;
        }
        if first == 0 {
            // Keep the first line visible to carry the marker.
            if last == 0 {
                return;
            }
            s.send(SCI_HIDELINES, 1, last as isize);
            s.send(SCI_MARKERADD, 0, MARK_HIDDEN as isize);
        } else {
            s.send(SCI_HIDELINES, first, last as isize);
            s.send(SCI_MARKERADD, first - 1, MARK_HIDDEN as isize);
        }
    }

    /// Show the lines hidden below `line` (click on the hidden-lines marker).
    pub(crate) fn show_hidden_after(&mut self, line: usize) -> bool {
        let s = &self.sci;
        if s.send(SCI_MARKERGET, line, 0) & (1 << MARK_HIDDEN) == 0 {
            return false;
        }
        let mut l = line + 1;
        while l < s.line_count() && s.send(SCI_GETLINEVISIBLE, l, 0) == 0 {
            l += 1;
        }
        if l > line + 1 {
            s.send(SCI_SHOWLINES, line + 1, (l - 1) as isize);
        }
        s.send(SCI_MARKERDELETE, line, MARK_HIDDEN as isize);
        true
    }

    fn toggle_postit(&mut self) {
        match self.postit.take() {
            Some(p) => {
                self.window.setStyleMask(p.mask);
                self.settings.show_tab_bar = p.tab;
                self.settings.show_status_bar = p.status;
                self.set_always_on_top(false);
            }
            None => {
                self.postit = Some(PostIt { mask: self.window.styleMask(), tab: self.settings.show_tab_bar, status: self.settings.show_status_bar });
                self.settings.show_tab_bar = false;
                self.settings.show_status_bar = false;
                self.window.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::Resizable);
                self.window.setMovableByWindowBackground(true);
                self.set_always_on_top(true);
            }
        }
        self.layout();
        self.window.makeKeyAndOrderFront(None);
    }

    fn toggle_distraction_free(&mut self) {
        self.distraction_free = !self.distraction_free;
        let full = self.window.styleMask().contains(NSWindowStyleMask::FullScreen);
        if self.distraction_free != full {
            self.window.toggleFullScreen(None);
        }
        let w = self.window.frame().size.width;
        let m = if self.distraction_free { (w / 6.0) as isize } else { 4 };
        for s in [&self.sci, &self.other.sci] {
            s.send(SCI_SETMARGINLEFT, 0, m);
            s.send(SCI_SETMARGINRIGHT, 0, m);
        }
        self.layout();
    }

    fn open_in_new_instance(&mut self, mov: bool) {
        let Some(p) = self.current_doc().path.clone() else {
            dialogs::info(self.mtm, "New Instance", "Please save the document first.");
            return;
        };
        if mov && self.is_dirty(self.cur) && !self.save_doc(self.cur) {
            return;
        }
        let exe = std::env::current_exe().unwrap_or_default();
        let line = self.sci.line_from_pos(self.sci.current_pos()) + 1;
        let _ = std::process::Command::new(exe).arg("-multiInst").arg("-nosession").arg(format!("-n{line}")).arg(&p).spawn();
        if mov {
            self.close_doc_silently(self.cur);
        }
    }

    /// Window ▸ Sort By.
    pub(crate) fn sort_tabs(&mut self, k: u8) {
        let cur_id = self.docs[self.cur].id;
        self.save_view_state();
        let lens: std::collections::HashMap<u64, usize> = (0..self.docs.len()).map(|i| (self.docs[i].id, self.doc_length(i))).collect();
        let ext = |d: &crate::app::Doc| d.path.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mtime = |d: &crate::app::Doc| d.mtime.unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let (pinned, mut rest): (Vec<crate::app::Doc>, Vec<crate::app::Doc>) = self.docs.drain(..).partition(|d| d.pinned);
        match k {
            0 | 1 => rest.sort_by_key(|d| d.display_name().to_lowercase()),
            2 | 3 => rest.sort_by_key(|d| d.full_name().to_lowercase()),
            4 | 5 => rest.sort_by_key(|d| (ext(d), d.display_name().to_lowercase())),
            6 | 7 => rest.sort_by_key(|d| lens.get(&d.id).copied().unwrap_or(0)),
            _ => rest.sort_by_key(mtime),
        }
        if k % 2 == 1 {
            rest.reverse();
        }
        self.docs = pinned;
        self.docs.extend(rest);
        self.cur = self.docs.iter().position(|d| d.id == cur_id).unwrap_or(0);
        self.refresh_chrome();
    }

    /// Length of document `i` (switching documents only when needed).
    pub(crate) fn doc_length(&mut self, i: usize) -> usize {
        if i == self.cur {
            return self.sci.length();
        }
        let shown = self.sci.call(SCI_GETDOCPOINTER);
        self.sci.send(SCI_SETDOCPOINTER, 0, self.docs[i].sci_doc);
        let n = self.sci.length();
        self.sci.send(SCI_SETDOCPOINTER, 0, shown);
        let st = self.docs[self.cur].state;
        self.sci.set_sel(st.anchor, st.caret);
        self.sci.send(SCI_SETFIRSTVISIBLELINE, st.first_line, 0);
        n
    }

    fn hash_tool(&mut self, algo: usize, kind: usize) {
        let name = HASH_NAMES[algo];
        let mtm = self.mtm;
        match kind {
            0 => {
                let Some((text, per_line)) = dialogs::hash_input(mtm, &format!("Generate {name} digest"), "Text:") else { return };
                let out = if per_line {
                    text.lines().map(|l| format!("{}  {}", hash_hex(algo, l.as_bytes()), l)).collect::<Vec<_>>().join("\n")
                } else {
                    hash_hex(algo, text.as_bytes())
                };
                if dialogs::alert(mtm, &format!("{name} digest"), &out, &["Copy to Clipboard", "Close"], false) == 0 {
                    self.copy_to_clipboard(&out);
                }
            }
            1 => {
                let files = dialogs::open_files(mtm, None);
                if files.is_empty() {
                    return;
                }
                let out: Vec<String> = files
                    .iter()
                    .map(|f| match std::fs::read(f) {
                        Ok(b) => format!("{}  {}", hash_hex(algo, &b), f.display()),
                        Err(e) => format!("{}: {e}", f.display()),
                    })
                    .collect();
                let out = out.join("\n");
                if dialogs::alert(mtm, &format!("{name} digest from files"), &out, &["Copy to Clipboard", "Close"], false) == 0 {
                    self.copy_to_clipboard(&out);
                }
            }
            _ => {
                let (a, b) = self.sci.selection();
                if b > a {
                    let bytes = self.sci.text_bytes(a, b);
                    self.copy_to_clipboard(&hash_hex(algo, &bytes));
                    self.set_status_message(&format!("{name} digest copied to the clipboard"));
                }
            }
        }
    }

    fn import_plugins(&mut self) {
        let files = dialogs::open_files(self.mtm, None);
        let dir = crate::plugins_host::plugins_dir();
        let mut done = Vec::new();
        for f in files {
            if f.extension().map(|e| e != "dylib").unwrap_or(true) {
                continue;
            }
            let Some(stem) = f.file_stem().map(|s| s.to_string_lossy().to_string()) else { continue };
            let target = dir.join(&stem);
            if std::fs::create_dir_all(&target).is_ok() && std::fs::copy(&f, target.join(format!("{stem}.dylib"))).is_ok() {
                done.push(stem);
            }
        }
        if !done.is_empty() {
            dialogs::info(self.mtm, "Import plugin(s)", &format!("Imported: {}\n\nRestart Rusty Notepad to load them.", done.join(", ")));
        }
    }

    fn import_files(&mut self, sub: &str, title: &str, note: &str) {
        let files = dialogs::open_files(self.mtm, None);
        let dir = crate::config::config_dir().join(sub);
        let _ = std::fs::create_dir_all(&dir);
        let mut n = 0;
        for f in files {
            if let Some(name) = f.file_name() {
                if std::fs::copy(&f, dir.join(name)).is_ok() {
                    n += 1;
                }
            }
        }
        if n > 0 && !note.is_empty() {
            dialogs::info(self.mtm, title, &format!("{n} file(s) imported.\n\n{note}"));
        }
    }

    fn debug_info(&mut self) {
        let os = std::process::Command::new("sw_vers").arg("-productVersion").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        let plugins = crate::plugins_host::names();
        let info = format!(
            "Rusty Notepad v{} ({} build)\nBuilt from Notepad++ 8.9.9.1 sources\nScintilla {} / Lexilla {}\nPath: {}\nSettings: {}\nOS: macOS {} ({})\nPlugins: {}",
            env!("CARGO_PKG_VERSION"),
            if cfg!(debug_assertions) { "debug" } else { "release" },
            include_str!("../vendor/scintilla/version.txt").trim(),
            include_str!("../vendor/lexilla/version.txt").trim(),
            std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
            crate::config::config_dir().display(),
            os,
            std::env::consts::ARCH,
            if plugins.is_empty() { "none".to_string() } else { plugins.join(", ") }
        );
        if dialogs::alert(self.mtm, "Debug Info", &info, &["Copy debug info into clipboard", "OK"], false) == 0 {
            self.copy_to_clipboard(&info);
        }
    }

    /// Function List entries (name, class, position) for the current document.
    /// `None` when no parser exists for the document's language.
    pub(crate) fn function_entries(&mut self) -> Option<Vec<(String, Option<String>, usize)>> {
        thread_local! {
            static PARSERS: crate::functionlist::FunctionParsers = crate::functionlist::FunctionParsers::load();
        }
        let d = self.current_doc();
        let (udl, lang) = (d.udl.clone(), d.lang.clone());
        let text = self.sci.text();
        let entries = PARSERS.with(|p| match &udl {
            Some(u) => p.parse_udl(u, &text),
            None => p.parse(&lang, &text),
        })?;
        Some(entries.into_iter().map(|e| (e.name, e.class_name, e.pos)).collect())
    }
}
