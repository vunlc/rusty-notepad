//! Modal dialogs built on NSAlert / NSOpenPanel / NSSavePanel: the macOS
//! counterparts of Notepad++'s message boxes, GoToLineDlg, ColumnEditorDlg
//! and (a compact) Preferences dialog.

use crate::config::Settings;
use crate::encoding::Eol;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSModalResponseOK, NSOpenPanel,
    NSPopUpButton, NSSavePanel, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString, NSURL};
use std::path::{Path, PathBuf};

pub const FIRST: isize = 1000;

fn s(x: &str) -> Retained<NSString> {
    NSString::from_str(x)
}

/// Show an alert; returns the index of the clicked button.
pub fn alert(mtm: MainThreadMarker, title: &str, text: &str, buttons: &[&str], warning: bool) -> usize {
    let a = NSAlert::new(mtm);
    a.setMessageText(&s(title));
    a.setInformativeText(&s(text));
    a.setAlertStyle(if warning { NSAlertStyle::Warning } else { NSAlertStyle::Informational });
    for b in buttons {
        a.addButtonWithTitle(&s(b));
    }
    let r = a.runModal();
    (r - FIRST).max(0) as usize
}

pub fn info(mtm: MainThreadMarker, title: &str, text: &str) {
    alert(mtm, title, text, &["OK"], false);
}

/// Save / Don't Save / Cancel → Some(true) save, Some(false) discard, None cancel.
pub fn ask_save(mtm: MainThreadMarker, name: &str) -> Option<bool> {
    match alert(
        mtm,
        &format!("Save file \"{name}\"?"),
        "Your changes will be lost if you don't save them.",
        &["Save", "Cancel", "Don't Save"],
        true,
    ) {
        0 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

pub fn text_field(mtm: MainThreadMarker, value: &str, frame: NSRect) -> Retained<NSTextField> {
    let f = NSTextField::textFieldWithString(&s(value), mtm);
    f.setFrame(frame);
    f
}

pub fn label(mtm: MainThreadMarker, text: &str, frame: NSRect) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&s(text), mtm);
    l.setFrame(frame);
    l
}

