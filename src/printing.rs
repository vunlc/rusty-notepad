//! File ▸ Print / Print Now (Notepad++ `Printer`).
//!
//! Notepad++ drives Scintilla's own printing (SCI_FORMATRANGE) into a GDI
//! printer DC. On macOS the document is instead converted into an
//! attributed string carrying each Scintilla style's font and colours, laid
//! out in an off-screen NSTextView sized to the printable width and printed
//! with NSPrintOperation. The print colour mode (Scintilla SC_PRINT_*), line
//! numbers, header/footer (with Notepad++'s variables) and "print only the
//! selection" behave as in Notepad++.

use crate::app::App;
use crate::sci::Sci;
use crate::scintilla_consts::*;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSBackgroundColorAttributeName, NSColor, NSFont, NSFontAttributeName, NSFontManager, NSFontTraitMask,
    NSForegroundColorAttributeName, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSPrintHeaderAndFooter,
    NSPrintInfo, NSPrintOperation, NSPrintingPaginationMode, NSStringDrawing, NSTextView,
    NSUnderlineStyleAttributeName,
};
use objc2_foundation::{
    MainThreadMarker, NSAttributedStringKey, NSDictionary, NSMutableAttributedString,
    NSNumber, NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize, NSString,
};
use std::collections::HashMap;

pub(crate) const LINE_NUMBER_STYLE: u8 = STYLE_LINENUMBER as u8;
const WHITE: u32 = 0xFFFFFF;

// ---------------------------------------------------------------------------
// Pure logic
// ---------------------------------------------------------------------------

/// A run of printed text in one Scintilla style; offsets are UTF-16 units
/// (NSString indices).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    pub start: usize,
    pub len: usize,
    pub style: u8,
}

struct Builder {
    out: String,
    runs: Vec<Run>,
    pos: usize,
    line_numbers: bool,
    digits: usize,
    tab_width: usize,
    line: usize,
    col: usize,
    at_start: bool,
}

impl Builder {
    fn push(&mut self, c: char, style: u8) {
        self.out.push(c);
        let n = c.len_utf16();
        match self.runs.last_mut() {
            Some(r) if r.style == style && r.start + r.len == self.pos => r.len += n,
            _ => self.runs.push(Run { start: self.pos, len: n, style }),
        }
        self.pos += n;
    }

    /// Emit one document character (line ends already normalised to '\n').
    fn emit(&mut self, c: char, style: u8) {
        if self.at_start && self.line_numbers {
            let prefix = format!("{:>w$}  ", self.line + 1, w = self.digits);
            for p in prefix.chars() {
                self.push(p, LINE_NUMBER_STYLE);
            }
        }
        self.at_start = false;
        match c {
            '\n' => {
                self.push('\n', style);
                self.at_start = true;
                self.col = 0;
                self.line += 1;
            }
            '\t' => {
                let n = self.tab_width - self.col % self.tab_width;
                for _ in 0..n {
                    self.push(' ', style);
                }
                self.col += n;
            }
            c if (c as u32) < 0x20 => {
                self.push(char::from_u32(0x2400 + c as u32).unwrap_or('\u{FFFD}'), style);
                self.col += 1;
            }
            '\u{7F}' => {
                self.push('\u{2421}', style);
                self.col += 1;
            }
            c => {
                self.push(c, style);
                self.col += 1;
            }
        }
    }
}

