//! Find / Replace / Mark / Find in Files dialog and the search results
//! panel — the counterpart of Notepad++'s FindReplaceDlg.cpp and its
//! "Search results" docking window.

use crate::app::{App, ResultTarget, INDIC_FOUND, MARK_BOOKMARK};
use crate::config::Settings;
use crate::dialogs;
use crate::encoding;
use crate::scintilla_consts::*;
use crate::search::{Match, Matcher, SearchMode, SearchOptions};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSColor, NSComboBox, NSControlStateValueOff, NSControlStateValueOn, NSFont, NSPanel, NSTextField,
    NSView, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use std::path::{Path, PathBuf};

pub const BTN_NEXT: isize = 900;
pub const BTN_PREV: isize = 901;
pub const BTN_COUNT: isize = 902;
pub const BTN_FINDALL_CUR: isize = 903;
pub const BTN_FINDALL_ALL: isize = 904;
pub const BTN_REPLACE: isize = 905;
pub const BTN_REPLACE_ALL: isize = 906;
pub const BTN_REPLACE_ALL_ALL: isize = 907;
pub const BTN_MARK_ALL: isize = 908;
pub const BTN_CLEAR_MARKS: isize = 909;
pub const BTN_FIND_IN_FILES: isize = 910;
pub const BTN_REPLACE_IN_FILES: isize = 911;
pub const BTN_BROWSE: isize = 912;
pub const BTN_CLOSE: isize = 913;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FindTab {
    Find,
    Replace,
    Files,
    Mark,
}

pub struct FindPanel {
    pub panel: Retained<NSPanel>,
    find: Retained<NSComboBox>,
    replace: Retained<NSComboBox>,
    dir: Retained<NSTextField>,
    filters: Retained<NSTextField>,
    subfolders: Retained<NSButton>,
    hidden: Retained<NSButton>,
    backward: Retained<NSButton>,
    whole_word: Retained<NSButton>,
    match_case: Retained<NSButton>,
    wrap: Retained<NSButton>,
    in_selection: Retained<NSButton>,
    #[allow(dead_code)]
    mode_normal: Retained<NSButton>,
    mode_extended: Retained<NSButton>,
    mode_regex: Retained<NSButton>,
    dot_nl: Retained<NSButton>,
    bookmark_line: Retained<NSButton>,
    purge: Retained<NSButton>,
    status: Retained<NSTextField>,
    buttons: Vec<(isize, Retained<NSButton>)>,
}

const W: f64 = 800.0;
const H: f64 = 440.0;

fn r(x: f64, top: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, H - top - h), NSSize::new(w, h))
}

fn on(b: &NSButton) -> bool {
    b.state() == NSControlStateValueOn
}

fn set_on(b: &NSButton, v: bool) {
    b.setState(if v { NSControlStateValueOn } else { NSControlStateValueOff });
}

