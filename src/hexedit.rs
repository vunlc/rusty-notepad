//! Hex editor model: the bytes of a document being edited in the hex view
//! (View ▸ Hex Editor), with the caret, selection, insert/overwrite mode,
//! undo/redo, byte search and the text formatting of each row.
//!
//! The bytes are the file's own: a binary file is never decoded to text,
//! so saving writes back exactly what was read plus the edits made here.
//! The Cocoa view that draws and edits this model is `hexview::HexView`.

/// Bytes shown on one row.
pub const PER_ROW: usize = 16;

/// One undoable change: `old` at `at` was replaced by `new`.
#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    old: Vec<u8>,
    new: Vec<u8>,
    /// Caret (offset, nibble) and anchor before the change.
    before: (usize, u8, usize),
}

/// Which column has the keyboard: the hex digits or the characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Hex,
    Ascii,
}

#[derive(Debug)]
pub struct HexDoc {
    pub bytes: Vec<u8>,
    /// Caret: byte offset (0..=len) and, in the hex column, which digit of
    /// the byte (0 = high, 1 = low).
    pub cursor: usize,
    pub nibble: u8,
    /// Selection anchor; the selection is anchor..cursor (either order).
    pub anchor: usize,
    pub column: Column,
    /// Insert mode (typing inserts bytes) instead of overwrite mode.
    pub insert_mode: bool,
    /// First row shown.
    pub top_row: usize,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    /// undo.len() when the bytes were last loaded or saved (None: that
    /// state can't be reached by undo/redo any more).
    save_point: Option<usize>,
    /// The last edit may be extended by further typing (one undo step).
    typing: bool,
    /// Changes whenever the bytes change (session snapshots).
    pub generation: u64,
    /// The last byte pattern searched for.
    pub last_search: Vec<u8>,
    /// Edits are refused (the document is read-only).
    pub read_only: bool,
    /// `generation` at which the document's text (Scintilla) holds these
    /// same bytes; None: the text has to be decoded from them.
    pub text_gen: Option<u64>,
}

