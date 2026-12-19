//! Hex editor integration (View ▸ Hex Editor): switching a document
//! between its text and its bytes, opening binary files as bytes, saving,
//! reloading, the status bar, Find / Go To in bytes, and which commands
//! apply while a document is shown in hex.
//!
//! A document in hex mode keeps its bytes in `Doc::hex` (shared with a clone
//! in the other view); its Scintilla text is left as it was and brought up
//! to date from the bytes when the document goes back to text.

use crate::app::{App, Doc};
use crate::cmd::*;
use crate::dialogs;
use crate::encoding::{self, TextEncoding};
use crate::hexedit::HexDoc;
use crate::hexview::SharedHex;
use crate::scintilla_consts::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Bytes looked at to decide whether a file is binary.
const SNIFF: usize = 8192;

/// A file whose start has a NUL byte (and isn't UTF-16) is binary data.
pub fn is_binary(head: &[u8]) -> bool {
    let enc = encoding::detect_encoding(head);
    encoding::looks_binary(head, enc)
}

impl Doc {
    pub fn hex_doc(&self) -> Option<std::cell::Ref<'_, HexDoc>> {
        self.hex.as_ref().map(|h| h.borrow())
    }

    pub fn hex_modified(&self) -> bool {
        self.hex.as_ref().is_some_and(|h| h.borrow().is_modified())
    }
}

impl App {
    /// The current document's bytes, when it is shown in hex.
    pub fn cur_hex(&self) -> Option<SharedHex> {
        self.docs.get(self.cur).and_then(|d| d.hex.clone())
    }

    /// Point both views' hex editors at their documents, show the hex
    /// editor or Scintilla in each, and focus the hex editor when it is
    /// the active view's.
    pub fn sync_hex_view(&mut self) {
        let other = self.other.docs.get(self.other.cur).and_then(|d| d.hex.clone());
        let cur = self.cur_hex();
        if let Some(h) = &cur {
            h.borrow_mut().read_only = self.docs[self.cur].read_only;
        }
        let same = |v: &crate::hexview::HexView, h: &Option<SharedHex>| match (v.doc(), h) {
            (Some(a), Some(b)) => Rc::ptr_eq(&a, b),
            (None, None) => true,
            _ => false,
        };
        if !same(&self.hex_view, &cur) {
            self.hex_view.set_doc(cur.clone());
        }
        if !same(&self.other.hex_view, &other) {
            self.other.hex_view.set_doc(other);
        }
        self.apply_hex_look();
        self.layout();
        if cur.is_some() {
            self.window.makeFirstResponder(Some(&self.hex_view));
            self.hex_view.reveal_caret();
        } else if self.window.firstResponder().is_some_and(|r| std::ptr::eq(&*r as *const _ as *const u8, &*self.hex_view as *const _ as *const u8)) {
            // The hex view just went away: typing goes to the text again.
            self.window.makeFirstResponder(Some(&self.sci.view));
        }
    }

    /// The hex editors use the editor font and the theme's colours.
    pub fn apply_hex_look(&self) {
        let t = &self.theme;
        let g = |name: &str| t.global(name);
        let fg = t.default_fg();
        let bg = t.default_bg();
        let dim = g("Line number margin").and_then(|s| s.fg).unwrap_or(0x808080);
        let sel = g("Selected text colour").and_then(|s| s.bg).unwrap_or(if t.is_dark() { 0x264F78 } else { 0xC0D8F0 });
        let line = g("Current line background colour").and_then(|s| s.bg).unwrap_or(bg);
        let caret = g("Caret colour").and_then(|s| s.fg).unwrap_or(fg);
        let size = self.settings.font_size as f64 * (1.0 + self.settings.zoom as f64 / 10.0).max(0.5);
        for v in [&self.hex_view, &self.other.hex_view] {
            v.set_look(&self.settings.font_name, size, fg, bg, dim, sel, line, caret);
        }
    }

    /// The hex editor changed something (from `HexView`).
    pub fn hex_changed(&mut self, modified: bool) {
        self.update_status();
        if modified {
            self.refresh_chrome();
            // A clone in the other view shows the same bytes.
            self.other.hex_view.setNeedsDisplay(true);
            self.hex_view.setNeedsDisplay(true);
        }
    }