pub fn checkbox(mtm: MainThreadMarker, title: &str, on: bool, frame: NSRect) -> Retained<NSButton> {
    let b = unsafe { NSButton::checkboxWithTitle_target_action(&s(title), None, None, mtm) };
    b.setFrame(frame);
    b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    b
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// Prompt for a single line of text.
pub fn prompt(mtm: MainThreadMarker, title: &str, text: &str, default: &str) -> Option<String> {
    let a = NSAlert::new(mtm);
    a.setMessageText(&s(title));
    a.setInformativeText(&s(text));
    a.addButtonWithTitle(&s("OK"));
    a.addButtonWithTitle(&s("Cancel"));
    let field = text_field(mtm, default, rect(0.0, 0.0, 300.0, 24.0));
    a.setAccessoryView(Some(&field));
    a.layout();
    a.window().setInitialFirstResponder(Some(&field));
    if a.runModal() == FIRST {
        Some(field.stringValue().to_string())
    } else {
        None
    }
}

pub fn open_files(mtm: MainThreadMarker, dir: Option<&Path>) -> Vec<PathBuf> {
    let p = NSOpenPanel::openPanel(mtm);
    p.setAllowsMultipleSelection(true);
    p.setCanChooseFiles(true);
    p.setCanChooseDirectories(false);
    if let Some(d) = dir {
        p.setDirectoryURL(Some(&NSURL::fileURLWithPath(&s(&d.to_string_lossy()))));
    }
    if p.runModal() != NSModalResponseOK {
        return vec![];
    }
    p.URLs().iter().filter_map(|u| u.path().map(|x| PathBuf::from(x.to_string()))).collect()
}

pub fn choose_dir(mtm: MainThreadMarker, start: Option<&Path>) -> Option<PathBuf> {
    let p = NSOpenPanel::openPanel(mtm);
    p.setCanChooseFiles(false);
    p.setCanChooseDirectories(true);
    p.setAllowsMultipleSelection(false);
    if let Some(d) = start {
        p.setDirectoryURL(Some(&NSURL::fileURLWithPath(&s(&d.to_string_lossy()))));
    }
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    p.URLs().iter().next().and_then(|u| u.path()).map(|x| PathBuf::from(x.to_string()))
}

pub fn save_file(mtm: MainThreadMarker, name: &str, dir: Option<&Path>) -> Option<PathBuf> {
    let p = NSSavePanel::savePanel(mtm);
    p.setNameFieldStringValue(&s(name));
    p.setCanCreateDirectories(true);
    p.setAllowsOtherFileTypes(true);
    if let Some(d) = dir {
        p.setDirectoryURL(Some(&NSURL::fileURLWithPath(&s(&d.to_string_lossy()))));
    }
    if p.runModal() != NSModalResponseOK {
        return None;
    }
    p.URL().and_then(|u| u.path()).map(|x| PathBuf::from(x.to_string()))
}

/// Go To line dialog (GoToLineDlg): returns the 1-based line.
pub fn goto_line(mtm: MainThreadMarker, current: usize, max: usize) -> Option<usize> {
    let r = prompt(mtm, "Go To Line", &format!("You are here: {current}\nYou want to go to (1 – {max}):"), "")?;
    r.trim().parse::<usize>().ok().map(|n| n.clamp(1, max.max(1)))
}

pub enum ColumnInsert {
    Text(String),
    Numbers { initial: i64, increment: i64, repeat: usize, leading_zeros: bool, radix: u32 },
}

/// Column Editor (columnEditor.cpp): insert text or a number sequence.
pub fn column_editor(mtm: MainThreadMarker) -> Option<ColumnInsert> {
    let a = NSAlert::new(mtm);
    a.setMessageText(&s("Column / Multi-Selection Editor"));
    a.setInformativeText(&s("Inserted at the caret column of each line from the current line to the end of the column selection (or of the document)."));
    a.addButtonWithTitle(&s("OK"));
    a.addButtonWithTitle(&s("Cancel"));
    let v = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 380.0, 200.0));
    let text_mode = unsafe { NSButton::radioButtonWithTitle_target_action(&s("Text to Insert"), None, None, mtm) };
    text_mode.setFrame(rect(0.0, 172.0, 200.0, 20.0));
    text_mode.setState(NSControlStateValueOn);
    let text = text_field(mtm, "", rect(20.0, 146.0, 340.0, 24.0));
    let num_mode = unsafe { NSButton::radioButtonWithTitle_target_action(&s("Number to Insert"), None, None, mtm) };
    num_mode.setFrame(rect(0.0, 116.0, 200.0, 20.0));
    let fields = [("Initial number:", "1", 88.0), ("Increase by:", "1", 60.0), ("Repeat:", "1", 32.0)];
    let mut tf = Vec::new();
    for (l, d, y) in fields {
        v.addSubview(&label(mtm, l, rect(20.0, y, 110.0, 20.0)));
        let f = text_field(mtm, d, rect(135.0, y - 2.0, 80.0, 24.0));
        v.addSubview(&f);
        tf.push(f);
    }
    let zeros = checkbox(mtm, "Leading zeros", false, rect(230.0, 88.0, 140.0, 20.0));
    let format = NSPopUpButton::new(mtm);
    format.setFrame(rect(230.0, 56.0, 140.0, 26.0));
    for f in ["Dec", "Hex", "Oct", "Bin"] {
        format.addItemWithTitle(&s(f));
    }
    v.addSubview(&text_mode);
    v.addSubview(&text);
    v.addSubview(&num_mode);
    v.addSubview(&zeros);
    v.addSubview(&format);
    a.setAccessoryView(Some(&v));
    a.layout();
    a.window().setInitialFirstResponder(Some(&text));
    if a.runModal() != FIRST {
        return None;
    }
    if num_mode.state() == NSControlStateValueOn {
        let num = |f: &NSTextField| f.stringValue().to_string().trim().parse::<i64>().unwrap_or(0);
        let radix = match format.indexOfSelectedItem() {
            1 => 16,
            2 => 8,
            3 => 2,
            _ => 10,
        };
        Some(ColumnInsert::Numbers {
            initial: num(&tf[0]),
            increment: num(&tf[1]),
            repeat: num(&tf[2]).max(1) as usize,
            leading_zeros: zeros.state() == NSControlStateValueOn,
            radix,
        })
    } else {
        Some(ColumnInsert::Text(text.stringValue().to_string()))
    }
}