impl FindPanel {
    pub fn new(mtm: MainThreadMarker, target: &AnyObject, st: &Settings) -> FindPanel {
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            NSRect::new(NSPoint::new(200.0, 200.0), NSSize::new(W, H)),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::UtilityWindow,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setFloatingPanel(true);
        panel.setHidesOnDeactivate(true);
        panel.setBecomesKeyOnlyIfNeeded(false);
        let content: Retained<NSView> = panel.contentView().expect("panel content");

        let label = |text: &str, frame: NSRect| {
            let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            l.setFrame(frame);
            l.setAlignment(objc2_app_kit::NSTextAlignment::Right);
            content.addSubview(&l);
            l
        };
        let combo = |frame: NSRect| {
            let c = NSComboBox::new(mtm);
            c.setFrame(frame);
            c.setCompletes(true);
            c.setNumberOfVisibleItems(12);
            content.addSubview(&c);
            c
        };
        let checkbox = |title: &str, frame: NSRect, v: bool| {
            let b = unsafe { NSButton::checkboxWithTitle_target_action(&NSString::from_str(title), None, None, mtm) };
            b.setFrame(frame);
            set_on(&b, v);
            content.addSubview(&b);
            b
        };
        let radio = |title: &str, frame: NSRect, v: bool| {
            let b = unsafe { NSButton::radioButtonWithTitle_target_action(&NSString::from_str(title), Some(target), Some(sel!(radioChanged:)), mtm) };
            b.setFrame(frame);
            set_on(&b, v);
            content.addSubview(&b);
            b
        };

        label("Find what:", r(8.0, 16.0, 100.0, 20.0));
        let find = combo(r(112.0, 13.0, 380.0, 26.0));
        label("Replace with:", r(8.0, 50.0, 100.0, 20.0));
        let replace = combo(r(112.0, 47.0, 380.0, 26.0));
        label("Directory:", r(8.0, 84.0, 100.0, 20.0));
        let dir = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
        dir.setFrame(r(112.0, 81.0, 340.0, 24.0));
        content.addSubview(&dir);
        label("Filters:", r(8.0, 116.0, 100.0, 20.0));
        let filters = NSTextField::textFieldWithString(&NSString::from_str("*.*"), mtm);
        filters.setFrame(r(112.0, 113.0, 160.0, 24.0));
        content.addSubview(&filters);
        let subfolders = checkbox("In all sub-folders", r(282.0, 116.0, 140.0, 20.0), true);
        let hidden = checkbox("In hidden folders", r(282.0, 138.0, 150.0, 20.0), false);

        let o = &st.search;
        let backward = checkbox("Backward direction", r(14.0, 178.0, 200.0, 20.0), false);
        let whole_word = checkbox("Match whole word only", r(14.0, 202.0, 200.0, 20.0), o.whole_word);
        let match_case = checkbox("Match case", r(14.0, 226.0, 200.0, 20.0), o.match_case);
        let wrap = checkbox("Wrap around", r(14.0, 250.0, 200.0, 20.0), o.wrap);
        let in_selection = checkbox("In selection", r(14.0, 274.0, 200.0, 20.0), false);

        let mode_box = NSTextField::labelWithString(&NSString::from_str("Search Mode"), mtm);
        mode_box.setFrame(r(236.0, 178.0, 200.0, 20.0));
        mode_box.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
        content.addSubview(&mode_box);
        let mode_normal = radio("Normal", r(236.0, 202.0, 240.0, 20.0), o.mode == SearchMode::Normal);
        let mode_extended = radio("Extended (\\n, \\r, \\t, \\0, \\x…)", r(236.0, 226.0, 250.0, 20.0), o.mode == SearchMode::Extended);
        let mode_regex = radio("Regular expression", r(236.0, 250.0, 150.0, 20.0), o.mode == SearchMode::Regex);
        let dot_nl = checkbox(". matches newline", r(390.0, 250.0, 135.0, 20.0), o.dot_matches_newline);
        let mark_lbl = NSTextField::labelWithString(&NSString::from_str("Mark"), mtm);
        mark_lbl.setFrame(r(236.0, 284.0, 200.0, 20.0));
        mark_lbl.setFont(Some(&NSFont::boldSystemFontOfSize(12.0)));
        content.addSubview(&mark_lbl);
        let bookmark_line = checkbox("Bookmark line", r(236.0, 308.0, 130.0, 20.0), false);
        let purge = checkbox("Purge for each search", r(370.0, 308.0, 160.0, 20.0), false);

        let status = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        status.setFrame(r(14.0, H - 32.0, 500.0, 20.0));
        status.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
        content.addSubview(&status);

        let specs: &[(isize, &str)] = &[
            (BTN_NEXT, "Find Next"),
            (BTN_PREV, "Find Previous"),
            (BTN_COUNT, "Count"),
            (BTN_FINDALL_CUR, "Find All in Current Document"),
            (BTN_FINDALL_ALL, "Find All in All Opened Documents"),
            (BTN_REPLACE, "Replace"),
            (BTN_REPLACE_ALL, "Replace All"),
            (BTN_REPLACE_ALL_ALL, "Replace All in All Opened Documents"),
            (BTN_MARK_ALL, "Mark All"),
            (BTN_CLEAR_MARKS, "Clear all marks"),
            (BTN_FIND_IN_FILES, "Find All in Files"),
            (BTN_REPLACE_IN_FILES, "Replace in Files"),
        ];
        let mut buttons = Vec::new();
        for (i, (tag, title)) in specs.iter().enumerate() {
            let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), Some(target), Some(sel!(command:)), mtm) };
            b.setFrame(r(528.0, 12.0 + i as f64 * 33.0, 262.0, 30.0));
            b.setTag(*tag);
            content.addSubview(&b);
            buttons.push((*tag, b));
        }
        let browse = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str("…"), Some(target), Some(sel!(command:)), mtm) };
        browse.setFrame(r(456.0, 79.0, 36.0, 28.0));
        browse.setTag(BTN_BROWSE);
        content.addSubview(&browse);

        let fp = FindPanel {
            panel,
            find,
            replace,
            dir,
            filters,
            subfolders,
            hidden,
            backward,
            whole_word,
            match_case,
            wrap,
            in_selection,
            mode_normal,
            mode_extended,
            mode_regex,
            dot_nl,
            bookmark_line,
            purge,
            status,
            buttons,
        };
        fp.set_history(&st.find_history, &st.replace_history);
        if let Some(f) = st.find_history.first() {
            fp.find.setStringValue(&NSString::from_str(f));
        }
        fp
    }

    fn set_history(&self, find: &[String], replace: &[String]) {
        for (combo, list) in [(&self.find, find), (&self.replace, replace)] {
            combo.removeAllItems();
            for s in list {
                unsafe { combo.addItemWithObjectValue(&NSString::from_str(s)) };
            }
        }
    }

    pub fn pattern(&self) -> String {
        self.find.stringValue().to_string()
    }
    pub fn replacement(&self) -> String {
        self.replace.stringValue().to_string()
    }

    pub fn options(&self) -> SearchOptions {
        SearchOptions {
            mode: if on(&self.mode_regex) {
                SearchMode::Regex
            } else if on(&self.mode_extended) {
                SearchMode::Extended
            } else {
                SearchMode::Normal
            },
            match_case: on(&self.match_case),
            whole_word: on(&self.whole_word),
            wrap: on(&self.wrap),
            dot_matches_newline: on(&self.dot_nl),
            in_selection: on(&self.in_selection),
        }
    }

    pub fn store_into(&self, st: &mut Settings) {
        let mut o = self.options();
        o.in_selection = false;
        st.search = o;
    }

    pub fn set_status(&self, msg: &str, kind: StatusKind) {
        self.status.setStringValue(&NSString::from_str(msg));
        let color = match kind {
            StatusKind::NotFound => NSColor::systemRedColor(),
            StatusKind::Message => NSColor::systemBlueColor(),
            StatusKind::EndReached => NSColor::systemGreenColor(),
        };
        self.status.setTextColor(Some(&color));
    }

    fn set_default_button(&self, tag: isize) {
        for (t, b) in &self.buttons {
            b.setKeyEquivalent(&NSString::from_str(if *t == tag { "\r" } else { "" }));
        }
    }
}