    /// View ▸ Hex Editor.
    pub fn toggle_hex(&mut self) {
        if self.cur_hex().is_some() {
            self.leave_hex();
        } else {
            self.enter_hex();
        }
    }

    /// Show the current document as bytes: the file's own bytes when the
    /// text is unchanged, otherwise the text encoded as it would be saved.
    pub fn enter_hex(&mut self) {
        let i = self.cur;
        let d = &self.docs[i];
        let enc = d.encoding;
        let from_file = d.path.as_ref().filter(|p| p.is_file() && !self.is_dirty(i)).cloned();
        let bytes = match from_file {
            Some(p) => match std::fs::read(&p) {
                Ok(b) => b,
                Err(e) => {
                    dialogs::info(self.mtm, "Hex Editor", &format!("{}: {e}", p.display()));
                    return;
                }
            },
            None => {
                let text = self.sci.text_cow();
                if encoding::has_unmappable(&text, enc) {
                    drop(text);
                    let r = dialogs::alert(
                        self.mtm,
                        "Hex Editor",
                        &format!("Some characters cannot be represented in {} and will be shown replaced. Show the bytes anyway?", enc.display_name()),
                        &["Show", "Cancel"],
                        true,
                    );
                    if r != 0 {
                        return;
                    }
                }
                let mut out = Vec::with_capacity(self.sci.length() + 4);
                let _ = encoding::write_encoded(&mut out, &self.sci.text_cow(), enc);
                out
            }
        };
        // Caret on the same byte (when the text is stored as it is shown).
        let caret = self.sci.current_pos();
        let mut h = HexDoc::new(bytes);
        h.text_gen = Some(0);
        h.cursor = match enc {
            TextEncoding::Utf8 => caret,
            TextEncoding::Utf8Bom => caret + 3,
            _ => 0,
        }
        .min(h.len());
        h.anchor = h.cursor;
        self.docs[i].hex = Some(Rc::new(RefCell::new(h)));
        self.sync_hex_view();
        self.refresh_chrome();
        self.update_status();
    }

    /// Back to text. Edited bytes are decoded into the text (after a
    /// warning when they don't survive being turned into text and back).
    pub fn leave_hex(&mut self) {
        let i = self.cur;
        let Some(h) = self.cur_hex() else { return };
        let (in_sync, cursor) = {
            let h = h.borrow();
            (h.text_gen == Some(h.generation), h.cursor)
        };
        if !in_sync {
            let bytes = h.borrow().bytes.clone();
            let enc = if self.docs[i].text_loaded { self.docs[i].encoding } else { encoding::detect_encoding(&bytes) };
            let decoded = encoding::decode_as(&bytes, enc);
            let mut again = Vec::new();
            let _ = encoding::write_encoded(&mut again, &decoded.text, enc);
            if again != bytes {
                let r = dialogs::alert(
                    self.mtm,
                    "Hex Editor",
                    &format!(
                        "These bytes are not all valid {} text. Shown as text, some of them are replaced, and saving the text would change them.\n\nShow as text anyway?",
                        enc.display_name()
                    ),
                    &["Show as Text", "Keep Hex"],
                    true,
                );
                if r != 0 {
                    return;
                }
            }
            drop(decoded);
            // Unsaved changes (to the bytes or, before, to the text) stay
            // unsaved; loading the text marks the document as saved.
            let dirty = self.is_dirty(i);
            let _ = self.load_reader(&mut std::io::Cursor::new(&bytes), bytes.len(), Some(enc));
            self.docs[i].text_loaded = true;
            self.docs[i].force_dirty = dirty;
            self.apply_language();
        }
        let enc = self.docs[i].encoding;
        self.docs[i].hex = None;
        let pos = match enc {
            TextEncoding::Utf8 => Some(cursor),
            TextEncoding::Utf8Bom => Some(cursor.saturating_sub(3)),
            _ => None,
        };
        if let Some(p) = pos {
            let p = p.min(self.sci.length());
            self.sci.goto_pos(self.sci.send(SCI_POSITIONBEFORE, p + 1, 0).max(0) as usize);
        }
        self.sync_hex_view();
        self.sci.set_focus();
        self.refresh_chrome();
        self.on_update_ui(true);
    }