/// Compact Preferences dialog. Returns true when the user pressed OK
/// (settings are then updated in place).
pub fn preferences(mtm: MainThreadMarker, st: &mut Settings) -> bool {
    let a = NSAlert::new(mtm);
    a.setMessageText(&s("Preferences"));
    a.setInformativeText(&s("Editing, new document and backup settings."));
    a.addButtonWithTitle(&s("OK"));
    a.addButtonWithTitle(&s("Cancel"));
    let w = 460.0;
    let h = 616.0;
    let v = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, w, h));
    let mut y = h - 26.0;
    let row = |y: &mut f64| {
        let r = *y;
        *y -= 28.0;
        r
    };

    let r = row(&mut y);
    v.addSubview(&label(mtm, "Font:", rect(0.0, r + 2.0, 110.0, 20.0)));
    let font = text_field(mtm, &st.font_name, rect(115.0, r, 200.0, 24.0));
    let size = text_field(mtm, &st.font_size.to_string(), rect(325.0, r, 50.0, 24.0));
    v.addSubview(&font);
    v.addSubview(&size);
    v.addSubview(&label(mtm, "pt", rect(380.0, r + 2.0, 30.0, 20.0)));

    let r = row(&mut y);
    v.addSubview(&label(mtm, "Tab size:", rect(0.0, r + 2.0, 110.0, 20.0)));
    let tab = text_field(mtm, &st.tab_width.to_string(), rect(115.0, r, 50.0, 24.0));
    v.addSubview(&tab);
    let spaces = checkbox(mtm, "Replace by space", st.use_spaces, rect(180.0, r + 2.0, 200.0, 20.0));
    v.addSubview(&spaces);

    let r = row(&mut y);
    v.addSubview(&label(mtm, "New document EOL:", rect(0.0, r + 2.0, 130.0, 20.0)));
    let eol = NSPopUpButton::new(mtm);
    eol.setFrame(rect(135.0, r - 1.0, 170.0, 26.0));
    for e in ["Windows (CR LF)", "Unix (LF)", "Macintosh (CR)"] {
        eol.addItemWithTitle(&s(e));
    }
    eol.selectItemAtIndex(match st.default_eol {
        Eol::CrLf => 0,
        Eol::Lf => 1,
        Eol::Cr => 2,
    });
    v.addSubview(&eol);

    let r = row(&mut y);
    v.addSubview(&label(mtm, "Vertical edge column:", rect(0.0, r + 2.0, 140.0, 20.0)));
    let edge = text_field(mtm, &st.edge_column.to_string(), rect(145.0, r, 60.0, 24.0));
    v.addSubview(&edge);
    v.addSubview(&label(mtm, "(0 = none)", rect(212.0, r + 2.0, 100.0, 20.0)));

    let r = row(&mut y);
    v.addSubview(&label(mtm, "Date/time format:", rect(0.0, r + 2.0, 140.0, 20.0)));
    let datefmt = text_field(mtm, &st.date_time_format, rect(145.0, r, 200.0, 24.0));
    v.addSubview(&datefmt);

    let r = row(&mut y);
    v.addSubview(&label(mtm, "Localization:", rect(0.0, r + 2.0, 140.0, 20.0)));
    let langs = crate::localization::available();
    let ui_lang = NSPopUpButton::new(mtm);
    ui_lang.setFrame(rect(145.0, r - 1.0, 220.0, 26.0));
    for (_, name) in &langs {
        ui_lang.addItemWithTitle(&s(name));
    }
    if let Some(i) = langs.iter().position(|(stem, _)| *stem == st.ui_language) {
        ui_lang.selectItemAtIndex(i as isize);
    }
    v.addSubview(&ui_lang);

    let r = row(&mut y);
    v.addSubview(&label(mtm, "Auto-completion:", rect(0.0, r + 2.0, 140.0, 20.0)));
    let ac = NSPopUpButton::new(mtm);
    ac.setFrame(rect(145.0, r - 1.0, 200.0, 26.0));
    for t in ["Off", "Function completion", "Word completion", "Function and word completion"] {
        ac.addItemWithTitle(&s(t));
    }
    ac.selectItemAtIndex(st.ac_mode.min(3) as isize);
    v.addSubview(&ac);
    v.addSubview(&label(mtm, "from char", rect(350.0, r + 2.0, 62.0, 20.0)));
    let ac_from = text_field(mtm, &st.ac_from_char.to_string(), rect(412.0, r, 40.0, 24.0));
    v.addSubview(&ac_from);

    let r = row(&mut y);
    let large = checkbox(mtm, "Large file restriction from", st.large_file_restriction, rect(0.0, r + 2.0, 200.0, 20.0));
    v.addSubview(&large);
    let large_mb = text_field(mtm, &st.large_file_size_mb.to_string(), rect(205.0, r, 60.0, 24.0));
    v.addSubview(&large_mb);
    v.addSubview(&label(mtm, "MB (no syntax highlighting, wrap, …)", rect(270.0, r + 2.0, 190.0, 20.0)));

    y -= 6.0;
    let checks: Vec<(&str, bool)> = vec![
        ("Auto-indent", st.auto_indent),
        ("Auto-close brackets and quotes", st.auto_close_brackets),
        ("Brace highlighting", st.brace_highlight),
        ("Smart highlighting", st.smart_highlight),
        ("Remember current session for next launch", st.remember_session),
        ("Enable session snapshot and periodic backup (no prompt for unsaved files on quit)", st.backup_unsaved),
        ("Detect files changed by other programs", st.check_file_changes),
        ("Auto-completion: ignore numbers", st.ac_ignore_numbers),
        ("Function parameters hint on input", st.ac_param_hint),
        ("Auto-insert closing HTML/XML tag", st.ac_close_tag),
        ("Open binary files in the hex editor", st.hex_open_binary),
    ];
    let mut boxes = Vec::new();
    for (t, on) in checks {
        let r = row(&mut y);
        let b = checkbox(mtm, t, on, rect(0.0, r, w, 20.0));
        b.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        v.addSubview(&b);
        boxes.push(b);
    }

    a.setAccessoryView(Some(&v));
    a.layout();
    if a.runModal() != FIRST {
        return false;
    }
    let num = |f: &NSTextField| f.stringValue().to_string().trim().parse::<u32>().ok();
    let fname = font.stringValue().to_string();
    if !fname.trim().is_empty() {
        st.font_name = fname.trim().to_string();
    }
    if let Some(v) = num(&size).filter(|v| (6..=72).contains(v)) {
        st.font_size = v;
    }
    if let Some(v) = num(&tab).filter(|v| (1..=16).contains(v)) {
        st.tab_width = v;
    }
    st.use_spaces = spaces.state() == NSControlStateValueOn;
    st.default_eol = match eol.indexOfSelectedItem() {
        0 => Eol::CrLf,
        2 => Eol::Cr,
        _ => Eol::Lf,
    };
    st.edge_column = num(&edge).unwrap_or(0);
    let df = datefmt.stringValue().to_string();
    if !df.trim().is_empty() {
        st.date_time_format = df;
    }
    let on = |b: &NSButton| b.state() == NSControlStateValueOn;
    st.auto_indent = on(&boxes[0]);
    st.auto_close_brackets = on(&boxes[1]);
    st.brace_highlight = on(&boxes[2]);
    st.smart_highlight = on(&boxes[3]);
    st.remember_session = on(&boxes[4]);
    st.backup_unsaved = on(&boxes[5]);
    st.check_file_changes = on(&boxes[6]);
    st.ac_ignore_numbers = on(&boxes[7]);
    st.ac_param_hint = on(&boxes[8]);
    st.ac_close_tag = on(&boxes[9]);
    st.hex_open_binary = on(&boxes[10]);
    st.large_file_restriction = on(&large);
    if let Some(v) = num(&large_mb).filter(|v| (1..=1_000_000).contains(v)) {
        st.large_file_size_mb = v as u64;
    }
    st.ac_mode = ac.indexOfSelectedItem().clamp(0, 3) as _;
    if let Some(v) = num(&ac_from).filter(|v| (1..=9).contains(v)) {
        st.ac_from_char = v as _;
    }
    if let Some((stem, _)) = langs.get(ui_lang.indexOfSelectedItem().max(0) as usize) {
        st.ui_language = stem.clone();
    }
    true
}