#[derive(Clone, Copy)]
pub enum StatusKind {
    NotFound,
    Message,
    EndReached,
}

/// A search hit in a file or document, for the results panel.
struct Hit {
    line: usize,
    line_text: String,
    /// match range relative to the line start
    in_line: (usize, usize),
    abs: Match,
}

struct FileHits {
    label: String,
    doc_id: Option<u64>,
    path: Option<PathBuf>,
    hits: Vec<Hit>,
}

impl App {
    pub fn show_find(&mut self, tab: FindTab) {
        if self.find.is_none() {
            let Some(target) = self.delegate_obj() else { return };
            let fp = FindPanel::new(self.mtm, &target, &self.settings);
            // Place it near the top-right of the main window.
            let wf = self.window.frame();
            fp.panel.setFrameTopLeftPoint(NSPoint::new(wf.origin.x + wf.size.width - W - 40.0, wf.origin.y + wf.size.height - 60.0));
            self.find = Some(fp);
            self.apply_theme_chrome();
        }
        let sel = self.sci.selected_text();
        let dir = self.current_doc().path.as_ref().and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()));
        let Some(fp) = &self.find else { return };
        if !sel.is_empty() && !sel.contains('\n') && sel.len() < 1024 {
            fp.find.setStringValue(&NSString::from_str(&sel));
        }
        let (title, default) = match tab {
            FindTab::Find => ("Find", BTN_NEXT),
            FindTab::Replace => ("Replace", BTN_NEXT),
            FindTab::Files => ("Find in Files", BTN_FIND_IN_FILES),
            FindTab::Mark => ("Mark", BTN_MARK_ALL),
        };
        if tab == FindTab::Files && fp.dir.stringValue().to_string().is_empty() {
            if let Some(d) = dir {
                fp.dir.setStringValue(&NSString::from_str(&d));
            }
        }
        // Text selected on several lines → search in selection.
        set_on(&fp.in_selection, sel.contains('\n'));
        fp.panel.setTitle(&NSString::from_str(title));
        fp.set_default_button(default);
        fp.set_status("", StatusKind::Message);
        fp.panel.makeKeyAndOrderFront(None);
        let field: &NSView = if tab == FindTab::Replace && !fp.pattern().is_empty() { &fp.replace } else { &fp.find };
        fp.panel.makeFirstResponder(Some(field));
    }

    pub fn set_find_pattern(&mut self, pat: &str) {
        Settings::push_history(&mut self.settings.find_history, pat);
        if let Some(fp) = &self.find {
            fp.find.setStringValue(&NSString::from_str(pat));
        }
    }

    fn current_query(&mut self) -> (String, String, SearchOptions, bool) {
        match &self.find {
            Some(fp) => {
                let p = fp.pattern();
                let r = fp.replacement();
                let o = fp.options();
                let back = on(&fp.backward);
                Settings::push_history(&mut self.settings.find_history, &p);
                if !r.is_empty() {
                    Settings::push_history(&mut self.settings.replace_history, &r);
                }
                fp.set_history(&self.settings.find_history, &self.settings.replace_history);
                fp.find.setStringValue(&NSString::from_str(&p));
                fp.replace.setStringValue(&NSString::from_str(&r));
                self.settings.search = o.clone();
                (p, r, o, back)
            }
            None => (
                self.settings.find_history.first().cloned().unwrap_or_default(),
                self.settings.replace_history.first().cloned().unwrap_or_default(),
                self.settings.search.clone(),
                false,
            ),
        }
    }

    fn report(&self, msg: &str, kind: StatusKind) {
        match &self.find {
            Some(fp) if fp.panel.isVisible() => fp.set_status(msg, kind),
            _ => self.set_status_message(msg),
        }
    }

    fn matcher(&self, pattern: &str, opts: &SearchOptions) -> Option<Matcher> {
        match Matcher::new(pattern, opts) {
            Ok(m) => Some(m),
            Err(e) => {
                if pattern.is_empty() {
                    self.report("Find: empty search string", StatusKind::NotFound);
                } else {
                    self.report(&format!("Find: Invalid regular expression — {e}"), StatusKind::NotFound);
                }
                None
            }
        }
    }

    pub fn find_button(&mut self, id: isize) {
        match id {
            BTN_NEXT => {
                let back = self.find.as_ref().map(|f| on(&f.backward)).unwrap_or(false);
                self.find_next(!back);
            }
            BTN_PREV => {
                self.find_next(false);
            }
            BTN_COUNT => self.count(),
            BTN_FINDALL_CUR => self.find_all(false),
            BTN_FINDALL_ALL => self.find_all(true),
            BTN_REPLACE => self.replace_one(),
            BTN_REPLACE_ALL => {
                self.replace_all_current(true);
            }
            BTN_REPLACE_ALL_ALL => self.replace_all_opened(),
            BTN_MARK_ALL => self.mark_all(),
            BTN_CLEAR_MARKS => {
                let len = self.sci.length() as isize;
                self.sci.send(SCI_SETINDICATORCURRENT, INDIC_FOUND, 0);
                self.sci.send(SCI_INDICATORCLEARRANGE, 0, len);
                self.report("", StatusKind::Message);
            }
            BTN_FIND_IN_FILES => self.find_in_files(false),
            BTN_REPLACE_IN_FILES => self.find_in_files(true),
            BTN_BROWSE => {
                let start = self.find.as_ref().map(|f| PathBuf::from(f.dir.stringValue().to_string()));
                if let Some(d) = dialogs::choose_dir(self.mtm, start.as_deref()) {
                    if let Some(fp) = &self.find {
                        fp.dir.setStringValue(&NSString::from_str(&d.to_string_lossy()));
                    }
                }
            }
            BTN_CLOSE => {
                if let Some(fp) = &self.find {
                    fp.panel.orderOut(None);
                }
            }
            _ => {}
        }
    }

    /// Search range: whole document, or the selection when "In selection".
    fn search_range(&self, opts: &SearchOptions) -> (usize, usize) {
        if opts.in_selection {
            let (a, b) = self.sci.selection();
            if b > a {
                return (a, b);
            }
        }
        (0, self.sci.length())
    }

    /// FindReplaceDlg::processFindNext.
    pub fn find_next(&mut self, forward: bool) -> bool {
        let (pat, _, opts, _) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return false };
        let text = self.sci.text_cow();
        let (ss, se) = self.sci.selection();
        let len = text.len();
        let mut wrapped = false;
        let hit = if forward {
            let mut from = se;
            if ss == se {
                from = self.sci.current_pos();
            }
            let mut h = m.find_forward(&text, from, len);
            if let Some(x) = h {
                if x.start == x.end && x.start == se && ss == se {
                    h = m.find_forward(&text, next_boundary(&text, from), len);
                }
            }
            if h.is_none() && opts.wrap {
                wrapped = true;
                h = m.find_forward(&text, 0, len);
            }
            h
        } else {
            let mut h = m.find_backward(&text, ss, 0);
            if h.is_none() && opts.wrap {
                wrapped = true;
                h = m.find_backward(&text, len, 0);
            }
            h
        };
        match hit {
            Some(h) => {
                self.sci.send(SCI_ENSUREVISIBLE, self.sci.line_from_pos(h.start), 0);
                if forward {
                    self.sci.set_sel(h.start, h.end);
                } else {
                    self.sci.set_sel(h.end, h.start);
                }
                self.sci.scroll_range_into_view(h.start, h.end);
                if wrapped {
                    let msg = if forward {
                        "Find: Found the 1st occurrence from the top. The end of the document has been reached."
                    } else {
                        "Find: Found the 1st occurrence from the bottom. The beginning of the document has been reached."
                    };
                    self.report(msg, StatusKind::EndReached);
                } else {
                    self.report("", StatusKind::Message);
                }
                true
            }
            None => {
                self.report(&format!("Find: Can't find the text \"{pat}\""), StatusKind::NotFound);
                false
            }
        }
    }

    pub(crate) fn count(&mut self) {
        let (pat, _, opts, _) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return };
        let text = self.sci.text_cow();
        let (a, b) = self.search_range(&opts);
        let n = m.iter(&text, a, b).count();
        let scope = if opts.in_selection { "in selection" } else { "in entire file" };
        self.report(&format!("Count: {n} match{} {scope}", if n == 1 { "" } else { "es" }), StatusKind::Message);
    }

    fn replace_one(&mut self) {
        let (pat, rep, opts, back) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return };
        if self.current_doc().read_only {
            self.report("Replace: Cannot replace text. The current document is read only.", StatusKind::NotFound);
            return;
        }
        let text = self.sci.text_cow();
        let (ss, se) = self.sci.selection();
        if se >= ss && m.matches_exactly(&text, ss, se) && !(ss == se && pat.is_empty()) {
            let hit = Match { start: ss, end: se };
            let new = m.expand(&text, hit, &rep);
            drop(text); // borrowed from Scintilla: released before editing
            self.sci.replace_range(ss, se, &new);
            if back {
                self.sci.set_sel(ss, ss);
            } else {
                self.sci.set_sel(ss + new.len(), ss + new.len());
            }
            self.report("Replace: 1 occurrence was replaced. The next occurrence was found.", StatusKind::Message);
            if !self.find_next(!back) {
                self.report("Replace: 1 occurrence was replaced. No more occurrences were found.", StatusKind::EndReached);
            }
        } else {
            self.find_next(!back);
        }
    }

    /// Replace all in the current document; returns the count.
    pub(crate) fn replace_all_current(&mut self, report: bool) -> usize {
        let (pat, rep, opts, _) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return 0 };
        if self.current_doc().read_only {
            if report {
                self.report("Replace All: Cannot replace text. The current document is read only.", StatusKind::NotFound);
            }
            return 0;
        }
        let text = self.sci.text_cow();
        let (a, b) = self.search_range(&opts);
        let (edits, n) = m.replace_all(&text, a, b, &rep);
        drop(text); // borrowed from Scintilla: released before editing
        if n > 0 {
            let s = &self.sci;
            s.call(SCI_BEGINUNDOACTION);
            for (hit, new) in edits.iter().rev() {
                s.replace_range(hit.start, hit.end, new);
            }
            s.call(SCI_ENDUNDOACTION);
        }
        if report {
            let scope = if opts.in_selection { "in selection" } else { "in entire file" };
            self.report(&format!("Replace All: {n} occurrence{} replaced {scope}", if n == 1 { " was" } else { "s were" }), StatusKind::Message);
        }
        n
    }

    fn replace_all_opened(&mut self) {
        let cur = self.cur;
        let mut total = 0;
        for i in 0..self.docs.len() {
            if self.docs[i].hex.is_some() {
                continue; // bytes, not text
            }
            self.switch_to(i);
            total += self.replace_all_current(false);
        }
        self.switch_to(cur);
        self.report(&format!("Replace in Opened Files: {total} occurrences were replaced"), StatusKind::Message);
    }

    pub(crate) fn mark_all(&mut self) {
        let (pat, _, opts, _) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return };
        let (bookmark, purge) = self.find.as_ref().map(|f| (on(&f.bookmark_line), on(&f.purge))).unwrap_or((false, false));
        let s = &self.sci;
        let text = s.text_cow();
        if purge {
            s.send(SCI_SETINDICATORCURRENT, INDIC_FOUND, 0);
            s.send(SCI_INDICATORCLEARRANGE, 0, text.len() as isize);
            if bookmark {
                s.send(SCI_MARKERDELETEALL, MARK_BOOKMARK, 0);
            }
        }
        let (a, b) = self.search_range(&opts);
        s.send(SCI_SETINDICATORCURRENT, INDIC_FOUND, 0);
        let mut n = 0;
        for hit in m.iter(&text, a, b) {
            n += 1;
            if hit.end > hit.start {
                s.send(SCI_INDICATORFILLRANGE, hit.start, (hit.end - hit.start) as isize);
            }
            if bookmark {
                let line = s.line_from_pos(hit.start);
                if s.send(SCI_MARKERGET, line, 0) & (1 << MARK_BOOKMARK) == 0 {
                    s.send(SCI_MARKERADD, line, MARK_BOOKMARK as isize);
                }
            }
        }
        self.report(&format!("Mark: {n} match{}", if n == 1 { "" } else { "es" }), StatusKind::Message);
    }

    fn collect_hits(m: &Matcher, text: &str, from: usize, to: usize) -> Vec<Hit> {
        let mut hits = Vec::new();
        let mut line_starts = vec![0usize];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' || (b == b'\r' && text.as_bytes().get(i + 1) != Some(&b'\n')) {
                line_starts.push(i + 1);
            }
        }
        for h in m.iter(text, from, to) {
            let line = match line_starts.binary_search(&h.start) {
                Ok(i) => i,
                Err(i) => i - 1,
            };
            let ls = line_starts[line];
            let le = line_starts.get(line + 1).copied().unwrap_or(text.len());
            let raw = &text[ls..le];
            let line_text = raw.trim_end_matches(['\r', '\n']).to_string();
            let s = h.start - ls;
            let e = (h.end - ls).min(line_text.len());
            hits.push(Hit { line, line_text, in_line: (s, e.max(s)), abs: h });
        }
        hits
    }

    pub(crate) fn find_all(&mut self, all_docs: bool) {
        let (pat, _, opts, _) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return };
        let mut files = Vec::new();
        if all_docs {
            let cur = self.cur;
            for i in 0..self.docs.len() {
                if self.docs[i].hex.is_some() {
                    continue;
                }
                self.switch_to(i);
                let text = self.sci.text_cow();
                let hits = Self::collect_hits(&m, &text, 0, text.len());
                if !hits.is_empty() {
                    let d = &self.docs[i];
                    files.push(FileHits { label: d.full_name(), doc_id: Some(d.id), path: d.path.clone(), hits });
                }
            }
            self.switch_to(cur);
        } else {
            let text = self.sci.text_cow();
            let (a, b) = self.search_range(&opts);
            let hits = Self::collect_hits(&m, &text, a, b);
            let d = self.current_doc();
            if !hits.is_empty() {
                files.push(FileHits { label: d.full_name(), doc_id: Some(d.id), path: d.path.clone(), hits });
            }
        }
        let searched = if all_docs { self.docs.len() } else { 1 };
        let total = self.show_results(&pat, &opts, files, searched);
        self.report(&format!("{total} hits"), StatusKind::Message);
    }

    /// Find (or Replace) in Files.
    fn find_in_files(&mut self, replace: bool) {
        let (pat, rep, opts, _) = self.current_query();
        let Some(m) = self.matcher(&pat, &opts) else { return };
        let Some(fp) = &self.find else { return };
        let dir = PathBuf::from(fp.dir.stringValue().to_string().trim());
        let filters = fp.filters.stringValue().to_string();
        let recursive = on(&fp.subfolders);
        let hidden = on(&fp.hidden);
        if !dir.is_dir() {
            self.report("Find in Files: the directory is invalid", StatusKind::NotFound);
            return;
        }
        if replace
            && dialogs::alert(
                self.mtm,
                "Replace in Files",
                &format!("Are you sure you want to replace all occurrences of \"{pat}\" with \"{rep}\" in all files matching \"{filters}\" in\n{}?", dir.display()),
                &["Replace", "Cancel"],
                true,
            ) != 0
        {
            return;
        }
        let (include, exclude) = parse_filters(&filters);
        let mut paths = Vec::new();
        collect_files(&dir, recursive, hidden, &include, &exclude, &mut paths, 0);
        paths.sort();
        let mut files = Vec::new();
        let mut replaced_total = 0;
        let searched = paths.len();
        for p in paths {
            let Ok(meta) = std::fs::metadata(&p) else { continue };
            if meta.len() > 64 * 1024 * 1024 {
                continue;
            }
            // Files open in the editor are searched in their buffer.
            if let Some(i) = self.find_doc_by_path(&p) {
                let cur = self.cur;
                self.switch_to(i);
                let text = self.sci.text_cow();
                let hits = Self::collect_hits(&m, &text, 0, text.len());
                if replace && !hits.is_empty() {
                    replaced_total += self.replace_all_current(false);
                } else if !hits.is_empty() {
                    let d = &self.docs[i];
                    files.push(FileHits { label: p.to_string_lossy().to_string(), doc_id: Some(d.id), path: Some(p.clone()), hits });
                }
                self.switch_to(cur);
                continue;
            }
            let Ok(bytes) = std::fs::read(&p) else { continue };
            let enc = encoding::detect_encoding(&bytes);
            if encoding::looks_binary(&bytes, enc) {
                continue;
            }
            let decoded = encoding::decode_as(&bytes, enc);
            let text = decoded.text;
            if replace {
                let (edits, n) = m.replace_all(&text, 0, text.len(), &rep);
                if n > 0 {
                    let mut out = String::with_capacity(text.len());
                    let mut last = 0;
                    for (h, new) in &edits {
                        out.push_str(&text[last..h.start]);
                        out.push_str(new);
                        last = h.end;
                    }
                    out.push_str(&text[last..]);
                    let (bytes, _) = encoding::encode(&out, enc);
                    if std::fs::write(&p, bytes).is_ok() {
                        replaced_total += n;
                    }
                }
            } else {
                let hits = Self::collect_hits(&m, &text, 0, text.len());
                if !hits.is_empty() {
                    files.push(FileHits { label: p.to_string_lossy().to_string(), doc_id: None, path: Some(p.clone()), hits });
                }
            }
        }
        if replace {
            self.report(&format!("Replace in Files: {replaced_total} occurrences were replaced"), StatusKind::Message);
            self.check_file_changes();
        } else {
            let total = self.show_results(&pat, &opts, files, searched);
            self.report(&format!("Find in Files: {total} hits in {searched} files searched"), StatusKind::Message);
        }
    }

    /// Fill the search results panel (Notepad++ "Search results" format).
    fn show_results(&mut self, pat: &str, opts: &SearchOptions, files: Vec<FileHits>, searched: usize) -> usize {
        let total: usize = files.iter().map(|f| f.hits.len()).sum();
        let mode = match opts.mode {
            SearchMode::Normal => "Normal",
            SearchMode::Extended => "Extended",
            SearchMode::Regex => "Regular expression",
        };
        let mut text = String::new();
        let mut styles: Vec<(usize, usize, i32)> = Vec::new(); // (start, len, style)
        let mut targets: Vec<Option<ResultTarget>> = Vec::new();
        let mut folds: Vec<isize> = Vec::new();
        let header = format!(
            "Search \"{}\" ({} hit{} in {} file{} of {} searched) [{}]",
            pat,
            total,
            if total == 1 { "" } else { "s" },
            files.len(),
            if files.len() == 1 { "" } else { "s" },
            searched,
            mode
        );
        styles.push((text.len(), header.len(), SCE_SEARCHRESULT_SEARCH_HEADER as i32));
        text.push_str(&header);
        text.push('\n');
        targets.push(None);
        folds.push((SC_FOLDLEVELBASE | SC_FOLDLEVELHEADERFLAG) as isize);
        for f in &files {
            let line = format!("  {} ({} hit{})", f.label, f.hits.len(), if f.hits.len() == 1 { "" } else { "s" });
            styles.push((text.len(), line.len(), SCE_SEARCHRESULT_FILE_HEADER as i32));
            text.push_str(&line);
            text.push('\n');
            targets.push(None);
            folds.push((SC_FOLDLEVELBASE + 1) as isize | SC_FOLDLEVELHEADERFLAG as isize);
            let mut last_line = usize::MAX;
            for h in &f.hits {
                if h.line == last_line {
                    continue; // one result line per source line, like Notepad++
                }
                last_line = h.line;
                let prefix = format!("\tLine {}: ", h.line + 1);
                let mut shown = h.line_text.clone();
                if shown.len() > 1024 {
                    let mut cut = 1024;
                    while !shown.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    shown.truncate(cut);
                }
                let line_start = text.len();
                styles.push((line_start, prefix.len(), SCE_SEARCHRESULT_LINE_NUMBER as i32));
                text.push_str(&prefix);
                // Highlight every hit on this line.
                for hh in f.hits.iter().filter(|x| x.line == h.line) {
                    let (s, e) = hh.in_line;
                    if e <= shown.len() && e > s {
                        styles.push((line_start + prefix.len() + s, e - s, SCE_SEARCHRESULT_WORD2SEARCH as i32));
                    }
                }
                text.push_str(&shown);
                text.push('\n');
                targets.push(Some(ResultTarget { doc_id: f.doc_id, path: f.path.clone(), start: h.abs.start, end: h.abs.end }));
                folds.push((SC_FOLDLEVELBASE + 2) as isize);
            }
        }
        self.fill_results(&text, styles, targets, &folds);
        total
    }

    /// Put prepared text, styles, click targets and fold levels into the
    /// results panel and show it.
    fn fill_results(&mut self, text: &str, styles: Vec<(usize, usize, i32)>, targets: Vec<Option<ResultTarget>>, folds: &[isize]) {
        let r = &self.results;
        r.send(SCI_SETREADONLY, 0, 0);
        r.set_text(text);
        r.send(SCI_STARTSTYLING, 0, 0);
        r.send(SCI_SETSTYLING, text.len(), SCE_SEARCHRESULT_DEFAULT as isize);
        for (start, len, style) in styles {
            r.send(SCI_STARTSTYLING, start, 0);
            r.send(SCI_SETSTYLING, len, style as isize);
        }
        for (i, lv) in folds.iter().enumerate() {
            r.send(SCI_SETFOLDLEVEL, i, *lv);
        }
        r.send(SCI_SETREADONLY, 1, 0);
        r.call(SCI_EMPTYUNDOBUFFER);
        r.goto_pos(0);
        self.results_targets = targets;
        if !self.results_visible {
            self.results_visible = true;
            self.layout();
        }
    }

    /// A list of problems in the current document (e.g. schema validation
    /// errors) in the results panel; each line jumps to its range.
    pub(crate) fn show_problem_report(&mut self, header: &str, problems: &[(usize, usize, String)]) {
        let mut text = String::new();
        let mut styles: Vec<(usize, usize, i32)> = Vec::new();
        let mut targets: Vec<Option<ResultTarget>> = Vec::new();
        let mut folds: Vec<isize> = Vec::new();
        styles.push((0, header.len(), SCE_SEARCHRESULT_SEARCH_HEADER as i32));
        text.push_str(header);
        text.push('\n');
        targets.push(None);
        folds.push((SC_FOLDLEVELBASE | SC_FOLDLEVELHEADERFLAG) as isize);
        let (label, doc_id, path) = {
            let d = self.current_doc();
            (d.full_name(), d.id, d.path.clone())
        };
        let n = problems.len();
        let file_line = format!("  {label} ({n} problem{})", if n == 1 { "" } else { "s" });
        styles.push((text.len(), file_line.len(), SCE_SEARCHRESULT_FILE_HEADER as i32));
        text.push_str(&file_line);
        text.push('\n');
        targets.push(None);
        folds.push((SC_FOLDLEVELBASE + 1) as isize | SC_FOLDLEVELHEADERFLAG as isize);
        for (start, end, msg) in problems {
            let prefix = format!("\tLine {}: ", self.sci.line_from_pos(*start) + 1);
            styles.push((text.len(), prefix.len(), SCE_SEARCHRESULT_LINE_NUMBER as i32));
            text.push_str(&prefix);
            text.push_str(&msg.replace(['\n', '\r'], " "));
            text.push('\n');
            targets.push(Some(ResultTarget { doc_id: Some(doc_id), path: path.clone(), start: *start, end: *end }));
            folds.push((SC_FOLDLEVELBASE + 2) as isize);
        }
        self.fill_results(&text, styles, targets, &folds);
    }

    pub fn goto_result_line(&mut self, line: usize) {
        let Some(Some(t)) = self.results_targets.get(line).cloned() else { return };
        let idx = t.doc_id.and_then(|id| self.docs.iter().position(|d| d.id == id)).or_else(|| t.path.as_ref().and_then(|p| self.find_doc_by_path(p)));
        let idx = match idx {
            Some(i) => i,
            None => match t.path.as_ref().map(|p| self.open_file(p)) {
                Some(Ok(i)) => i,
                _ => return,
            },
        };
        self.switch_to(idx);
        let len = self.sci.length();
        let (s, e) = (t.start.min(len), t.end.min(len));
        self.sci.send(SCI_ENSUREVISIBLE, self.sci.line_from_pos(s), 0);
        self.sci.set_sel(s, e);
        self.sci.scroll_range_into_view(s, e);
        self.sci.send(SCI_VERTICALCENTRECARET, 0, 0);
        self.results.send(SCI_GOTOLINE, line, 0);
        self.sci.set_focus();
    }

    pub fn step_result(&mut self, next: bool) {
        if self.results_targets.is_empty() {
            return;
        }
        let cur = self.results.line_from_pos(self.results.current_pos()) as isize;
        let n = self.results_targets.len() as isize;
        let mut i = cur;
        for _ in 0..n {
            i = if next { (i + 1) % n } else { (i - 1 + n) % n };
            if self.results_targets[i as usize].is_some() {
                self.goto_result_line(i as usize);
                return;
            }
        }
    }
}