/// Turn document bytes (and their per-byte Scintilla styles) into printable
/// text: line ends become '\n', tabs are expanded to `tab_width` columns,
/// control characters are shown as Unicode control pictures (Scintilla
/// shows them as "NUL", "SOH", …) and, optionally, each line is prefixed
/// with its right-aligned number (`first_line` is 0-based; `last_line` sets
/// the number width).
pub(crate) fn layout(
    bytes: &[u8],
    styles: &[u8],
    first_line: usize,
    last_line: usize,
    line_numbers: bool,
    tab_width: usize,
) -> (String, Vec<Run>) {
    let mut b = Builder {
        out: String::with_capacity(bytes.len() + bytes.len() / 8),
        runs: Vec::new(),
        pos: 0,
        line_numbers,
        digits: (last_line + 1).to_string().len(),
        tab_width: tab_width.max(1),
        line: first_line,
        col: 0,
        at_start: true,
    };
    let style_at = |i: usize| styles.get(i).copied().unwrap_or(STYLE_DEFAULT as u8);
    let mut prev_cr = false;
    let mut base = 0usize;
    for chunk in bytes.utf8_chunks() {
        for (off, c) in chunk.valid().char_indices() {
            let st = style_at(base + off);
            match c {
                '\r' => b.emit('\n', st),
                '\n' if prev_cr => {}
                c => b.emit(c, st),
            }
            prev_cr = c == '\r';
        }
        base += chunk.valid().len();
        for i in 0..chunk.invalid().len() {
            b.emit('\u{FFFD}', style_at(base + i));
            prev_cr = false;
        }
        base += chunk.invalid().len();
    }
    (b.out, b.runs)
}

/// Values for the header/footer variables.
#[derive(Debug, Clone, Default)]
pub(crate) struct HeaderVars {
    pub full_path: String,
    pub file_name: String,
    pub short_date: String,
    pub long_date: String,
    pub time: String,
}

impl HeaderVars {
    fn now(full_path: &str, file_name: &str) -> HeaderVars {
        let now = chrono::Local::now();
        HeaderVars {
            full_path: full_path.to_string(),
            file_name: file_name.to_string(),
            short_date: now.format("%x").to_string(),
            long_date: now.format("%A, %B %-d, %Y").to_string(),
            time: now.format("%H:%M").to_string(),
        }
    }
}

/// Expand Notepad++'s print header/footer variables (Printer.cpp +
/// expandNppEnvironmentStrs).
pub(crate) fn expand_header(template: &str, v: &HeaderVars, page: usize) -> String {
    if !template.contains("$(") {
        return template.to_string();
    }
    let path = std::path::Path::new(&v.full_path);
    let dir = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let fname = std::path::Path::new(&v.file_name);
    let name_part = fname.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| v.file_name.clone());
    let ext_part = fname.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let page = page.to_string();
    let vars: [(&str, &str); 10] = [
        ("$(FULL_CURRENT_PATH)", &v.full_path),
        ("$(CURRENT_DIRECTORY)", &dir),
        ("$(FILE_NAME)", &v.file_name),
        ("$(NAME_PART)", &name_part),
        ("$(EXT_PART)", &ext_part),
        ("$(SHORT_DATE)", &v.short_date),
        ("$(LONG_DATE)", &v.long_date),
        ("$(TIME)", &v.time),
        ("$(CURRENT_PRINTING_PAGE)", &page),
        ("$(CURRENT_PRINTING_DOC_PAGE)", &page),
    ];
    let mut out = template.to_string();
    for (k, val) in vars {
        if out.contains(k) {
            out = out.replace(k, val);
        }
    }
    out
}

/// Scintilla's InvertedLight (EditView.cxx), on 0xRRGGBB.
pub(crate) fn inverted_light(c: u32) -> u32 {
    let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    let l = (r + g + b) / 3;
    if l == 0 {
        return WHITE;
    }
    let il = 0xFF - l;
    let f = |x: u32| (x * il / l).min(0xFF);
    (f(r) << 16) | (f(g) << 8) | f(b)
}

/// Printed (fore, back) of a style under a print colour mode, as Scintilla
/// computes them (EditView::FormatRange): 0 normal, 1 invert light, 2 black
/// on white, 3 colour on white, 4 colour on white except default
/// background, 5 screen colours.
pub(crate) fn print_colours(mode: u8, style: u8, fore: u32, back: u32) -> (u32, u32) {
    let (fore, back) = match mode {
        1 => (inverted_light(fore), inverted_light(back)),
        2 => (0x000000, WHITE),
        3 => (fore, WHITE),
        4 if (style as i64) < STYLE_LINENUMBER => (fore, WHITE),
        _ => (fore, back),
    };
    if mode != 5 && style == LINE_NUMBER_STYLE {
        return (fore, WHITE);
    }
    (fore, back)
}