// ---------------------------------------------------------------------------
// Small form builder for NSAlert-based dialogs, plus a closure action target
// so controls can update each other while the dialog is open.
// ---------------------------------------------------------------------------

use objc2::{define_class, msg_send, sel, DefinedClass};
use objc2_foundation::NSObjectProtocol;
use objc2_app_kit::{NSColorWell, NSControl, NSScrollView, NSTextView};
use std::cell::RefCell;

define_class!(
    #[unsafe(super(objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNClosureTarget"]
    #[ivars = RefCell<Option<Box<dyn Fn()>>>]
    pub struct ClosureTarget;

    unsafe impl NSObjectProtocol for ClosureTarget {}

    impl ClosureTarget {
        #[unsafe(method(fire:))]
        fn fire(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            if let Some(f) = &*self.ivars().borrow() {
                f();
            }
        }
    }
);

impl ClosureTarget {
    pub fn new(mtm: MainThreadMarker, f: impl Fn() + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(RefCell::new(Some(Box::new(f))));
        unsafe { msg_send![super(this), init] }
    }

    /// Make `ctrl` call this closure on its action.
    pub fn attach(&self, ctrl: &NSControl) {
        unsafe {
            ctrl.setTarget(Some(self));
            ctrl.setAction(Some(sel!(fire:)));
        }
    }
}