    /// Open a binary file straight into the hex editor (never decoded to
    /// text). False when `path` isn't binary or this is turned off.
    pub(crate) fn open_binary(&mut self, path: &std::path::Path, replace_pristine: bool) -> Option<Result<usize, String>> {
        if !self.settings.hex_open_binary {
            return None;
        }
        let mut head = Vec::with_capacity(SNIFF);
        {
            use std::io::Read;
            let f = std::fs::File::open(path).ok()?;
            f.take(SNIFF as u64).read_to_end(&mut head).ok()?;
        }
        if !is_binary(&head) {
            return None;
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return Some(Err(e.to_string())),
        };
        let idx = self.create_doc(Some(path.to_path_buf()));
        self.switch_to(idx);
        let d = &mut self.docs[idx];
        d.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        d.read_only = std::fs::metadata(path).map(|m| m.permissions().readonly()).unwrap_or(false);
        d.text_loaded = false;
        d.hex = Some(Rc::new(RefCell::new(HexDoc::new(bytes))));
        self.settings.push_recent(&path.to_string_lossy());
        self.closed.retain(|p| p != path);
        if replace_pristine {
            self.close_doc_silently(0);
        }
        let idx = self.find_doc_by_path(path).unwrap_or(self.cur);
        self.switch_to(idx);
        self.sync_hex_view();
        self.refresh_chrome();
        Some(Ok(idx))
    }

    /// Session restore: show the current document in the hex editor, with
    /// the unsaved bytes of `backup` if there is one.
    pub(crate) fn restore_hex(&mut self, backup: Option<&std::path::Path>) {
        if self.cur_hex().is_none() {
            self.enter_hex();
        }
        let Some(h) = self.cur_hex() else { return };
        if let Some(bytes) = backup.and_then(|b| std::fs::read(b).ok()) {
            h.borrow_mut().reset(bytes);
            let d = &mut self.docs[self.cur];
            d.force_dirty = d.path.is_some() || !h.borrow().bytes.is_empty();
        }
        self.sync_hex_view();
        self.refresh_chrome();
    }

    /// Reload a hex document's bytes from disk (File ▸ Reload, files
    /// changed by other programs).
    pub(crate) fn reload_hex(&mut self, path: &std::path::Path) -> bool {
        let Some(h) = self.cur_hex() else { return false };
        match std::fs::read(path) {
            Ok(bytes) => {
                h.borrow_mut().reset(bytes);
                let d = &mut self.docs[self.cur];
                d.force_dirty = false;
                d.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
                d.missing_reported = false;
                self.hex_view.reveal_caret();
                self.refresh_chrome();
            }
            Err(e) => dialogs::info(self.mtm, "Reload failed", &e.to_string()),
        }
        true
    }

    /// Status bar fields for a hex document.
    pub(crate) fn hex_status(&self) -> Option<[String; 6]> {
        let d = self.docs.get(self.cur)?;
        let h = d.hex_doc()?;
        let (a, b) = h.selection();
        let pos = if h.has_selection() {
            format!("Sel: 0x{a:X}–0x{:X}  ({} bytes)", b, b - a)
        } else {
            format!("Offset: 0x{:X}  ({})  {}", h.cursor, h.cursor, h.value_at_caret().unwrap_or_default())
        };
        Some([
            if d.text_loaded { "Hex editor".into() } else { "Binary file (hex editor)".into() },
            format!("length: {} bytes", h.len()),
            pos,
            String::new(),
            "Hex".into(),
            if h.insert_mode { "INS".into() } else { "OVR".into() },
        ])
    }

