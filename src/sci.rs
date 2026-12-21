//! Thin safe-ish wrapper around a Scintilla `ScintillaView` (Cocoa backend)
//! — the Rust counterpart of Notepad++'s `ScintillaEditView::execute`.

use crate::scintilla_consts::*;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::msg_send;
use objc2_app_kit::NSView;
use objc2_foundation::{MainThreadMarker, NSRect};
use std::ffi::{c_char, c_void, CString};

type SciDirectFn = unsafe extern "C" fn(isize, u32, usize, isize) -> isize;

extern "C" {
    /// Lexilla entry point (vendor/lexilla/src/Lexilla.cxx).
    fn CreateLexer(name: *const c_char) -> *mut c_void;
}

/// Mirror of `struct SCNotification` (Scintilla.h).
#[repr(C)]
#[derive(Debug)]
pub struct SCNotification {
    pub hwnd_from: *mut c_void,
    pub id_from: usize,
    pub code: u32,
    pub position: isize,
    pub ch: i32,
    pub modifiers: i32,
    pub modification_type: i32,
    pub text: *const c_char,
    pub length: isize,
    pub lines_added: isize,
    pub message: i32,
    pub w_param: usize,
    pub l_param: isize,
    pub line: isize,
    pub fold_level_now: i32,
    pub fold_level_prev: i32,
    pub margin: i32,
    pub list_type: i32,
    pub x: i32,
    pub y: i32,
    pub token: i32,
    pub annotation_lines_added: isize,
    pub updated: i32,
    pub list_completion_method: i32,
    pub character_source: i32,
}

thread_local! {
    /// Scintilla's direct function (the same for every view).
    static DIRECT_FN: std::cell::Cell<Option<SciDirectFn>> = const { std::cell::Cell::new(None) };
}

/// Document pointer shown by the view that sent a notification
/// (`SCNotification::hwnd_from` is the view's direct pointer on Cocoa).
pub fn doc_pointer_of(hwnd_from: *mut c_void) -> Option<isize> {
    let f = DIRECT_FN.with(|d| d.get())?;
    if hwnd_from.is_null() {
        return None;
    }
    Some(unsafe { f(hwnd_from as isize, SCI_GETDOCPOINTER as u32, 0, 0) })
}

#[derive(Clone)]
pub struct Sci {
    pub view: Retained<NSView>,
    func: SciDirectFn,
    ptr: isize,
}

impl Sci {
    pub fn new(_mtm: MainThreadMarker, frame: NSRect) -> Sci {
        unsafe {
            let cls = AnyClass::get(c"ScintillaView").expect("ScintillaView class is linked in");
            let obj: *mut AnyObject = msg_send![cls, alloc];
            let obj: *mut AnyObject = msg_send![obj, initWithFrame: frame];
            let view: Retained<NSView> = Retained::from_raw(obj as *mut NSView).expect("ScintillaView init");
            // No rubber-band overscroll (Notepad++ has none). Scintilla's
            // content view snaps the scroll origin to whole lines in
            // adjustScroll:, and on recent macOS that snapping during an
            // elastic snap-back trips an AppKit assertion
            // (NSScrollingBehaviorLegacy, ongoingSnapBackAnimation) and aborts.
            let scroll: *mut AnyObject = msg_send![&*view, scrollView];
            if !scroll.is_null() {
                const NS_SCROLL_ELASTICITY_NONE: isize = 1;
                let _: () = msg_send![scroll, setVerticalScrollElasticity: NS_SCROLL_ELASTICITY_NONE];
                let _: () = msg_send![scroll, setHorizontalScrollElasticity: NS_SCROLL_ELASTICITY_NONE];
            }
            let func: isize = msg_send![&*view, message: SCI_GETDIRECTFUNCTION as u32, wParam: 0usize, lParam: 0isize];
            let ptr: isize = msg_send![&*view, message: SCI_GETDIRECTPOINTER as u32, wParam: 0usize, lParam: 0isize];
            let func: SciDirectFn = std::mem::transmute::<isize, SciDirectFn>(func);
            DIRECT_FN.with(|d| d.set(Some(func)));
            Sci { view, func, ptr }
        }
    }