fn vw(v: &NSView) -> Retained<NSView> {
    objc2::Message::retain(v)
}

pub enum Control {
    Field(Retained<NSTextField>),
    Check(Retained<NSButton>),
    Popup(Retained<NSPopUpButton>),
    Area(Retained<NSTextView>),
    Color(Retained<NSColorWell>),
}

/// Rows laid out top to bottom in an NSAlert accessory view.
pub struct Form {
    mtm: MainThreadMarker,
    title: String,
    text: String,
    width: f64,
    rows: Vec<(f64, Vec<Retained<NSView>>)>,
    pub controls: Vec<Control>,
    targets: Vec<Retained<ClosureTarget>>,
    label_width: f64,
}

impl Form {
    pub fn new(mtm: MainThreadMarker, title: &str, text: &str, width: f64) -> Form {
        Form { mtm, title: title.into(), text: text.into(), width, rows: Vec::new(), controls: Vec::new(), targets: Vec::new(), label_width: 110.0 }
    }

    pub fn set_label_width(&mut self, w: f64) {
        self.label_width = w;
    }

    fn row_with_label(&mut self, lbl: &str, ctrl: Retained<NSView>, h: f64, width: f64) {
        let mut views = Vec::new();
        let x = if lbl.is_empty() {
            0.0
        } else {
            let l = label(self.mtm, lbl, rect(0.0, h - 22.0, self.label_width - 6.0, 20.0));
            views.push(vw(&l));
            self.label_width
        };
        let w = width.min(self.width - x);
        ctrl.setFrame(rect(x, 0.0, w, h));
        views.push(ctrl);
        self.rows.push((h + 6.0, views));
    }

    pub fn note(&mut self, text: &str) {
        let lines = text.lines().count().max(1) as f64;
        let l = label(self.mtm, text, rect(0.0, 0.0, self.width, 17.0 * lines));
        self.rows.push((17.0 * lines + 6.0, vec![vw(&l)]));
    }

    pub fn field(&mut self, lbl: &str, value: &str, width: f64) -> usize {
        let f = text_field(self.mtm, value, rect(0.0, 0.0, width, 24.0));
        self.row_with_label(lbl, vw(&f.clone()), 24.0, width);
        self.controls.push(Control::Field(f));
        self.controls.len() - 1
    }