    /// Commands that act on the bytes while the current document is shown
    /// in hex. True when handled (or refused).
    pub(crate) fn hex_command(&mut self, id: isize) -> bool {
        let Some(h) = self.cur_hex() else { return false };
        match id {
            SEARCH_FIND => {
                let last = h.borrow().last_search.clone();
                let default = if last.is_empty() { String::new() } else { crate::hexedit::to_hex_text(&last) };
                let Some(s) = dialogs::prompt(
                    self.mtm,
                    "Find Bytes",
                    "Hex bytes (DE AD BE EF, 0x89504E47) or text in quotes (\"PNG\"):",
                    &default,
                ) else {
                    return true;
                };
                match crate::hexedit::parse_pattern(&s) {
                    Ok(p) => {
                        h.borrow_mut().last_search = p;
                        self.hex_find(true);
                    }
                    Err(e) => dialogs::info(self.mtm, "Find Bytes", &e),
                }
            }
            SEARCH_FIND_NEXT | SEARCH_FIND_PREV => {
                if h.borrow().last_search.is_empty() {
                    return self.hex_command(SEARCH_FIND);
                }
                self.hex_find(id == SEARCH_FIND_NEXT);
            }
            SEARCH_GOTO => {
                let (cur, len) = {
                    let h = h.borrow();
                    (h.cursor, h.len())
                };
                let Some(s) = dialogs::prompt(
                    self.mtm,
                    "Go to Offset",
                    &format!("Offset (0 – {len}): decimal, hex (0x1F, 1Fh), or +/- relative to the caret (0x{cur:X})."),
                    &format!("0x{cur:X}"),
                ) else {
                    return true;
                };
                match crate::hexedit::parse_offset(&s, cur).filter(|&o| o <= len) {
                    Some(o) => {
                        h.borrow_mut().move_to(o, false);
                        self.hex_view.reveal_caret();
                    }
                    None => dialogs::info(self.mtm, "Go to Offset", &format!("\"{}\" is not an offset in this file (0 – {len}).", s.trim())),
                }
            }
            HEX_INSERT_MODE => {
                let mut h = h.borrow_mut();
                h.insert_mode = !h.insert_mode;
                drop(h);
                self.update_status();
            }
            _ => {
                // Text commands don't apply to bytes.
                return hex_refuses(id);
            }
        }
        true
    }

    fn hex_find(&mut self, forward: bool) {
        let Some(h) = self.cur_hex() else { return };
        let pat = h.borrow().last_search.clone();
        let found = h.borrow_mut().find(&pat, forward);
        match found {
            Some((_, wrapped)) => {
                self.hex_view.reveal_caret();
                if wrapped {
                    self.set_status_message("Find: wrapped around the end of the file.");
                }
            }
            None => {
                objc2_app_kit::NSBeep();
                self.set_status_message(&format!("Find: {} not found", crate::hexedit::to_hex_text(&pat)));
            }
        }
    }
}

/// Commands that work on text and so are off while the current document is
/// shown in hex (menu items disabled, shortcuts ignored).
pub fn hex_refuses(id: isize) -> bool {
    let allowed_edit = matches!(
        id,
        EDIT_COPY_FULLPATH | EDIT_COPY_FILENAME | EDIT_COPY_DIRPATH | EDIT_SET_READONLY | EDIT_COPY_ALL_NAMES | EDIT_COPY_ALL_PATHS | EDIT_OPEN_SELECTED_FOLDER
    ) || matches!(id, EDIT_CHAR_PANEL | EDIT_CLIPBOARD_HISTORY | EDIT_READONLY_ALL | EDIT_CLEAR_READONLY_ALL | EDIT_SYSTEM_READONLY);
    if allowed_edit {
        return false;
    }
    matches!(id,
        FILE_PRINT | FILE_PRINT_NOW
        | 200..=299                     // Edit: line, case, comment, blank, EOL operations…
        | SEARCH_REPLACE | SEARCH_MARK | SEARCH_SELECT_FIND_NEXT | SEARCH_SELECT_FIND_PREV
        | 309..=399                     // brace, results, bookmarks, marks, styles
        | 401..=418                     // wrap, symbols, zoom, folding, summary, margins
        | VIEW_SMART_HIGHLIGHT | VIEW_EDGE
        | 430..=449                     // fold levels
        | 500..=599                     // Encoding
        | 700..=799                     // Macro
        | 1100..=1122                   // multi-selection, column mode
        | 1210..=1213                   // non-printing characters, wrap symbol, zoom sync
        | VIEW_HIDE_LINES | VIEW_SYNC_V | VIEW_SYNC_H | VIEW_RTL | VIEW_LTR
        | 1300..=1399                   // Tools: hashes, JSON, YAML, XML
        | LANG_NONE | LANG_BASE..=10999 | 13000..=14999 // Language, character sets
        | INCSEARCH_BASE..=16299
        | MACRO_SAVED_BASE..=17998 | LANG_UDL_FOLDER..=19999
    )
}