// ---------------------------------------------------------------------------
// Scintilla → Cocoa
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct PrintStyle {
    font: String,
    size: f64,
    bold: bool,
    italic: bool,
    underline: bool,
    fore: u32,
    back: u32,
}

fn bgr_to_rgb(c: isize) -> u32 {
    let c = c as u32;
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

fn query_style(sci: &Sci, id: u8, mode: u8) -> PrintStyle {
    let id_u = id as usize;
    let n = sci.send(SCI_STYLEGETFONT, id_u, 0).max(0) as usize;
    let mut buf = vec![0u8; n + 1];
    sci.send(SCI_STYLEGETFONT, id_u, buf.as_mut_ptr() as isize);
    buf.truncate(n);
    let font = String::from_utf8_lossy(&buf).trim_end_matches('\0').to_string();
    let size = sci.send(SCI_STYLEGETSIZEFRACTIONAL, id_u, 0) as f64 / 100.0;
    let (fore, back) = print_colours(
        mode,
        id,
        bgr_to_rgb(sci.send(SCI_STYLEGETFORE, id_u, 0)),
        bgr_to_rgb(sci.send(SCI_STYLEGETBACK, id_u, 0)),
    );
    PrintStyle {
        font,
        size: if size > 0.0 { size } else { 10.0 },
        bold: sci.send(SCI_STYLEGETWEIGHT, id_u, 0) >= 600,
        italic: sci.send(SCI_STYLEGETITALIC, id_u, 0) != 0,
        underline: sci.send(SCI_STYLEGETUNDERLINE, id_u, 0) != 0,
        fore,
        back,
    }
}

/// Per-byte styles of [start, end), fetched in chunks with
/// SCI_GETSTYLEDTEXTFULL (text and style bytes interleaved).
fn styles_of_range(sci: &Sci, start: usize, end: usize) -> Vec<u8> {
    #[repr(C)]
    struct TextRangeFull {
        cp_min: isize,
        cp_max: isize,
        text: *mut u8,
    }
    const CHUNK: usize = 1 << 20;
    let total = end.saturating_sub(start);
    let mut out = Vec::with_capacity(total);
    let mut buf = vec![0u8; 2 * CHUNK.min(total) + 2];
    let mut pos = start;
    while pos < end {
        let to = (pos + CHUNK).min(end);
        let mut tr = TextRangeFull { cp_min: pos as isize, cp_max: to as isize, text: buf.as_mut_ptr() };
        sci.send(SCI_GETSTYLEDTEXTFULL, 0, &mut tr as *mut TextRangeFull as isize);
        out.extend(buf[..2 * (to - pos)].iter().skip(1).step_by(2));
        pos = to;
    }
    out
}

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

fn make_font(mtm: MainThreadMarker, ps: &PrintStyle) -> Retained<NSFont> {
    let fm = NSFontManager::sharedFontManager(mtm);
    let mut traits = NSFontTraitMask::empty();
    if ps.bold {
        traits |= NSFontTraitMask::BoldFontMask;
    }
    if ps.italic {
        traits |= NSFontTraitMask::ItalicFontMask;
    }
    if let Some(f) = fm.fontWithFamily_traits_weight_size(&ns(&ps.font), traits, 5, ps.size) {
        return f;
    }
    let mut f = NSFont::fontWithName_size(&ns(&ps.font), ps.size)
        .or_else(|| NSFont::userFixedPitchFontOfSize(ps.size))
        .unwrap_or_else(|| NSFont::systemFontOfSize(ps.size));
    if ps.bold {
        f = fm.convertFont_toHaveTrait(&f, NSFontTraitMask::BoldFontMask);
    }
    if ps.italic {
        f = fm.convertFont_toHaveTrait(&f, NSFontTraitMask::ItalicFontMask);
    }
    f
}

type Attrs = Retained<NSDictionary<NSAttributedStringKey, AnyObject>>;

fn attributes(mtm: MainThreadMarker, ps: &PrintStyle, page_back: u32, para: Option<&NSMutableParagraphStyle>) -> Attrs {
    let font = make_font(mtm, ps);
    let fore = crate::styles::ns_color(ps.fore);
    let back = crate::styles::ns_color(ps.back);
    let underline = NSNumber::new_isize(1);
    let mut keys: Vec<&NSAttributedStringKey> = unsafe { vec![NSFontAttributeName, NSForegroundColorAttributeName] };
    let mut vals: Vec<&AnyObject> = vec![font.as_ref(), fore.as_ref()];
    if ps.back != page_back {
        keys.push(unsafe { NSBackgroundColorAttributeName });
        vals.push(back.as_ref());
    }
    if ps.underline {
        keys.push(unsafe { NSUnderlineStyleAttributeName });
        vals.push(underline.as_ref());
    }
    if let Some(p) = para {
        keys.push(unsafe { NSParagraphStyleAttributeName });
        vals.push(p.as_ref());
    }
    NSDictionary::from_slices(&keys, &vals)
}

// ---------------------------------------------------------------------------
// The printed view: an NSTextView that draws the Notepad++ header/footer
// (left / middle / right parts) in the page margins.
// ---------------------------------------------------------------------------

pub(crate) struct PrintIvars {
    header: Option<[String; 3]>,
    footer: Option<[String; 3]>,
    vars: HeaderVars,
}

define_class!(
    #[unsafe(super(NSTextView, objc2_app_kit::NSText, objc2_app_kit::NSView, objc2_app_kit::NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNPrintTextView"]
    #[ivars = PrintIvars]
    pub(crate) struct PrintTextView;

    unsafe impl NSObjectProtocol for PrintTextView {}

    impl PrintTextView {
        #[unsafe(method(drawPageBorderWithSize:))]
        fn draw_page_border(&self, border: NSSize) {
            self.draw_decorations(border);
        }
    }
);

impl PrintTextView {
    fn new(mtm: MainThreadMarker, frame: NSRect, ivars: PrintIvars) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ivars);
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// Draw header and footer on the current page. AppKit calls
    /// drawPageBorderWithSize: per page; the documented way to draw in page
    /// coordinates is to temporarily make the view's frame the page.
    #[allow(deprecated)]
    fn draw_decorations(&self, border: NSSize) {
        let iv = self.ivars();
        if iv.header.is_none() && iv.footer.is_none() {
            return;
        }
        let Some(op) = NSPrintOperation::currentOperation(self.mtm()) else { return };
        let page = op.currentPage().max(1) as usize;
        let info = op.printInfo();
        let (left, right, top, bottom) = (info.leftMargin(), info.rightMargin(), info.topMargin(), info.bottomMargin());
        let font = NSFont::systemFontOfSize(9.0);
        let color = NSColor::blackColor();
        let keys: [&NSAttributedStringKey; 2] = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
        let vals: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
        let attrs = NSDictionary::from_slices(&keys, &vals);
        let line_h = font.ascender() - font.descender();

        let saved = self.frame();
        self.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), border));
        self.lockFocus();
        // The text view is flipped: y grows downwards from the page top.
        let rows = [(iv.header.as_ref(), (top - line_h) / 2.0), (iv.footer.as_ref(), border.height - (bottom + line_h) / 2.0)];
        for (parts, y) in rows {
            let Some(parts) = parts else { continue };
            for (i, part) in parts.iter().enumerate() {
                let text = expand_header(part, &iv.vars, page).replace(['\t', '\n', '\r'], " ");
                if text.trim().is_empty() {
                    continue;
                }
                let t = ns(&text);
                let w = unsafe { t.sizeWithAttributes(Some(&attrs)).width };
                let x = match i {
                    0 => left,
                    1 => (border.width - w) / 2.0,
                    _ => border.width - right - w,
                };
                unsafe { t.drawAtPoint_withAttributes(NSPoint::new(x, y.max(0.0)), Some(&attrs)) };
            }
        }
        self.unlockFocus();
        self.setFrame(saved);
    }
}

