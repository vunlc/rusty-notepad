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

fn text_field(mtm: MainThreadMarker, value: &str, frame: NSRect) -> Retained<NSTextField> {
    let f = NSTextField::textFieldWithString(&s(value), mtm);
    f.setFrame(frame);
    f
}

fn label(mtm: MainThreadMarker, text: &str, frame: NSRect) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&s(text), mtm);
    l.setFrame(frame);
    l
}

fn checkbox(mtm: MainThreadMarker, title: &str, on: bool, frame: NSRect) -> Retained<NSButton> {
    let b = unsafe { NSButton::checkboxWithTitle_target_action(&s(title), None, None, mtm) };
    b.setFrame(frame);
    b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
    b
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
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
    let h = 400.0;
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

    y -= 6.0;
    let checks: Vec<(&str, bool)> = vec![
        ("Auto-indent", st.auto_indent),
        ("Auto-close brackets and quotes", st.auto_close_brackets),
        ("Brace highlighting", st.brace_highlight),
        ("Smart highlighting", st.smart_highlight),
        ("Remember current session for next launch", st.remember_session),
        ("Enable session snapshot and periodic backup (no prompt for unsaved files on quit)", st.backup_unsaved),
        ("Detect files changed by other programs", st.check_file_changes),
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
    true
}