impl HexDoc {
    pub fn new(bytes: Vec<u8>) -> HexDoc {
        HexDoc {
            bytes,
            cursor: 0,
            nibble: 0,
            anchor: 0,
            column: Column::Hex,
            insert_mode: false,
            top_row: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            save_point: Some(0),
            typing: false,
            generation: 0,
            last_search: Vec::new(),
            read_only: false,
            text_gen: None,
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn rows(&self) -> usize {
        self.bytes.len() / PER_ROW + 1
    }

    pub fn is_modified(&self) -> bool {
        self.save_point != Some(self.undo.len())
    }

    /// The bytes were written to disk (or reloaded): this is the unmodified
    /// state now.
    pub fn mark_saved(&mut self) {
        self.save_point = Some(self.undo.len());
        self.typing = false;
    }

    /// Replace the content (reload), forgetting undo history.
    pub fn reset(&mut self, bytes: Vec<u8>) {
        let keep = (self.cursor, self.top_row);
        *self = HexDoc {
            insert_mode: self.insert_mode,
            column: self.column,
            read_only: self.read_only,
            last_search: std::mem::take(&mut self.last_search),
            ..HexDoc::new(bytes)
        };
        self.cursor = keep.0.min(self.bytes.len());
        self.anchor = self.cursor;
        self.top_row = keep.1.min(self.rows().saturating_sub(1));
        self.generation = 1;
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }

    pub fn has_selection(&self) -> bool {
        self.anchor != self.cursor
    }

    pub fn selected_bytes(&self) -> &[u8] {
        let (a, b) = self.selection();
        &self.bytes[a..b.min(self.bytes.len())]
    }

    // ---- caret movement ---------------------------------------------------

    /// Move the caret to `pos` (clamped), extending the selection or not.
    pub fn move_to(&mut self, pos: usize, extend: bool) {
        self.cursor = pos.min(self.bytes.len());
        self.nibble = 0;
        if !extend {
            self.anchor = self.cursor;
        }
        self.typing = false;
    }

    /// Move by `delta` bytes (negative: back), as the arrow keys do.
    pub fn move_by(&mut self, delta: isize, extend: bool) {
        let pos = if delta < 0 { self.cursor.saturating_sub(delta.unsigned_abs()) } else { self.cursor.saturating_add(delta as usize) };
        // Collapsing a selection with ←/→ goes to its edge.
        if !extend && self.has_selection() && delta.unsigned_abs() == 1 {
            let (a, b) = self.selection();
            self.move_to(if delta < 0 { a } else { b }, false);
            return;
        }
        self.move_to(pos, extend);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.bytes.len();
        self.nibble = 0;
        self.typing = false;
    }

    /// Scroll so that the caret's row is among the `visible` rows shown.
    pub fn ensure_visible(&mut self, visible: usize) {
        let row = self.cursor / PER_ROW;
        let visible = visible.max(1);
        if row < self.top_row {
            self.top_row = row;
        } else if row >= self.top_row + visible {
            self.top_row = row + 1 - visible;
        }
        self.clamp_top(visible);
    }

    pub fn clamp_top(&mut self, visible: usize) {
        let max_top = self.rows().saturating_sub(visible.max(1));
        self.top_row = self.top_row.min(max_top);
    }

    // ---- editing ------------------------------------------------------------

    /// Replace `len` bytes at `at` with `new` as one undo step (or as part of
    /// the current typing step when `typing`).
    fn replace(&mut self, at: usize, len: usize, new: &[u8], typing: bool) {
        let at = at.min(self.bytes.len());
        let end = (at + len).min(self.bytes.len());
        let old: Vec<u8> = self.bytes.splice(at..end, new.iter().copied()).collect();
        self.generation += 1;
        self.redo.clear();
        // Continue the typing step when this edit follows the last one.
        // (Never into the step the document was saved at.)
        let at_save_point = self.save_point == Some(self.undo.len());
        if typing && self.typing && !at_save_point {
            if let Some(last) = self.undo.last_mut() {
                if last.at + last.new.len() == at {
                    last.old.extend_from_slice(&old);
                    last.new.extend_from_slice(new);
                    return;
                }
                // Same byte again (the second digit of a byte).
                if last.at + last.new.len() == at + new.len() && old.len() == new.len() && last.new.len() >= new.len() {
                    let n = last.new.len();
                    last.new[n - new.len()..].copy_from_slice(new);
                    return;
                }
            }
        }
        if let Some(sp) = self.save_point {
            if sp > self.undo.len() {
                self.save_point = None;
            }
        }
        self.undo.push(Edit { at, old, new: new.to_vec(), before: (self.cursor, self.nibble, self.anchor) });
        self.typing = typing;
    }

    /// Type a hex digit (0..=15) in the hex column: the high digit of the
    /// byte at the caret, then its low digit, then on to the next byte.
    pub fn type_nibble(&mut self, d: u8) {
        if self.has_selection() {
            let (a, b) = self.selection();
            if self.insert_mode {
                self.replace(a, b - a, &[], false);
            }
            self.move_to(a, false);
        }
        let at = self.cursor;
        if self.nibble == 0 && (self.insert_mode || at >= self.bytes.len()) {
            self.replace(at, 0, &[d << 4], true);
            self.nibble = 1;
        } else {
            let old = self.bytes[at];
            let new = if self.nibble == 0 { (d << 4) | (old & 0x0F) } else { (old & 0xF0) | d };
            self.replace(at, 1, &[new], true);
            if self.nibble == 0 {
                self.nibble = 1;
            } else {
                self.nibble = 0;
                self.cursor = at + 1;
            }
        }
        self.anchor = self.cursor;
    }

    /// Type a byte in the character column.
    pub fn type_byte(&mut self, b: u8) {
        if self.has_selection() {
            let (s, e) = self.selection();
            if self.insert_mode {
                self.replace(s, e - s, &[], false);
            }
            self.move_to(s, false);
        }
        let at = self.cursor;
        let n = if self.insert_mode || at >= self.bytes.len() { 0 } else { 1 };
        self.replace(at, n, &[b], true);
        self.cursor = at + 1;
        self.anchor = self.cursor;
        self.nibble = 0;
        self.typing = true;
    }

    /// Delete the selection, or the byte before (`backward`) or at the caret.
    pub fn delete(&mut self, backward: bool) -> bool {
        let (a, b) = if self.has_selection() {
            self.selection()
        } else if backward {
            if self.nibble == 1 {
                // Backspace after the first digit of a byte: an inserted
                // byte goes; an overwritten one is just left (its digit
                // stays typed, as in other hex editors).
                if !self.insert_mode {
                    self.nibble = 0;
                    self.typing = false;
                    return true;
                }
                (self.cursor, self.cursor + 1)
            } else if self.cursor == 0 {
                return false;
            } else {
                (self.cursor - 1, self.cursor)
            }
        } else if self.cursor >= self.bytes.len() {
            return false;
        } else {
            (self.cursor, self.cursor + 1)
        };
        let b = b.min(self.bytes.len());
        if a >= b {
            return false;
        }
        self.replace(a, b - a, &[], false);
        self.move_to(a, false);
        true
    }

    /// Paste: replaces the selection; without one, overwrites from the
    /// caret in overwrite mode and inserts in insert mode.
    pub fn paste(&mut self, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let (a, len) = if self.has_selection() {
            let (a, b) = self.selection();
            (a, b - a)
        } else if self.insert_mode {
            (self.cursor, 0)
        } else {
            (self.cursor, data.len().min(self.bytes.len().saturating_sub(self.cursor)))
        };
        self.replace(a, len, data, false);
        self.typing = false;
        self.move_to(a + data.len(), false);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(e) = self.undo.pop() else { return false };
        self.bytes.splice(e.at..e.at + e.new.len(), e.old.iter().copied());
        self.generation += 1;
        (self.cursor, self.nibble, self.anchor) = e.before;
        self.clamp_caret();
        self.redo.push(e);
        self.typing = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(e) = self.redo.pop() else { return false };
        self.bytes.splice(e.at..e.at + e.old.len(), e.new.iter().copied());
        self.generation += 1;
        self.move_to(e.at + e.new.len(), false);
        self.undo.push(e);
        self.typing = false;
        true
    }

    fn clamp_caret(&mut self) {
        let n = self.bytes.len();
        self.cursor = self.cursor.min(n);
        self.anchor = self.anchor.min(n);
        if self.cursor == n {
            self.nibble = 0;
        }
    }

    // ---- search ---------------------------------------------------------------

    /// Find `pat` after the selection (forward) or before it, wrapping
    /// around; selects the match. Returns (offset, wrapped).
    pub fn find(&mut self, pat: &[u8], forward: bool) -> Option<(usize, bool)> {
        if pat.is_empty() || pat.len() > self.bytes.len() {
            return None;
        }
        self.last_search = pat.to_vec();
        let (a, b) = self.selection();
        let hit = if forward {
            let from = if self.has_selection() { a + 1 } else { b };
            find_from(&self.bytes, pat, from).map(|p| (p, false)).or_else(|| find_from(&self.bytes, pat, 0).filter(|&p| p < from).map(|p| (p, true)))
        } else {
            rfind_before(&self.bytes, pat, a).map(|p| (p, false)).or_else(|| rfind_before(&self.bytes, pat, self.bytes.len()).filter(|&p| p >= a).map(|p| (p, true)))
        };
        if let Some((p, _)) = hit {
            self.anchor = p;
            self.cursor = p + pat.len();
            self.nibble = 0;
            self.typing = false;
        }
        hit
    }

    // ---- display --------------------------------------------------------------

    /// Hex digits used for offsets: 8, or more for files over 4 GiB.
    pub fn offset_digits(&self) -> usize {
        let mut d = 8;
        while d < 16 && (self.bytes.len() as u64) >> (d * 4) != 0 {
            d += 2;
        }
        d
    }

    /// Offset, hex and character columns of `row` ("" past the end).
    pub fn row_text(&self, row: usize) -> (String, String, String) {
        let start = row * PER_ROW;
        let off = format!("{:0w$X}", start, w = self.offset_digits());
        let mut hex = String::with_capacity(PER_ROW * 3 + 1);
        let mut chars = String::with_capacity(PER_ROW);
        for i in 0..PER_ROW {
            if i == PER_ROW / 2 {
                hex.push(' ');
            }
            match self.bytes.get(start + i) {
                Some(&b) => {
                    hex.push(HEX[(b >> 4) as usize] as char);
                    hex.push(HEX[(b & 15) as usize] as char);
                    chars.push(printable(b));
                }
                None => {
                    hex.push_str("  ");
                    chars.push(' ');
                }
            }
            hex.push(' ');
        }
        (off, hex, chars)
    }

    /// Value of the bytes at the caret for the status bar.
    pub fn value_at_caret(&self) -> Option<String> {
        let b = &self.bytes[self.cursor.min(self.bytes.len())..];
        let b0 = *b.first()?;
        let mut s = format!("{b0} ({}) 0b{b0:08b}", b0 as i8);
        if b.len() >= 2 {
            s.push_str(&format!("  u16 {}", u16::from_le_bytes([b[0], b[1]])));
        }
        if b.len() >= 4 {
            s.push_str(&format!("  u32 {}", u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
        }
        Some(s)
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Character shown for a byte in the character column.
pub fn printable(b: u8) -> char {
    if (0x20..0x7F).contains(&b) {
        b as char
    } else {
        '.'
    }
}

/// Column in the hex text of `row_text` where byte `i` of a row starts.
pub fn hex_col(i: usize) -> usize {
    i * 3 + if i >= PER_ROW / 2 { 1 } else { 0 }
}

/// Byte index in a row (and digit) at character column `col` of the hex
/// text; columns between bytes go to the nearest byte.
pub fn byte_at_hex_col(col: usize) -> (usize, u8) {
    let col = if col >= hex_col(PER_ROW / 2) - 1 && col > 0 { col - 1 } else { col };
    let i = (col / 3).min(PER_ROW - 1);
    let nibble = if col % 3 == 1 { 1 } else { 0 };
    (i, nibble)
}

fn find_from(hay: &[u8], pat: &[u8], from: usize) -> Option<usize> {
    if from >= hay.len() || pat.is_empty() {
        return None;
    }
    let first = pat[0];
    let mut i = from;
    while i + pat.len() <= hay.len() {
        let p = hay[i..=hay.len() - pat.len()].iter().position(|&b| b == first)? + i;
        if &hay[p..p + pat.len()] == pat {
            return Some(p);
        }
        i = p + 1;
    }
    None
}

fn rfind_before(hay: &[u8], pat: &[u8], before: usize) -> Option<usize> {
    let last_start = before.checked_sub(1)?.min(hay.len().checked_sub(pat.len())?);
    (0..=last_start).rev().find(|&p| &hay[p..p + pat.len()] == pat)
}

/// What to search for, typed by the user: hex bytes ("DE AD BE EF",
/// "0xDEADBEEF", "de-ad-be-ef") or text in quotes ("PNG" or 'PNG').
/// Anything else that isn't hex is taken as text too.
pub fn parse_pattern(s: &str) -> Result<Vec<u8>, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("Nothing to search for.".into());
    }
    for q in ['"', '\''] {
        if t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            return Ok(t[1..t.len() - 1].as_bytes().to_vec());
        }
    }
    let digits: String = t
        .split(|c: char| c.is_whitespace() || c == ',' || c == '-' || c == ':')
        .map(|w| w.strip_prefix("0x").or_else(|| w.strip_prefix("0X")).unwrap_or(w))
        .collect();
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        if digits.len() % 2 == 1 {
            return Err(format!("\"{t}\" has an odd number of hex digits. To search for text, put it in quotes."));
        }
        return Ok((0..digits.len()).step_by(2).map(|i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap_or(0)).collect());
    }
    Ok(t.as_bytes().to_vec())
}

/// An offset typed by the user: decimal ("1024"), hex ("0x400", "400h",
/// "$400"), or relative to `current` with a leading + or -.
pub fn parse_offset(s: &str, current: usize) -> Option<usize> {
    let t = s.trim().replace(['_', ' '], "");
    let (sign, t) = match t.as_bytes().first() {
        Some(b'+') => (1i8, &t[1..]),
        Some(b'-') => (-1, &t[1..]),
        _ => (0, &t[..]),
    };
    let v = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).or_else(|| t.strip_prefix('$')) {
        u64::from_str_radix(h, 16).ok()?
    } else if let Some(h) = t.strip_suffix('h').or_else(|| t.strip_suffix('H')) {
        u64::from_str_radix(h, 16).ok()?
    } else {
        t.parse::<u64>().ok()?
    } as usize;
    match sign {
        1 => current.checked_add(v),
        -1 => current.checked_sub(v),
        _ => Some(v),
    }
}

/// Bytes as hex text for the clipboard ("48 65 6C 6C 6F").
pub fn to_hex_text(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 3);
    for (i, &x) in b.iter().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push(HEX[(x >> 4) as usize] as char);
        s.push(HEX[(x & 15) as usize] as char);
    }
    s
}