impl App {
    /// Print the current document; `show_dialog` false = Print Now.
    pub(crate) fn print_document(&mut self, show_dialog: bool) {
        let mtm = self.mtm;
        let Some(doc) = self.docs.get(self.cur) else { return };
        let sci = &self.sci;
        let st = &self.settings;

        // Notepad++ prints only the selection when there is one.
        let (sel_start, sel_end) = sci.selection();
        let (start, end) = if sel_end > sel_start { (sel_start, sel_end) } else { (0, sci.length()) };
        sci.send(SCI_COLOURISE, start, end as isize);
        let bytes = sci.text_bytes(start, end);
        let styles = styles_of_range(sci, start, end);
        let first_line = sci.line_from_pos(start);
        let last_line = sci.line_from_pos(end);
        let tab_width = sci.call(SCI_GETTABWIDTH).max(1) as usize;
        let (text, runs) = layout(&bytes, &styles, first_line, last_line, st.print_line_numbers, tab_width);

        // Page geometry.
        let info = NSPrintInfo::sharedPrintInfo();
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticalPagination(NSPrintingPaginationMode::Automatic);
        info.setHorizontallyCentered(false);
        info.setVerticallyCentered(false);
        let paper = info.paperSize();
        let width = (paper.width - info.leftMargin() - info.rightMargin()).max(72.0);

        // Styles → attribute dictionaries, deduplicated by their printed
        // look so adjacent runs that print the same are merged.
        let mode = st.print_colour_mode;
        let default_style = query_style(sci, STYLE_DEFAULT as u8, mode);
        let page_back = default_style.back;
        let mut used: Vec<u8> = runs.iter().map(|r| r.style).collect();
        used.sort_unstable();
        used.dedup();
        let mut classes: Vec<PrintStyle> = vec![default_style.clone()];
        let mut class_of: HashMap<u8, usize> = HashMap::new();
        for &s in &used {
            let ps = query_style(sci, s, mode);
            let idx = match classes.iter().position(|c| *c == ps) {
                Some(i) => i,
                None => {
                    classes.push(ps);
                    classes.len() - 1
                }
            };
            class_of.insert(s, idx);
        }

        // Wrapped lines continue under the text, not under the line number.
        let para = NSMutableParagraphStyle::new();
        if st.print_line_numbers {
            let digits = (last_line + 1).to_string().len();
            let ln = attributes(mtm, &query_style(sci, LINE_NUMBER_STYLE, mode), page_back, None);
            let prefix = format!("{}  ", "9".repeat(digits));
            let w = unsafe { ns(&prefix).sizeWithAttributes(Some(&ln)).width };
            para.setHeadIndent(w);
        }
        let base_attrs = attributes(mtm, &default_style, page_back, Some(&para));
        let class_attrs: Vec<Attrs> = classes.iter().map(|c| attributes(mtm, c, page_back, None)).collect();

        let attr = unsafe {
            NSMutableAttributedString::initWithString_attributes(NSMutableAttributedString::alloc(), &ns(&text), Some(&base_attrs))
        };
        attr.beginEditing();
        let flush = |p: Option<(usize, usize, usize)>| {
            if let Some((s, l, c)) = p {
                if c != 0 {
                    unsafe { attr.addAttributes_range(&class_attrs[c], NSRange::new(s, l)) };
                }
            }
        };
        let mut pending: Option<(usize, usize, usize)> = None; // (start, len, class)
        for r in &runs {
            let c = class_of.get(&r.style).copied().unwrap_or(0);
            match &mut pending {
                Some((s, l, pc)) if *pc == c && *s + *l == r.start => *l += r.len,
                _ => {
                    flush(pending.take());
                    pending = Some((r.start, r.len, c));
                }
            }
        }
        flush(pending.take());
        attr.endEditing();

        // The printed view.
        let name = doc.display_name();
        let full_path = doc.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone());
        let vars = HeaderVars::now(&full_path, &name);
        let header = (st.print_header && st.print_header_parts.iter().any(|p| !p.trim().is_empty())).then(|| st.print_header_parts.clone());
        let footer = (st.print_footer && st.print_footer_parts.iter().any(|p| !p.trim().is_empty())).then(|| st.print_footer_parts.clone());
        let tv = PrintTextView::new(
            mtm,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, 100.0)),
            PrintIvars { header, footer, vars },
        );
        tv.setEditable(false);
        tv.setSelectable(false);
        tv.setRichText(true);
        tv.setHorizontallyResizable(false);
        tv.setVerticallyResizable(true);
        tv.setTextContainerInset(NSSize::new(0.0, 0.0));
        tv.setDrawsBackground(true);
        tv.setBackgroundColor(&crate::styles::ns_color(page_back));
        unsafe {
            if let Some(storage) = tv.textStorage() {
                storage.setAttributedString(&attr);
            }
            if let (Some(lm), Some(tc)) = (tv.layoutManager(), tv.textContainer()) {
                tc.setWidthTracksTextView(true);
                lm.ensureLayoutForTextContainer(&tc);
                let used = lm.usedRectForTextContainer(&tc);
                tv.setFrameSize(NSSize::new(width, used.size.height.ceil().max(1.0)));
                // Freeze the layout: drawPageBorderWithSize: temporarily
                // resizes the view, which must not re-wrap the document.
                tc.setWidthTracksTextView(false);
                tc.setHeightTracksTextView(false);
            }
            tv.setVerticallyResizable(false);
        }

        // AppKit's own header/footer (title, date, page) is replaced by ours.
        let flag = NSNumber::new_bool(false);
        unsafe { info.dictionary().insert(NSPrintHeaderAndFooter, flag.as_ref()) };
        let op = NSPrintOperation::printOperationWithView_printInfo(&tv, &info);
        op.setShowsPrintPanel(show_dialog);
        op.setShowsProgressPanel(true);
        op.setJobTitle(Some(&ns(&name)));
        op.runOperation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs_text(text: &str, runs: &[Run]) -> Vec<(String, u8)> {
        let u: Vec<u16> = text.encode_utf16().collect();
        runs.iter().map(|r| (String::from_utf16_lossy(&u[r.start..r.start + r.len]), r.style)).collect()
    }

    #[test]
    fn layout_styles_and_line_ends() {
        let bytes = b"ab\r\ncd\rx\n";
        let styles = [1, 2, 0, 0, 3, 3, 0, 4, 0];
        let (t, runs) = layout(bytes, &styles, 0, 3, false, 4);
        assert_eq!(t, "ab\ncd\nx\n");
        let expect: Vec<(String, u8)> =
            [("a", 1), ("b", 2), ("\n", 0), ("cd", 3), ("\n", 0), ("x", 4), ("\n", 0)].iter().map(|(s, n)| (s.to_string(), *n)).collect();
        assert_eq!(runs_text(&t, &runs), expect);
    }

    #[test]
    fn layout_line_numbers_tabs_and_utf16() {
        let text = "a\tb\n\u{1F600}é";
        let styles = vec![5u8; text.len()];
        let (t, runs) = layout(text.as_bytes(), &styles, 8, 9, true, 4);
        assert_eq!(t, " 9  a   b\n10  \u{1F600}é");
        let r = runs_text(&t, &runs);
        assert_eq!(r[0], (" 9  ".to_string(), LINE_NUMBER_STYLE));
        assert_eq!(r[1], ("a   b\n".to_string(), 5));
        assert_eq!(r[2], ("10  ".to_string(), LINE_NUMBER_STYLE));
        assert_eq!(r[3], ("\u{1F600}é".to_string(), 5));
        let last = runs.last().unwrap();
        assert_eq!(last.start + last.len, t.encode_utf16().count());
    }

    #[test]
    fn layout_control_chars_and_invalid_utf8() {
        let (t, _) = layout(b"a\x00\xFFb", &[0; 4], 0, 0, false, 4);
        assert_eq!(t, "a\u{2400}\u{FFFD}b");
    }

    #[test]
    fn header_variables() {
        let v = HeaderVars {
            full_path: "/tmp/dir/file.rs".into(),
            file_name: "file.rs".into(),
            short_date: "12/18/26".into(),
            long_date: "Friday, December 18, 2026".into(),
            time: "21:14".into(),
        };
        assert_eq!(expand_header("$(FULL_CURRENT_PATH)", &v, 1), "/tmp/dir/file.rs");
        assert_eq!(expand_header("$(FILE_NAME) - $(NAME_PART)$(EXT_PART)", &v, 1), "file.rs - file.rs");
        assert_eq!(expand_header("$(CURRENT_DIRECTORY)", &v, 1), "/tmp/dir");
        assert_eq!(expand_header("$(SHORT_DATE) $(TIME)", &v, 1), "12/18/26 21:14");
        assert_eq!(expand_header("$(LONG_DATE)", &v, 1), "Friday, December 18, 2026");
        assert_eq!(expand_header("Page $(CURRENT_PRINTING_PAGE)", &v, 3), "Page 3");
        assert_eq!(expand_header("p$(CURRENT_PRINTING_DOC_PAGE)", &v, 12), "p12");
        assert_eq!(expand_header("plain $(UNKNOWN)", &v, 1), "plain $(UNKNOWN)");
    }

    #[test]
    fn colour_modes() {
        let (fg, bg) = (0x112233, 0x202020);
        assert_eq!(print_colours(0, 5, fg, bg), (fg, bg));
        assert_eq!(print_colours(2, 5, fg, bg), (0, WHITE));
        assert_eq!(print_colours(3, 5, fg, bg), (fg, WHITE));
        assert_eq!(print_colours(4, 5, fg, bg), (fg, WHITE));
        assert_eq!(print_colours(4, STYLE_DEFAULT as u8, fg, bg), (fg, WHITE));
        assert_eq!(print_colours(4, STYLE_BRACELIGHT as u8, fg, bg), (fg, bg));
        assert_eq!(print_colours(1, 5, 0x000000, WHITE), (WHITE, 0x000000));
        // Line numbers print on white unless "screen colours".
        assert_eq!(print_colours(0, LINE_NUMBER_STYLE, fg, bg), (fg, WHITE));
        assert_eq!(print_colours(5, LINE_NUMBER_STYLE, fg, bg), (fg, bg));
    }

    #[test]
    fn inverted_light_matches_scintilla() {
        assert_eq!(inverted_light(0x000000), WHITE);
        assert_eq!(inverted_light(WHITE), 0x000000);
        assert_eq!(inverted_light(0x808080), 0x7F7F7F);
        assert_eq!(bgr_to_rgb(0x332211), 0x112233);
    }
}

