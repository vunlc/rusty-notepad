//! Search ▸ Incremental Search: the find-as-you-type bar shown above the
//! status bar (Notepad++ `FindIncrementDlg`).

use crate::app::{with_app, App, INDIC_FOUND};
use crate::dialogs::{checkbox, label, rect, ClosureTarget};
use crate::scintilla_consts::*;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSButton, NSSearchField, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSString};

pub const INCSEARCH_H: f64 = 30.0;

pub struct IncSearchBar {
    pub view: Retained<NSView>,
    pub field: Retained<NSSearchField>,
    pub match_case: Retained<NSButton>,
    pub highlight: Retained<NSButton>,
    pub status: Retained<NSTextField>,
    _targets: Vec<Retained<ClosureTarget>>,
}

impl IncSearchBar {
    fn new(mtm: MainThreadMarker) -> IncSearchBar {
        let view = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 800.0, INCSEARCH_H));
        let mut targets = Vec::new();
        let mut btn = |title: &str, x: f64, w: f64, f: fn(&mut App)| {
            let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(title), None, None, mtm) };
            b.setFrame(rect(x, 3.0, w, 24.0));
            let t = ClosureTarget::new(mtm, move || {
                with_app(f);
            });
            t.attach(&b);
            targets.push(t);
            view.addSubview(&b);
            b
        };
        btn("✕", 4.0, 30.0, |a| a.hide_incremental_search());
        view.addSubview(&label(mtm, "Find:", rect(40.0, 6.0, 40.0, 18.0)));
        btn("<", 300.0, 32.0, |a| a.incremental_search(false, true));
        btn(">", 334.0, 32.0, |a| a.incremental_search(true, true));
        let field = NSSearchField::initWithFrame(NSSearchField::alloc(mtm), rect(82.0, 4.0, 212.0, 22.0));
        unsafe { field.setSendsSearchStringImmediately(true) };
        let t = ClosureTarget::new(mtm, || {
            with_app(|a| a.incremental_search(true, false));
        });
        t.attach(&field);
        targets.push(t);
        view.addSubview(&field);
        let highlight = checkbox(mtm, "Highlight all", true, rect(376.0, 6.0, 110.0, 18.0));
        let match_case = checkbox(mtm, "Match case", false, rect(488.0, 6.0, 100.0, 18.0));
        for b in [&highlight, &match_case] {
            let t = ClosureTarget::new(mtm, || {
                with_app(|a| a.incremental_search(true, false));
            });
            t.attach(b);
            targets.push(t);
            view.addSubview(b);
        }
        let status = label(mtm, "", rect(594.0, 6.0, 260.0, 18.0));
        view.addSubview(&status);
        IncSearchBar { view, field, match_case, highlight, status, _targets: targets }
    }
}

impl App {
    pub(crate) fn incsearch_visible(&self) -> bool {
        self.incsearch.as_ref().map(|b| !b.view.isHidden()).unwrap_or(false)
    }

    pub(crate) fn show_incremental_search(&mut self) {
        if self.incsearch.is_none() {
            let bar = IncSearchBar::new(self.mtm);
            if let Some(c) = self.window.contentView() {
                c.addSubview(&bar.view);
            }
            self.incsearch = Some(bar);
        }
        let sel = self.sci.selected_text();
        if let Some(b) = &self.incsearch {
            b.view.setHidden(false);
            if !sel.is_empty() && !sel.contains('\n') {
                b.field.setStringValue(&NSString::from_str(&sel));
            }
            self.window.makeFirstResponder(Some(&b.field));
        }
        self.layout();
    }

    pub(crate) fn hide_incremental_search(&mut self) {
        if let Some(b) = &self.incsearch {
            b.view.setHidden(true);
        }
        self.clear_indicator(INDIC_FOUND);
        self.layout();
        self.sci.set_focus();
    }

    /// Commands bound while the bar is visible (Enter/⇧Enter equivalents).
    pub(crate) fn incremental_search_command(&mut self, id: isize) {
        match id - crate::cmd::INCSEARCH_BASE {
            0 => self.incremental_search(true, true),
            1 => self.incremental_search(false, true),
            _ => self.hide_incremental_search(),
        }
    }

    fn clear_indicator(&self, ind: usize) {
        let len = self.sci.length();
        self.sci.send(SCI_SETINDICATORCURRENT, ind, 0);
        self.sci.send(SCI_INDICATORCLEARRANGE, 0, len as isize);
    }

    /// Search for the bar's text. `step` moves past the current match.
    pub(crate) fn incremental_search(&mut self, forward: bool, step: bool) {
        let Some(b) = &self.incsearch else { return };
        let text = b.field.stringValue().to_string();
        let case = b.match_case.state() == objc2_app_kit::NSControlStateValueOn;
        let hl = b.highlight.state() == objc2_app_kit::NSControlStateValueOn;
        let status = b.status.clone();
        self.clear_indicator(INDIC_FOUND);
        if text.is_empty() {
            status.setStringValue(&NSString::from_str(""));
            return;
        }
        let s = &self.sci;
        let flags = if case { SCFIND_MATCHCASE } else { 0 };
        s.send(SCI_SETSEARCHFLAGS, flags as usize, 0);
        let len = s.length();
        let (a, e) = s.selection();
        let find = |from: usize, to: usize| {
            s.send(SCI_SETTARGETRANGE, from, to as isize);
            let r = s.send_bytes(SCI_SEARCHINTARGET, text.as_bytes());
            (r >= 0).then(|| (r as usize, s.call(SCI_GETTARGETEND) as usize))
        };
        // Typing searches again from the start of the current match.
        let found = if forward {
            let from = if step { e } else { a };
            find(from, len).or_else(|| find(0, len))
        } else {
            find(a, 0).or_else(|| find(len, 0))
        };
        let mut count = 0;
        if hl {
            s.send(SCI_SETINDICATORCURRENT, INDIC_FOUND, 0);
            let mut pos = 0;
            while let Some((x, y)) = find(pos, len) {
                s.send(SCI_INDICATORFILLRANGE, x, (y - x) as isize);
                count += 1;
                pos = if y > x { y } else { x + 1 };
                if pos >= len || count > 100_000 {
                    break;
                }
            }
        }
        match found {
            Some((x, y)) => {
                s.set_sel(x, y);
                s.send(SCI_SCROLLRANGE, y, x as isize);
                let msg = if hl { format!("{count} matches") } else { String::new() };
                status.setStringValue(&NSString::from_str(&msg));
            }
            None => status.setStringValue(&NSString::from_str("Phrase not found")),
        }
    }
}