fn next_boundary(text: &str, pos: usize) -> usize {
    let mut p = pos + 1;
    while p < text.len() && !text.is_char_boundary(p) {
        p += 1;
    }
    p.min(text.len())
}

/// "*.rs *.txt !*.min.js" → (include, exclude) patterns.
pub fn parse_filters(s: &str) -> (Vec<String>, Vec<String>) {
    let mut inc = Vec::new();
    let mut exc = Vec::new();
    for f in s.split(|c: char| c == ' ' || c == ';' || c == ',').filter(|x| !x.is_empty()) {
        if let Some(x) = f.strip_prefix('!') {
            exc.push(x.to_lowercase());
        } else {
            inc.push(f.to_lowercase());
        }
    }
    (inc, exc)
}

/// Case-insensitive wildcard match supporting `*` and `?`; `*.*` matches
/// every file (Windows semantics, as in Notepad++).
pub fn wildcard_match(pattern: &str, name: &str) -> bool {
    if pattern == "*.*" || pattern == "*" {
        return true;
    }
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let (mut pi, mut ni) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn collect_files(dir: &Path, recursive: bool, hidden: bool, inc: &[String], exc: &[String], out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 64 || out.len() > 200_000 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !hidden && name.starts_with('.') {
            continue;
        }
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if recursive && !exc.iter().any(|x| wildcard_match(x, &name)) {
                collect_files(&e.path(), recursive, hidden, inc, exc, out, depth + 1);
            }
        } else if ft.is_file() {
            let included = inc.is_empty() || inc.iter().any(|p| wildcard_match(p, &name));
            if included && !exc.iter().any(|p| wildcard_match(p, &name)) {
                out.push(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(wildcard_match("*.rs", "main.RS"));
        assert!(wildcard_match("*.*", "Makefile"));
        assert!(wildcard_match("a?c.txt", "abc.txt"));
        assert!(!wildcard_match("*.rs", "main.rsx"));
        assert!(wildcard_match("*.min.*", "x.min.js"));
    }

    #[test]
    fn filters() {
        let (i, e) = parse_filters("*.rs *.toml !target");
        assert_eq!(i, vec!["*.rs", "*.toml"]);
        assert_eq!(e, vec!["target"]);
    }
}

impl App {
    /// Find in Files with the directory preset (Folder as Workspace ▸ Find in Files).
    pub fn show_find_in_files_dir(&mut self, dir: &Path) {
        self.show_find(FindTab::Files);
        if let Some(fp) = &self.find {
            fp.dir.setStringValue(&NSString::from_str(&dir.to_string_lossy()));
        }
    }
}