    /// Set the object that receives `notification:` callbacks.
    pub fn set_delegate(&self, delegate: &AnyObject) {
        unsafe {
            let _: () = msg_send![&*self.view, setDelegate: delegate];
        }
    }

    #[inline]
    pub fn send(&self, msg: i64, w: usize, l: isize) -> isize {
        unsafe { (self.func)(self.ptr, msg as u32, w, l) }
    }

    #[inline]
    pub fn call(&self, msg: i64) -> isize {
        self.send(msg, 0, 0)
    }

    pub fn send_str(&self, msg: i64, w: usize, s: &str) -> isize {
        let c = cstring(s);
        self.send(msg, w, c.as_ptr() as isize)
    }

    /// Send a message whose lParam is a byte buffer of known length.
    pub fn send_bytes(&self, msg: i64, bytes: &[u8]) -> isize {
        self.send(msg, bytes.len(), bytes.as_ptr() as isize)
    }

    // ---- text access ------------------------------------------------------

    pub fn length(&self) -> usize {
        self.call(SCI_GETLENGTH).max(0) as usize
    }

    pub fn text(&self) -> String {
        self.text_range(0, self.length())
    }

    /// Bytes `start..end` of the document, borrowed from Scintilla's buffer.
    ///
    /// Uses SCI_GETRANGEPOINTER, which only moves the gap of the gap buffer
    /// when it lies inside the range (SCI_GETCHARACTERPOINTER always moves
    /// it to the end: a memmove of everything after the caret, hundreds of
    /// megabytes in a large file). The slice is valid until the document is
    /// next modified: don't change the text while holding it.
    pub fn range_bytes(&self, start: usize, end: usize) -> &[u8] {
        let len = self.length();
        let end = end.min(len);
        let start = start.min(end);
        if end == start {
            return &[];
        }
        let p = self.send(SCI_GETRANGEPOINTER, start, (end - start) as isize) as *const u8;
        if p.is_null() {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(p, end - start) }
    }

    /// The whole document as UTF-8 text without copying it when it is
    /// valid (the usual case); same lifetime rule as `range_bytes`.
    pub fn text_cow(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(self.range_bytes(0, self.length()))
    }

    pub fn text_range(&self, start: usize, end: usize) -> String {
        if end <= start {
            return String::new();
        }
        String::from_utf8_lossy(self.range_bytes(start, end)).into_owned()
    }

    /// Raw bytes of a range (may contain NULs and invalid UTF-8).
    pub fn text_bytes(&self, start: usize, end: usize) -> Vec<u8> {
        self.range_bytes(start, end).to_vec()
    }

    /// Number of characters in `start..end` (SCI_COUNTCHARACTERS walks the
    /// document one character at a time: about a second for 500 MB; this
    /// counts UTF-8 lead bytes, which vectorizes).
    pub fn count_chars(&self, start: usize, end: usize) -> usize {
        count_utf8_chars(self.range_bytes(start, end))
    }

    /// Replace the whole document text (handles embedded NUL bytes).
    pub fn set_text(&self, text: &str) {
        self.set_text_bytes(text.as_bytes());
    }

    /// `set_text` with raw bytes (kept as they are, even if not UTF-8).
    pub fn set_text_bytes(&self, bytes: &[u8]) {
        self.call(SCI_CLEARALL);
        if !bytes.is_empty() {
            self.send(SCI_ALLOCATE, bytes.len() + 1024, 0);
            self.send_bytes(SCI_APPENDTEXT, bytes);
        }
    }