    pub fn check(&mut self, title: &str, on: bool) -> usize {
        let b = checkbox(self.mtm, title, on, rect(0.0, 0.0, self.width, 20.0));
        let x = if self.label_width > 0.0 { 0.0 } else { 0.0 };
        b.setFrame(rect(x, 0.0, self.width, 20.0));
        self.rows.push((24.0, vec![vw(&b.clone())]));
        self.controls.push(Control::Check(b));
        self.controls.len() - 1
    }

    pub fn popup(&mut self, lbl: &str, items: &[String], sel: usize) -> usize {
        let p = NSPopUpButton::new(self.mtm);
        for it in items {
            p.addItemWithTitle(&s(it));
        }
        if sel < items.len() {
            p.selectItemAtIndex(sel as isize);
        }
        self.row_with_label(lbl, vw(&p.clone()), 26.0, self.width);
        self.controls.push(Control::Popup(p));
        self.controls.len() - 1
    }

    pub fn color(&mut self, lbl: &str, c: Option<u32>) -> usize {
        let w = NSColorWell::new(self.mtm);
        if let Some(c) = c {
            w.setColor(&crate::styles::ns_color(c));
        }
        self.row_with_label(lbl, vw(&w.clone()), 24.0, 60.0);
        self.controls.push(Control::Color(w));
        self.controls.len() - 1
    }

    pub fn area(&mut self, lbl: &str, value: &str, height: f64) -> usize {
        let sv = NSScrollView::initWithFrame(NSScrollView::alloc(self.mtm), rect(0.0, 0.0, self.width, height));
        sv.setHasVerticalScroller(true);
        sv.setBorderType(objc2_app_kit::NSBorderType::BezelBorder);
        let tv = NSTextView::initWithFrame(NSTextView::alloc(self.mtm), rect(0.0, 0.0, self.width, height));
        tv.setString(&s(value));
        tv.setRichText(false);
        tv.setFont(Some(&NSFont::userFixedPitchFontOfSize(12.0).unwrap_or_else(|| NSFont::systemFontOfSize(12.0))));
        tv.setAutomaticQuoteSubstitutionEnabled(false);
        tv.setAutomaticDashSubstitutionEnabled(false);
        sv.setDocumentView(Some(&tv));
        if !lbl.is_empty() {
            self.note(lbl);
        }
        self.rows.push((height + 6.0, vec![vw(&sv)]));
        self.controls.push(Control::Area(tv));
        self.controls.len() - 1
    }

    /// Several checkboxes side by side on one row; returns their indices.
    pub fn checks_row(&mut self, items: &[(&str, bool)]) -> Vec<usize> {
        let w = self.width / items.len().max(1) as f64;
        let mut views = Vec::new();
        let mut ids = Vec::new();
        for (i, (title, on)) in items.iter().enumerate() {
            let b = checkbox(self.mtm, title, *on, rect(w * i as f64, 0.0, w - 4.0, 20.0));
            views.push(vw(&b));
            self.controls.push(Control::Check(b));
            ids.push(self.controls.len() - 1);
        }
        self.rows.push((24.0, views));
        ids
    }

    /// Several labelled colour wells side by side on one row; returns
    /// their indices.
    pub fn colors_row(&mut self, items: &[(&str, Option<u32>)]) -> Vec<usize> {
        let w = self.width / items.len().max(1) as f64;
        let lw = (w - 66.0).min(self.label_width).max(0.0);
        let mut views = Vec::new();
        let mut ids = Vec::new();
        for (i, (lbl, c)) in items.iter().enumerate() {
            let x = w * i as f64;
            let l = label(self.mtm, lbl, rect(x, 2.0, lw - 6.0, 20.0));
            views.push(vw(&l));
            let well = NSColorWell::new(self.mtm);
            if let Some(c) = c {
                well.setColor(&crate::styles::ns_color(*c));
            }
            well.setFrame(rect(x + lw, 0.0, 60.0, 24.0));
            views.push(vw(&well));
            self.controls.push(Control::Color(well));
            ids.push(self.controls.len() - 1);
        }
        self.rows.push((30.0, views));
        ids
    }

