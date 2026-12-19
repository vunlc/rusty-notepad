//! The hex editor view (View ▸ Hex Editor): draws a `HexDoc` as rows of
//! offset, hex bytes and characters, and edits it from the keyboard, the
//! mouse and the Edit menu. Only the rows on screen are drawn, so files of
//! any size scroll smoothly; the scroll bar is the view's own (an NSView as
//! tall as 30 million rows is not something AppKit handles well).

use crate::hexedit::{byte_at_hex_col, hex_col, hex_text_to_bytes, printable, to_hex_text, Column, HexDoc, PER_ROW};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSEvent, NSEventModifierFlags, NSFont, NSFontAttributeName, NSForegroundColorAttributeName,
    NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSResponder, NSScroller, NSScrollerPart, NSScrollerStyle, NSStringDrawing, NSView,
};
use objc2_foundation::{MainThreadMarker, NSAttributedStringKey, NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub type SharedHex = Rc<RefCell<HexDoc>>;

/// Font, metrics and colours (from the editor's font and theme).
struct Look {
    font: Retained<NSFont>,
    char_w: f64,
    line_h: f64,
    fg: Retained<NSColor>,
    bg: Retained<NSColor>,
    dim: Retained<NSColor>,
    sel: Retained<NSColor>,
    line: Retained<NSColor>,
    caret: Retained<NSColor>,
}

pub struct HexViewIvars {
    doc: RefCell<Option<SharedHex>>,
    look: RefCell<Option<Look>>,
    scroller: RefCell<Option<Retained<NSScroller>>>,
    wheel: Cell<f64>,
    /// Mouse selection in progress: the offset where it started.
    drag_from: Cell<Option<usize>>,
}

const MARGIN: f64 = 8.0;

define_class!(
    #[unsafe(super(NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNHexView"]
    #[ivars = HexViewIvars]
    pub struct HexView;

    unsafe impl NSObjectProtocol for HexView {}

    impl HexView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.setNeedsDisplay(true);
            true
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            self.setNeedsDisplay(true);
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.layout_scroller();
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            self.draw(dirty);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            if !self.key(e) {
                objc2_app_kit::NSBeep();
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            if let Some(w) = self.window() {
                w.makeFirstResponder(Some(self));
            }
            let p = self.convertPoint_fromView(e.locationInWindow(), None);
            let Some((col, off, nibble)) = self.hit(p) else { return };
            let extend = e.modifierFlags().contains(NSEventModifierFlags::Shift);
            self.edit(false, |d, _| {
                d.column = col;
                if extend {
                    d.move_to(off, true);
                    if off >= d.anchor && off < d.len() {
                        d.cursor = off + 1;
                    }
                } else {
                    d.move_to(off, false);
                    d.nibble = if col == Column::Hex { nibble } else { 0 };
                }
                true
            });
            let from = self.with_doc(|d| d.anchor).unwrap_or(off);
            self.ivars().drag_from.set(Some(from));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            let Some(from) = self.ivars().drag_from.get() else { return };
            let p = self.convertPoint_fromView(e.locationInWindow(), None);
            // Dragging past the top or bottom scrolls.
            let h = self.bounds().size.height;
            let lh = self.line_h();
            let step = if p.y < self.header_h() { -1 } else if p.y > h { 1 } else { 0 };
            if step != 0 {
                self.scroll_rows(step);
            }
            let q = NSPoint::new(p.x, p.y.clamp(self.header_h() + 1.0, (h - 1.0).max(lh)));
            let Some((_, off, _)) = self.hit(q) else { return };
            self.edit(false, |d, _| {
                d.anchor = from;
                d.cursor = if off >= from { (off + 1).min(d.len()) } else { off };
                d.nibble = 0;
                true
            });
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _e: &NSEvent) {
            self.ivars().drag_from.set(None);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let rows = if e.hasPreciseScrollingDeltas() { e.scrollingDeltaY() / self.line_h() } else { e.scrollingDeltaY() * 3.0 };
            let acc = self.ivars().wheel.get() - rows;
            let whole = acc.trunc();
            self.ivars().wheel.set(acc - whole);
            if whole != 0.0 {
                self.scroll_rows(whole as isize);
            }
        }

        #[unsafe(method(scrollerAction:))]
        fn scroller_action(&self, sender: &NSScroller) {
            let visible = self.visible_rows() as isize;
            match sender.hitPart() {
                NSScrollerPart::DecrementPage => self.scroll_rows(-visible.max(1)),
                NSScrollerPart::IncrementPage => self.scroll_rows(visible.max(1)),
                NSScrollerPart::Knob | NSScrollerPart::KnobSlot => {
                    let v = sender.doubleValue();
                    let visible = self.visible_rows();
                    self.edit(false, |d, _| {
                        let max_top = d.rows().saturating_sub(visible);
                        d.top_row = (v * max_top as f64).round() as usize;
                        false
                    });
                    self.refresh(false);
                }
                _ => {}
            }
        }

        // ---- Edit menu (first responder actions) ---------------------------

        #[unsafe(method(copy:))]
        fn copy(&self, _sender: Option<&AnyObject>) {
            self.copy_selection();
        }

        #[unsafe(method(cut:))]
        fn cut(&self, _sender: Option<&AnyObject>) {
            if self.copy_selection() {
                self.edit(true, |d, _| d.delete(false));
            }
        }

        #[unsafe(method(paste:))]
        fn paste(&self, _sender: Option<&AnyObject>) {
            let pb = NSPasteboard::generalPasteboard();
            let Some(s) = (unsafe { pb.stringForType(NSPasteboardTypeString) }) else { return };
            let s = s.to_string();
            self.edit(true, |d, _| {
                // Hex digits pasted into the hex column are bytes; anything
                // else (or into the character column) is text.
                let data = match d.column {
                    Column::Hex => hex_text_to_bytes(&s).unwrap_or_else(|| s.as_bytes().to_vec()),
                    Column::Ascii => s.as_bytes().to_vec(),
                };
                d.paste(&data);
                true
            });
        }

        #[unsafe(method(delete:))]
        fn delete_action(&self, _sender: Option<&AnyObject>) {
            self.edit(true, |d, _| d.delete(false));
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, _sender: Option<&AnyObject>) {
            self.edit(false, |d, _| {
                d.select_all();
                true
            });
        }

        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.edit(true, |d, _| d.undo());
        }

        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            self.edit(true, |d, _| d.redo());
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> objc2::runtime::Bool {
            let Some(action) = item.action() else { return objc2::runtime::Bool::NO };
            let ok = self.with_doc(|d| {
                let writable = !d.read_only;
                if action == sel!(undo:) {
                    writable && d.can_undo()
                } else if action == sel!(redo:) {
                    writable && d.can_redo()
                } else if action == sel!(copy:) {
                    d.has_selection()
                } else if action == sel!(cut:) || action == sel!(delete:) {
                    writable && d.has_selection()
                } else if action == sel!(paste:) {
                    writable
                } else {
                    action == sel!(selectAll:)
                }
            })
            .unwrap_or(false);
            objc2::runtime::Bool::new(ok)
        }
    }
);