    pub fn selected_text(&self) -> String {
        let (s, e) = self.selection();
        self.text_range(s, e)
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.call(SCI_GETSELECTIONSTART) as usize, self.call(SCI_GETSELECTIONEND) as usize)
    }

    pub fn set_sel(&self, anchor: usize, caret: usize) {
        self.send(SCI_SETSEL, anchor, caret as isize);
    }

    pub fn current_pos(&self) -> usize {
        self.call(SCI_GETCURRENTPOS) as usize
    }

    pub fn line_from_pos(&self, pos: usize) -> usize {
        self.send(SCI_LINEFROMPOSITION, pos, 0) as usize
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.send(SCI_POSITIONFROMLINE, line, 0) as usize
    }

    pub fn line_end(&self, line: usize) -> usize {
        self.send(SCI_GETLINEENDPOSITION, line, 0) as usize
    }

    pub fn line_count(&self) -> usize {
        self.call(SCI_GETLINECOUNT) as usize
    }

    pub fn line_text(&self, line: usize) -> String {
        self.text_range(self.line_start(line), self.line_end(line))
    }

    /// Replace `[start, end)` by `text` using the target (keeps markers
    /// outside the range intact).
    pub fn replace_range(&self, start: usize, end: usize, text: &str) {
        self.send(SCI_SETTARGETRANGE, start, end as isize);
        self.send_bytes(SCI_REPLACETARGET, text.as_bytes());
    }

    pub fn replace_sel(&self, text: &str) {
        self.send_str(SCI_REPLACESEL, 0, text);
    }

    pub fn goto_pos(&self, pos: usize) {
        self.send(SCI_GOTOPOS, pos, 0);
    }

    pub fn scroll_range_into_view(&self, start: usize, end: usize) {
        let line = self.line_from_pos(start);
        self.send(SCI_ENSUREVISIBLEENFORCEPOLICY, line, 0);
        self.send(SCI_SCROLLRANGE, end, start as isize);
    }

    // ---- lexer / styles ---------------------------------------------------

    pub fn set_lexer(&self, lexer: &str) {
        if lexer == "null" || lexer.is_empty() {
            self.send(SCI_SETILEXER, 0, 0);
            return;
        }
        let c = cstring(lexer);
        let p = unsafe { CreateLexer(c.as_ptr()) };
        self.send(SCI_SETILEXER, 0, p as isize);
    }

    /// SCI_SETREPRESENTATION for a raw (UTF-8) character key.
    pub fn set_representation(&self, key: &[u8], rep: &str) {
        let mut k = key.to_vec();
        k.push(0);
        let r = cstring(rep);
        self.send(SCI_SETREPRESENTATION, k.as_ptr() as usize, r.as_ptr() as isize);
    }

    /// Message whose wParam is a NUL-terminated byte key.
    pub fn send_bytes_key(&self, msg: i64, key: &[u8], l: isize) -> isize {
        let mut k = key.to_vec();
        k.push(0);
        self.send(msg, k.as_ptr() as usize, l)
    }

    pub fn set_property(&self, key: &str, value: &str) {
        let k = cstring(key);
        let v = cstring(value);
        self.send(SCI_SETPROPERTY, k.as_ptr() as usize, v.as_ptr() as isize);
    }

    pub fn set_keywords(&self, index: usize, words: &str) {
        self.send_str(SCI_SETKEYWORDS, index, words);
    }

    pub fn style_set_font(&self, style: usize, font: &str) {
        self.send_str(SCI_STYLESETFONT, style, font);
    }

    pub fn style_fore(&self, style: usize, bgr: isize) {
        self.send(SCI_STYLESETFORE, style, bgr);
    }

    pub fn style_back(&self, style: usize, bgr: isize) {
        self.send(SCI_STYLESETBACK, style, bgr);
    }

    /// Set an element colour (SCI_SETELEMENTCOLOUR) from 0xBBGGRR + alpha.
    pub fn set_element_colour(&self, element: i64, bgr: isize, alpha: u8) {
        let rgba = (bgr & 0xFFFFFF) | ((alpha as isize) << 24);
        self.send(SCI_SETELEMENTCOLOUR, element as usize, rgba);
    }

    pub fn set_focus(&self) {
        unsafe {
            if let Some(win) = self.view.window() {
                let content: Retained<NSView> = msg_send![&*self.view, content];
                win.makeFirstResponder(Some(&content));
            }
        }
    }
}

/// Characters in UTF-8 bytes: every byte that isn't a continuation byte
/// (10xxxxxx). Invalid sequences count byte by byte, as Scintilla does.
pub fn count_utf8_chars(b: &[u8]) -> usize {
    b.iter().filter(|&&c| (c as i8) >= -0x40).count()
}

fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// Copy a NUL terminated C string handed over in a notification.
pub fn c_str_to_string(p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    Some(unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned())
}