impl App {
    /// Notepad++ Preferences ▸ Print: line numbers, colour mode, header and footer.
    pub(crate) fn show_print_settings(&mut self) {
        use crate::dialogs::Form;
        let st = &self.settings;
        let mut f = Form::new(
            self.mtm,
            "Print Settings",
            "Header and footer variables: $(FULL_CURRENT_PATH), $(CURRENT_DIRECTORY), $(FILE_NAME), $(NAME_PART), $(EXT_PART), $(SHORT_DATE), $(LONG_DATE), $(TIME), $(CURRENT_PRINTING_PAGE).",
            460.0,
        );
        let line_numbers = f.check("Print line numbers", st.print_line_numbers);
        let modes: Vec<String> = ["WYSIWYG", "Invert", "Black on white", "No background colour", "No background colour, default background", "Screen colours"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mode = f.popup("Colour:", &modes, st.print_colour_mode as usize);
        let header = f.check("Print header", st.print_header);
        let h: Vec<usize> = ["Header left:", "Header middle:", "Header right:"].iter().zip(&st.print_header_parts).map(|(l, v)| f.field(l, v, 340.0)).collect();
        let footer = f.check("Print footer", st.print_footer);
        let ft: Vec<usize> = ["Footer left:", "Footer middle:", "Footer right:"].iter().zip(&st.print_footer_parts).map(|(l, v)| f.field(l, v, 340.0)).collect();
        if f.run(&["OK", "Cancel"]) != 0 {
            return;
        }
        let st = &mut self.settings;
        st.print_line_numbers = f.checked(line_numbers);
        st.print_colour_mode = f.selected(mode).min(5) as u8;
        st.print_header = f.checked(header);
        st.print_footer = f.checked(footer);
        for i in 0..3 {
            st.print_header_parts[i] = f.text(h[i]);
            st.print_footer_parts[i] = f.text(ft[i]);
        }
        let _ = st.save();
    }
}