impl HexView {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HexViewIvars {
            doc: RefCell::new(None),
            look: RefCell::new(None),
            scroller: RefCell::new(None),
            wheel: Cell::new(0.0),
            drag_from: Cell::new(None),
        });
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 100.0));
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        let scroller = NSScroller::initWithFrame(NSScroller::alloc(mtm), frame);
        scroller.setScrollerStyle(NSScrollerStyle::Legacy);
        unsafe {
            scroller.setTarget(Some(&view));
            scroller.setAction(Some(sel!(scrollerAction:)));
        }
        view.addSubview(&scroller);
        *view.ivars().scroller.borrow_mut() = Some(scroller);
        view.layout_scroller();
        view
    }

    /// Show `doc` (None: nothing).
    pub fn set_doc(&self, doc: Option<SharedHex>) {
        *self.ivars().doc.borrow_mut() = doc;
        self.ivars().drag_from.set(None);
        self.refresh(false);
    }

    pub fn doc(&self) -> Option<SharedHex> {
        self.ivars().doc.borrow().clone()
    }

    /// Font (the editor's) and colours (RGB from the theme).
    pub fn set_look(&self, font_name: &str, font_size: f64, fg: u32, bg: u32, dim: u32, sel: u32, line: u32, caret: u32) {
        let size = font_size.max(6.0);
        let font = NSFont::fontWithName_size(&NSString::from_str(font_name), size)
            .unwrap_or_else(|| unsafe { NSFont::monospacedSystemFontOfSize_weight(size, objc2_app_kit::NSFontWeightRegular) });
        let a = attrs(&font, &NSColor::textColor());
        let char_w = unsafe { NSString::from_str("0000000000").sizeWithAttributes(Some(&a)).width / 10.0 };
        let line_h = (font.ascender() - font.descender() + font.leading()).ceil() + 2.0;
        let c = crate::styles::ns_color;
        *self.ivars().look.borrow_mut() = Some(Look { font, char_w, line_h, fg: c(fg), bg: c(bg), dim: c(dim), sel: c(sel), line: c(line), caret: c(caret) });
        self.refresh(false);
    }

    /// Text rows that fit.
    pub fn visible_rows(&self) -> usize {
        ((self.bounds().size.height - self.header_h()) / self.line_h()).floor().max(1.0) as usize
    }

    /// Redraw after a change made from outside (undo from the app, reload,
    /// find): keep the caret in view.
    pub fn reveal_caret(&self) {
        let visible = self.visible_rows();
        if let Some(d) = self.doc() {
            d.borrow_mut().ensure_visible(visible);
        }
        self.refresh(false);
    }

    fn line_h(&self) -> f64 {
        self.ivars().look.borrow().as_ref().map(|l| l.line_h).unwrap_or(16.0)
    }

    fn char_w(&self) -> f64 {
        self.ivars().look.borrow().as_ref().map(|l| l.char_w).unwrap_or(7.0)
    }

    fn header_h(&self) -> f64 {
        self.line_h() + 4.0
    }

    fn scroller_w(&self) -> f64 {
        NSScroller::scrollerWidthForControlSize_scrollerStyle(objc2_app_kit::NSControlSize::Regular, NSScrollerStyle::Legacy, MainThreadMarker::from(self))
    }

    fn layout_scroller(&self) {
        let b = self.bounds();
        let w = self.scroller_w();
        if let Some(s) = self.ivars().scroller.borrow().as_ref() {
            s.setFrame(NSRect::new(NSPoint::new(b.size.width - w, 0.0), NSSize::new(w, b.size.height)));
        }
        self.refresh(false);
    }

    fn with_doc<R>(&self, f: impl FnOnce(&HexDoc) -> R) -> Option<R> {
        let d = self.ivars().doc.borrow().clone()?;
        let r = f(&d.borrow());
        Some(r)
    }

    /// Run an edit or caret move on the document; when it did something,
    /// keep the caret in view, redraw and tell the app (status bar, dirty
    /// marker). `modifies`: the bytes may change (refused when read-only).
    fn edit(&self, modifies: bool, f: impl FnOnce(&mut HexDoc, usize) -> bool) -> bool {
        let Some(d) = self.doc() else { return false };
        let visible = self.visible_rows();
        let done = {
            let mut d = d.borrow_mut();
            if modifies && d.read_only {
                return false;
            }
            let done = f(&mut d, visible);
            if done {
                d.ensure_visible(visible);
            }
            done
        };
        if done {
            self.refresh(modifies);
        }
        done
    }

    /// Redraw, update the scroll bar, and tell the app.
    fn refresh(&self, modified: bool) {
        self.update_scroller();
        self.setNeedsDisplay(true);
        if self.doc().is_some() {
            crate::app::hex_view_changed(modified);
        }
    }

    fn update_scroller(&self) {
        let Some(s) = self.ivars().scroller.borrow().clone() else { return };
        let visible = self.visible_rows();
        let (rows, top) = self.with_doc(|d| (d.rows(), d.top_row)).unwrap_or((1, 0));
        if rows <= visible {
            s.setEnabled(false);
            s.setKnobProportion(1.0);
            s.setDoubleValue(0.0);
        } else {
            s.setEnabled(true);
            s.setKnobProportion((visible as f64 / rows as f64).max(0.02));
            s.setDoubleValue(top as f64 / (rows - visible) as f64);
        }
    }

    fn scroll_rows(&self, delta: isize) {
        let visible = self.visible_rows();
        let Some(d) = self.doc() else { return };
        {
            let mut d = d.borrow_mut();
            d.top_row = if delta < 0 { d.top_row.saturating_sub(delta.unsigned_abs()) } else { d.top_row.saturating_add(delta as usize) };
            d.clamp_top(visible);
        }
        self.update_scroller();
        self.setNeedsDisplay(true);
    }

    /// x of the hex and character columns.
    fn columns_x(&self, digits: usize) -> (f64, f64) {
        let cw = self.char_w();
        let x_hex = MARGIN + (digits as f64 + 2.0) * cw;
        let x_chars = x_hex + (hex_col(PER_ROW) as f64 + 1.0) * cw;
        (x_hex, x_chars)
    }

    /// What is under point `p`: column, byte offset, digit.
    fn hit(&self, p: NSPoint) -> Option<(Column, usize, u8)> {
        let d = self.doc()?;
        let d = d.borrow();
        let cw = self.char_w();
        let row = d.top_row + ((p.y - self.header_h()).max(0.0) / self.line_h()).floor() as usize;
        let (x_hex, x_chars) = self.columns_x(d.offset_digits());
        let (col, i, nibble) = if p.x >= x_chars - cw / 2.0 {
            (Column::Ascii, (((p.x - x_chars) / cw).floor().max(0.0) as usize).min(PER_ROW - 1), 0)
        } else {
            let c = ((p.x - x_hex) / cw).floor().max(0.0) as usize;
            let (i, n) = byte_at_hex_col(c);
            (Column::Hex, i, n)
        };
        let off = (row * PER_ROW + i).min(d.len());
        Some((col, off, if off == d.len() { 0 } else { nibble }))
    }

    fn draw(&self, dirty: NSRect) {
        let look = self.ivars().look.borrow();
        let Some(l) = look.as_ref() else { return };
        let b = self.bounds();
        l.bg.setFill();
        NSBezierPath::fillRect(dirty);
        let Some(doc) = self.doc() else { return };
        let d = doc.borrow();
        let focused = self.window().and_then(|w| w.firstResponder()).is_some_and(|r| std::ptr::eq(&*r as *const NSResponder as *const u8, self as *const Self as *const u8));
        let (cw, lh) = (l.char_w, l.line_h);
        let digits = d.offset_digits();
        let (x_hex, x_chars) = self.columns_x(digits);
        let text_attrs = attrs(&l.font, &l.fg);
        let dim_attrs = attrs(&l.font, &l.dim);
        let draw = |s: &str, x: f64, y: f64, a: &NSDictionary<NSAttributedStringKey, AnyObject>| unsafe {
            NSString::from_str(s).drawAtPoint_withAttributes(NSPoint::new(x, y), Some(a));
        };

        // Header: column offsets.
        let mut head = String::new();
        for i in 0..PER_ROW {
            if i == PER_ROW / 2 {
                head.push(' ');
            }
            head.push_str(&format!("{i:02X} "));
        }
        draw(&format!("{:>w$}", "Offset", w = digits), MARGIN, 2.0, &dim_attrs);
        draw(&head, x_hex, 2.0, &dim_attrs);
        let chars_head: String = (0..PER_ROW).map(|i| char::from_digit(i as u32, 16).unwrap_or(' ').to_ascii_uppercase()).collect();
        draw(&chars_head, x_chars, 2.0, &dim_attrs);
        l.dim.colorWithAlphaComponent(0.35).setFill();
        NSBezierPath::fillRect(NSRect::new(NSPoint::new(0.0, self.header_h() - 2.0), NSSize::new(b.size.width, 1.0)));

        let visible = self.visible_rows() + 1;
        let (sa, sb) = d.selection();
        let caret_row = d.cursor / PER_ROW;
        for r in 0..visible {
            let row = d.top_row + r;
            if row >= d.rows() {
                break;
            }
            let y = self.header_h() + r as f64 * lh;
            if y > dirty.origin.y + dirty.size.height || y + lh < dirty.origin.y {
                continue;
            }
            let start = row * PER_ROW;
            if row == caret_row && !d.has_selection() {
                l.line.setFill();
                NSBezierPath::fillRect(NSRect::new(NSPoint::new(0.0, y), NSSize::new(b.size.width, lh)));
            }
            // Selection.
            let (i0, i1) = (sa.max(start), sb.min(start + PER_ROW).min(d.len()));
            if i0 < i1 {
                let (a, z) = (i0 - start, i1 - start - 1);
                l.sel.setFill();
                let hx = x_hex + hex_col(a) as f64 * cw - cw / 2.0;
                let hw = (hex_col(z) + 2 - hex_col(a)) as f64 * cw + cw;
                NSBezierPath::fillRect(NSRect::new(NSPoint::new(hx, y), NSSize::new(hw, lh)));
                NSBezierPath::fillRect(NSRect::new(NSPoint::new(x_chars + a as f64 * cw, y), NSSize::new((z + 1 - a) as f64 * cw, lh)));
            }
            // Caret: a block on the digit or character being typed, an
            // outline on the same byte in the other column.
            if row == caret_row {
                let i = d.cursor - start;
                let hex_x = x_hex + (hex_col(i) + if d.column == Column::Hex { d.nibble as usize } else { 0 }) as f64 * cw;
                let chr_x = x_chars + i as f64 * cw;
                let (active, other, other_w) = match d.column {
                    Column::Hex => ((hex_x, cw), chr_x, cw),
                    Column::Ascii => ((chr_x, cw), x_hex + hex_col(i) as f64 * cw, 2.0 * cw),
                };
                if focused {
                    l.caret.colorWithAlphaComponent(0.45).setFill();
                    NSBezierPath::fillRect(NSRect::new(NSPoint::new(active.0, y), NSSize::new(active.1, lh)));
                } else {
                    l.caret.setStroke();
                    NSBezierPath::strokeRect(NSRect::new(NSPoint::new(active.0 + 0.5, y + 0.5), NSSize::new(active.1 - 1.0, lh - 1.0)));
                }
                l.caret.colorWithAlphaComponent(0.6).setStroke();
                NSBezierPath::strokeRect(NSRect::new(NSPoint::new(other + 0.5, y + 0.5), NSSize::new(other_w - 1.0, lh - 1.0)));
            }
            let (off, hex, chars) = d.row_text(row);
            draw(&off, MARGIN, y + 1.0, &dim_attrs);
            draw(&hex, x_hex, y + 1.0, &text_attrs);
            draw(&chars, x_chars, y + 1.0, &text_attrs);
        }
    }

    /// Copy the selection: hex text from the hex column, the bytes as text
    /// from the character column.
    fn copy_selection(&self) -> bool {
        let Some(text) = self.with_doc(|d| {
            if !d.has_selection() {
                return None;
            }
            let b = d.selected_bytes();
            Some(match d.column {
                Column::Hex => to_hex_text(b),
                Column::Ascii => match std::str::from_utf8(b) {
                    Ok(s) => s.to_string(),
                    Err(_) => b.iter().map(|&x| printable(x)).collect(),
                },
            })
        }) .flatten() else {
            return false;
        };
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        unsafe { pb.setString_forType(&NSString::from_str(&text), NSPasteboardTypeString) };
        true
    }

    /// Keyboard: caret movement, typing, deleting. False: not handled.
    fn key(&self, e: &NSEvent) -> bool {
        let m = e.modifierFlags();
        let shift = m.contains(NSEventModifierFlags::Shift);
        let cmd = m.contains(NSEventModifierFlags::Command);
        if m.contains(NSEventModifierFlags::Control) {
            return false;
        }
        let visible = self.visible_rows();
        let page = (visible.max(2) - 1) * PER_ROW;
        let mv = |f: &dyn Fn(&HexDoc) -> usize| {
            self.edit(false, |d, _| {
                let to = f(d);
                d.move_to(to, shift);
                true
            })
        };
        match e.keyCode() {
            123 if cmd => mv(&|d| d.cursor / PER_ROW * PER_ROW),
            124 if cmd => mv(&|d| (d.cursor / PER_ROW * PER_ROW + PER_ROW - 1).min(d.len())),
            126 if cmd => mv(&|_| 0),
            125 if cmd => mv(&|d| d.len()),
            123 => self.edit(false, |d, _| {
                d.move_by(-1, shift);
                true
            }),
            124 => self.edit(false, |d, _| {
                d.move_by(1, shift);
                true
            }),
            126 => mv(&|d| d.cursor.saturating_sub(PER_ROW)),
            125 => mv(&|d| if d.cursor + PER_ROW <= d.len() { d.cursor + PER_ROW } else { d.cursor }),
            116 => {
                self.scroll_rows(-(visible as isize - 1).max(1));
                mv(&|d| d.cursor.saturating_sub(page))
            }
            121 => {
                self.scroll_rows((visible as isize - 1).max(1));
                mv(&|d| (d.cursor + page).min(d.len()))
            }
            115 => mv(&|d| if cmd { 0 } else { d.cursor / PER_ROW * PER_ROW }),
            119 => mv(&|d| if cmd { d.len() } else { (d.cursor / PER_ROW * PER_ROW + PER_ROW - 1).min(d.len()) }),
            48 => self.edit(false, |d, _| {
                d.column = if d.column == Column::Hex { Column::Ascii } else { Column::Hex };
                d.nibble = 0;
                true
            }),
            53 => self.edit(false, |d, _| {
                d.move_to(d.cursor, false);
                true
            }),
            51 => self.edit(true, |d, _| d.delete(true)),
            117 => self.edit(true, |d, _| d.delete(false)),
            _ if cmd => false,
            _ => {
                let Some(chars) = e.characters() else { return false };
                let chars = chars.to_string();
                let mut it = chars.chars();
                let (Some(c), None) = (it.next(), it.next()) else { return false };
                self.edit(true, |d, _| match d.column {
                    Column::Hex => match c.to_digit(16) {
                        Some(v) => {
                            d.type_nibble(v as u8);
                            true
                        }
                        None => false,
                    },
                    Column::Ascii => {
                        if (' '..='~').contains(&c) {
                            d.type_byte(c as u8);
                            true
                        } else {
                            false
                        }
                    }
                })
            }
        }
    }
}

fn attrs(font: &NSFont, color: &NSColor) -> Retained<NSDictionary<NSAttributedStringKey, AnyObject>> {
    let keys: [&NSAttributedStringKey; 2] = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let vals: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    NSDictionary::from_slices(&keys, &vals)
}