/// Clipboard text pasted into the hex column: hex bytes if it is only hex
/// digits (and separators), otherwise None.
pub fn hex_text_to_bytes(s: &str) -> Option<Vec<u8>> {
    let t = s.trim();
    if t.starts_with('"') || t.starts_with('\'') {
        return None;
    }
    parse_pattern(t).ok().filter(|_| t.chars().any(|c| c.is_ascii_hexdigit()) && t.chars().all(|c| c.is_ascii_hexdigit() || c.is_whitespace() || ",-:xX".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(b: &[u8]) -> HexDoc {
        HexDoc::new(b.to_vec())
    }

    #[test]
    fn overwrite_typing_is_one_undo_step() {
        let mut d = doc(b"\x00\x00\x00\x00");
        for n in [0xD, 0xE, 0xA, 0xD] {
            d.type_nibble(n);
        }
        assert_eq!(d.bytes, b"\xDE\xAD\x00\x00");
        assert_eq!((d.cursor, d.nibble), (2, 0));
        assert!(d.is_modified());
        assert!(d.undo());
        assert_eq!(d.bytes, b"\x00\x00\x00\x00");
        assert!(!d.is_modified());
        assert_eq!(d.cursor, 0);
        assert!(d.redo());
        assert_eq!(d.bytes, b"\xDE\xAD\x00\x00");
    }

    #[test]
    fn half_typed_byte_and_backspace() {
        let mut d = doc(b"\x12\x34");
        d.type_nibble(0xF);
        assert_eq!(d.bytes, b"\xF2\x34");
        assert_eq!((d.cursor, d.nibble), (0, 1));
        d.type_nibble(0x0);
        assert_eq!(d.bytes, b"\xF0\x34");
        assert_eq!((d.cursor, d.nibble), (1, 0));
    }

    #[test]
    fn typing_at_the_end_appends() {
        let mut d = doc(b"\x01");
        d.move_to(1, false);
        d.type_nibble(0xA);
        d.type_nibble(0xB);
        assert_eq!(d.bytes, b"\x01\xAB");
        d.type_byte(b'Z');
        assert_eq!(d.bytes, b"\x01\xABZ");
        assert_eq!(d.cursor, 3);
    }

    #[test]
    fn insert_mode_inserts() {
        let mut d = doc(b"AB");
        d.insert_mode = true;
        d.move_to(1, false);
        d.type_nibble(0x4);
        d.type_nibble(0x1);
        assert_eq!(d.bytes, b"AAB");
        d.type_byte(b'x');
        assert_eq!(d.bytes, b"AAxB");
        assert!(d.undo());
        assert_eq!(d.bytes, b"AB");
    }

    #[test]
    fn ascii_overwrite_and_selection_replace() {
        let mut d = doc(b"hello");
        d.column = Column::Ascii;
        d.type_byte(b'j');
        assert_eq!(d.bytes, b"jello");
        d.move_to(1, false);
        d.move_to(4, true);
        d.insert_mode = true;
        d.type_byte(b'!');
        assert_eq!(d.bytes, b"j!o");
    }

    #[test]
    fn delete_and_paste() {
        let mut d = doc(b"0123456789");
        d.move_to(2, false);
        d.move_to(5, true);
        assert!(d.delete(false));
        assert_eq!(d.bytes, b"0156789");
        d.move_to(3, false);
        assert!(d.delete(true));
        assert_eq!(d.bytes, b"016789");
        // Overwrite-mode paste overwrites, and extends at the end.
        d.move_to(4, false);
        d.paste(b"XYZ");
        assert_eq!(d.bytes, b"0167XYZ");
        d.insert_mode = true;
        d.move_to(0, false);
        d.paste(b"--");
        assert_eq!(d.bytes, b"--0167XYZ");
        assert!(d.undo() && d.undo() && d.undo() && d.undo());
        assert_eq!(d.bytes, b"0123456789");
    }

    #[test]
    fn save_point_survives_undo_past_it() {
        let mut d = doc(b"ab");
        d.type_byte(b'x');
        d.mark_saved();
        assert!(!d.is_modified());
        d.undo();
        assert!(d.is_modified());
        d.redo();
        assert!(!d.is_modified());
        // A new edit after undoing past the save point: it can't be reached.
        d.undo();
        d.move_to(1, false);
        d.type_byte(b'y');
        assert!(d.is_modified());
        d.undo();
        assert!(d.is_modified());
    }

    #[test]
    fn typing_after_save_starts_a_new_undo_step() {
        let mut d = doc(b"abcd");
        d.type_byte(b'1');
        d.mark_saved();
        d.type_byte(b'2');
        assert!(d.is_modified());
        d.undo();
        assert_eq!(d.bytes, b"1bcd");
        assert!(!d.is_modified());
    }

    #[test]
    fn find_forward_backward_wrap() {
        let mut d = doc(b"xxABxxABxx");
        assert_eq!(d.find(b"AB", true), Some((2, false)));
        assert_eq!(d.selection(), (2, 4));
        assert_eq!(d.find(b"AB", true), Some((6, false)));
        assert_eq!(d.find(b"AB", true), Some((2, true)));
        assert_eq!(d.find(b"AB", false), Some((6, true)));
        assert_eq!(d.find(b"AB", false), Some((2, false)));
        assert_eq!(d.find(b"QQ", true), None);
        // From just after the start of the selection: overlapping matches.
        assert_eq!(d.find(b"x", true), Some((4, false)));
        let mut d = doc(b"AAAA");
        assert_eq!(d.find(b"AA", true), Some((0, false)));
        assert_eq!(d.find(b"AA", true), Some((1, false)));
    }

    #[test]
    fn patterns_and_offsets() {
        assert_eq!(parse_pattern("DE AD be ef").unwrap(), vec![0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(parse_pattern("0x89504E47").unwrap(), b"\x89PNG");
        assert_eq!(parse_pattern("\"PNG\"").unwrap(), b"PNG");
        assert_eq!(parse_pattern("hello world").unwrap(), b"hello world");
        assert!(parse_pattern("ABC").is_err());
        assert_eq!(parse_offset("1024", 0), Some(1024));
        assert_eq!(parse_offset("0x400", 0), Some(1024));
        assert_eq!(parse_offset("400h", 0), Some(1024));
        assert_eq!(parse_offset("+16", 100), Some(116));
        assert_eq!(parse_offset("-0x10", 100), Some(84));
        assert_eq!(parse_offset("-200", 100), None);
        assert_eq!(parse_offset("zz", 0), None);
        assert_eq!(hex_text_to_bytes("48 65 6c"), Some(b"Hel".to_vec()));
        assert_eq!(hex_text_to_bytes("hello"), None);
        assert_eq!(to_hex_text(b"Hel"), "48 65 6C");
    }

    #[test]
    fn row_layout() {
        let d = doc(b"Hello, world!\x00\x01\xFFextra");
        let (off, hex, chars) = d.row_text(0);
        assert_eq!(off, "00000000");
        assert_eq!(hex, "48 65 6C 6C 6F 2C 20 77  6F 72 6C 64 21 00 01 FF ");
        assert_eq!(chars, "Hello, world!...");
        assert_eq!(&hex[hex_col(8)..hex_col(8) + 2], "6F");
        assert_eq!(byte_at_hex_col(hex_col(9) + 1), (9, 1));
        assert_eq!(byte_at_hex_col(hex_col(3)), (3, 0));
        assert_eq!(byte_at_hex_col(hex_col(15) + 1), (15, 1));
        let (_, hex, chars) = d.row_text(1);
        assert!(hex.starts_with("65 78 74 72 61    "));
        assert_eq!(chars.trim_end(), "extra");
        assert_eq!(HexDoc::new(vec![0; 1]).offset_digits(), 8);
    }

    #[test]
    fn scrolling_keeps_the_caret_visible() {
        let mut d = doc(&[0u8; 1000]);
        d.move_to(500, false);
        d.ensure_visible(10);
        assert!(d.top_row <= 500 / PER_ROW && 500 / PER_ROW < d.top_row + 10);
        d.top_row = 10_000;
        d.clamp_top(10);
        assert_eq!(d.top_row, d.rows() - 10);
    }
}