    /// Run `f` when control `i` fires its action.
    pub fn on_change(&mut self, i: usize, f: impl Fn() + 'static) {
        let t = ClosureTarget::new(self.mtm, f);
        match &self.controls[i] {
            Control::Field(c) => t.attach(c),
            Control::Check(c) => t.attach(c),
            Control::Popup(c) => t.attach(c),
            Control::Color(c) => t.attach(c),
            Control::Area(_) => {}
        }
        self.targets.push(t);
    }

    pub fn field_ref(&self, i: usize) -> Retained<NSTextField> {
        match &self.controls[i] {
            Control::Field(f) => f.clone(),
            _ => panic!("not a field"),
        }
    }

    pub fn popup_ref(&self, i: usize) -> Retained<NSPopUpButton> {
        match &self.controls[i] {
            Control::Popup(p) => p.clone(),
            _ => panic!("not a popup"),
        }
    }

    pub fn check_ref(&self, i: usize) -> Retained<NSButton> {
        match &self.controls[i] {
            Control::Check(p) => p.clone(),
            _ => panic!("not a checkbox"),
        }
    }

    pub fn area_ref(&self, i: usize) -> Retained<NSTextView> {
        match &self.controls[i] {
            Control::Area(p) => p.clone(),
            _ => panic!("not a text area"),
        }
    }

    pub fn color_ref(&self, i: usize) -> Retained<NSColorWell> {
        match &self.controls[i] {
            Control::Color(p) => p.clone(),
            _ => panic!("not a colour well"),
        }
    }

    /// Show the dialog; returns the index of the clicked button.
    pub fn run(&self, buttons: &[&str]) -> usize {
        let a = NSAlert::new(self.mtm);
        a.setMessageText(&s(&self.title));
        a.setInformativeText(&s(&self.text));
        for b in buttons {
            a.addButtonWithTitle(&s(b));
        }
        let h: f64 = self.rows.iter().map(|r| r.0).sum();
        let v = NSView::initWithFrame(NSView::alloc(self.mtm), rect(0.0, 0.0, self.width, h));
        let mut y = h;
        for (rh, views) in &self.rows {
            y -= rh;
            for view in views {
                let f = view.frame();
                view.setFrameOrigin(NSPoint::new(f.origin.x, y + f.origin.y));
                v.addSubview(view);
            }
        }
        a.setAccessoryView(Some(&v));
        a.layout();
        if let Some(Control::Field(f)) = self.controls.first() {
            a.window().setInitialFirstResponder(Some(f));
        }
        (a.runModal() - FIRST).max(0) as usize
    }

    pub fn text(&self, i: usize) -> String {
        match &self.controls[i] {
            Control::Field(f) => f.stringValue().to_string(),
            Control::Area(t) => t.string().to_string(),
            Control::Popup(p) => p.titleOfSelectedItem().map(|t| t.to_string()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn checked(&self, i: usize) -> bool {
        matches!(&self.controls[i], Control::Check(b) if b.state() == NSControlStateValueOn)
    }

    pub fn selected(&self, i: usize) -> usize {
        match &self.controls[i] {
            Control::Popup(p) => p.indexOfSelectedItem().max(0) as usize,
            _ => 0,
        }
    }

    #[allow(dead_code)]
    pub fn color_value(&self, i: usize) -> Option<u32> {
        match &self.controls[i] {
            Control::Color(w) => crate::styles::color_from_ns(&w.color()),
            _ => None,
        }
    }
}

/// Tools ▸ hash ▸ Generate…: text plus "treat each line as a separate string".
pub fn hash_input(mtm: MainThreadMarker, title: &str, prompt: &str) -> Option<(String, bool)> {
    let mut f = Form::new(mtm, title, prompt, 440.0);
    let area = f.area("", "", 160.0);
    let per_line = f.check("Treat each line as a separate string", false);
    if f.run(&["Generate", "Cancel"]) != 0 {
        return None;
    }
    Some((f.text(area), f.checked(per_line)))
}
