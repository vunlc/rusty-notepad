//! Split view: the second editor view, Move/Clone to Other View, focus
//! switching and synchronized scrolling (Notepad++'s `_mainEditView` /
//! `_subEditView`, `docGotoAnotherEditView`, `switchEditViewTo`).
//!
//! The active view always lives in `App::sci/tabbar/docs/cur`; the
//! inactive one in `App::other`. Activating the other view swaps them, so
//! all editing code keeps working on "the" view.

use crate::app::{with_app, App, Doc};
use crate::sci::SCNotification;
use crate::scintilla_consts::*;
use crate::ui::TabInfo;
use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSBezierPath, NSColor, NSCursor, NSEvent, NSResponder, NSView};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSPoint, NSRect};
use std::cell::Cell;

pub const SPLIT_EDITORS: u8 = 0;
pub const SPLIT_DOCK: u8 = 1;

pub struct SplitterIvars {
    kind: Cell<u8>,
}

define_class!(
    /// Draggable divider between the two editor views, or between the
    /// editors and the docking panels.
    #[unsafe(super(NSView, NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNSplitterView"]
    #[ivars = SplitterIvars]
    pub struct SplitterView;

    unsafe impl NSObjectProtocol for SplitterView {}

    impl SplitterView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            NSColor::windowBackgroundColor().setFill();
            NSBezierPath::fillRect(self.bounds());
            NSColor::separatorColor().setFill();
            let b = self.bounds();
            NSBezierPath::fillRect(NSRect::new(NSPoint::new((b.size.width / 2.0).floor(), 0.0), objc2_foundation::NSSize::new(1.0, b.size.height)));
        }

        #[unsafe(method(resetCursorRects))]
        #[allow(deprecated)]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::resizeLeftRightCursor());
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) {}

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            let kind = self.ivars().kind.get();
            let x = e.locationInWindow().x;
            with_app(|a| a.splitter_dragged(kind, x));
        }
    }
);

impl SplitterView {
    pub fn new(mtm: MainThreadMarker, kind: u8) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SplitterIvars { kind: Cell::new(kind) });
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), objc2_foundation::NSSize::new(crate::app::SPLITTER_W, 10.0));
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

impl App {
    pub fn is_split(&self) -> bool {
        !self.other.docs.is_empty()
    }

    /// Swap the active and inactive views (no UI update).
    pub(crate) fn swap_raw(&mut self) {
        std::mem::swap(&mut self.sci, &mut self.other.sci);
        std::mem::swap(&mut self.tabbar, &mut self.other.tabbar);
        std::mem::swap(&mut self.hex_view, &mut self.other.hex_view);
        std::mem::swap(&mut self.docs, &mut self.other.docs);
        std::mem::swap(&mut self.cur, &mut self.other.cur);
        self.active_pane ^= 1;
    }

    /// Run `f` with the other view temporarily active (for operations over
    /// all open documents). Does nothing when the view is empty.
    pub fn with_other_pane<R>(&mut self, f: impl FnOnce(&mut App) -> R) -> Option<R> {
        if self.other.docs.is_empty() {
            return None;
        }
        self.save_view_state();
        self.swap_raw();
        let swapped_to = self.active_pane;
        let r = f(self);
        // `f` may have emptied the view, which hands over to the other one.
        if self.active_pane == swapped_to {
            if !self.docs.is_empty() {
                self.save_view_state();
            }
            self.swap_raw();
        }
        Some(r)
    }

    /// Make view `pane` (0 = main, 1 = second) the active one.
    pub fn activate_pane(&mut self, pane: u8) {
        if pane == self.active_pane || self.other.docs.is_empty() {
            return;
        }
        self.save_view_state();
        self.swap_raw();
        self.after_view_change();
    }

    pub(crate) fn after_view_change(&mut self) {
        self.line_num_digits = 0;
        self.reset_scroll_tracking();
        self.apply_styles();
        self.refresh_chrome();
        self.on_update_ui(true);
        self.layout();
        self.sci.set_focus();
        self.panels_doc_changed();
    }

    pub(crate) fn reset_scroll_tracking(&mut self) {
        self.last_first_line = self.sci.call(SCI_GETFIRSTVISIBLELINE);
        self.last_x_offset = self.sci.call(SCI_GETXOFFSET);
    }

    /// View ▸ Move/Clone Current Document ▸ Move to / Clone to Other View.
    pub fn move_to_other_view(&mut self, clone: bool) {
        if self.docs.is_empty() {
            return;
        }
        let sci_doc = self.docs[self.cur].sci_doc;
        // Already in the other view: go to it (a move drops this copy).
        if self.other.docs.iter().any(|d| d.sci_doc == sci_doc) {
            if !clone {
                self.close_doc_silently(self.cur); // may hand over to the other view
            }
            if !self.docs.iter().any(|d| d.sci_doc == sci_doc) {
                let p = self.active_pane ^ 1;
                self.activate_pane(p);
            }
            if let Some(j) = self.docs.iter().position(|d| d.sci_doc == sci_doc) {
                self.switch_to(j);
            }
            self.layout();
            self.refresh_chrome();
            return;
        }
        if !clone && self.docs.len() == 1 && self.other.docs.is_empty() {
            return; // nothing would change
        }
        self.save_view_state();
        let doc = if clone {
            let d = &self.docs[self.cur];
            self.sci.send(SCI_ADDREFDOCUMENT, 0, d.sci_doc);
            let id = self.next_id;
            self.next_id += 1;
            Doc {
                id,
                sci_doc: d.sci_doc,
                path: d.path.clone(),
                untitled: d.untitled.clone(),
                encoding: d.encoding,
                eol: d.eol,
                lang: d.lang.clone(),
                mtime: d.mtime,
                read_only: d.read_only,
                modified: self.sci.call(SCI_GETMODIFY) != 0,
                force_dirty: d.force_dirty,
                state: d.state,
                missing_reported: d.missing_reported,
                lexer_set: d.lexer_set,
                pinned: false,
                tab_color: d.tab_color,
                udl: d.udl.clone(),
                monitoring: false,
                large_file: d.large_file,
                snapshot_gen: d.snapshot_gen,
                hex: d.hex.clone(),
                text_loaded: d.text_loaded,
            }
        } else {
            let mut d = self.docs.remove(self.cur);
            d.modified = self.sci.call(SCI_GETMODIFY) != 0;
            if self.cur >= self.docs.len() && self.cur > 0 {
                self.cur -= 1;
            }
            d
        };
        if !clone {
            if self.docs.is_empty() {
                // Detach the view from the moved document.
                self.sci.send(SCI_SETDOCPOINTER, 0, 0);
            } else {
                let c = self.cur;
                self.switch_to(c);
            }
        }
        self.other.docs.push(doc);
        let idx = self.other.docs.len() - 1;
        self.swap_raw();
        self.switch_to(idx);
        self.after_view_change();
    }

    /// Add a clone (in the active view) of the other view's document `oi`.
    pub(crate) fn adopt_clone(&mut self, oi: usize) -> usize {
        let o = &self.other.docs[oi];
        self.sci.send(SCI_ADDREFDOCUMENT, 0, o.sci_doc);
        let id = self.next_id;
        self.next_id += 1;
        let d = Doc {
            id,
            sci_doc: o.sci_doc,
            path: o.path.clone(),
            untitled: o.untitled.clone(),
            encoding: o.encoding,
            eol: o.eol,
            lang: o.lang.clone(),
            mtime: o.mtime,
            read_only: o.read_only,
            modified: o.modified,
            force_dirty: o.force_dirty,
            state: Default::default(),
            missing_reported: o.missing_reported,
            lexer_set: o.lexer_set,
            pinned: false,
            tab_color: o.tab_color,
            udl: o.udl.clone(),
            monitoring: false,
            large_file: o.large_file,
            snapshot_gen: o.snapshot_gen,
            hex: o.hex.clone(),
            text_loaded: o.text_loaded,
        };
        self.docs.push(d);
        self.docs.len() - 1
    }

    /// A tab of the active view was dragged and dropped at `p` (window
    /// coordinates): onto the other view moves it there.
    pub fn drop_tab_at(&mut self, idx: usize, p: NSPoint) {
        let other_frame = if self.is_split() {
            let a = self.other.sci.view.frame();
            let b = self.other.tabbar.frame();
            Some((a, b))
        } else {
            None
        };
        let inside = |r: NSRect| p.x >= r.origin.x && p.x <= r.origin.x + r.size.width && p.y >= r.origin.y && p.y <= r.origin.y + r.size.height;
        let to_other = match other_frame {
            Some((a, b)) => inside(a) || inside(b),
            // Not split: dropping on the right half of the editor splits.
            None => {
                let f = self.sci.view.frame();
                inside(f) && p.x > f.origin.x + f.size.width * 0.6
            }
        };
        if to_other {
            self.switch_to(idx);
            self.move_to_other_view(false);
        }
    }

    /// View ▸ Focus on Another View.
    pub fn focus_other_view(&mut self) {
        let p = self.active_pane ^ 1;
        self.activate_pane(p);
    }

    pub fn splitter_dragged(&mut self, kind: u8, x: f64) {
        let Some(content) = self.window.contentView() else { return };
        let w = content.bounds().size.width;
        if kind == SPLIT_EDITORS {
            let left = self.editor_area_x();
            let total = self.editor_area_w();
            if total > 100.0 {
                let r = ((x - left) / total).clamp(0.1, 0.9);
                self.settings.split_ratio = r;
            }
        } else {
            self.settings.dock_width = (w - x).clamp(150.0, (w - 300.0).max(150.0));
        }
        self.layout();
    }

    fn editor_area_x(&self) -> f64 {
        let a = if self.active_pane == 0 { self.sci.view.frame() } else { self.other.sci.view.frame() };
        a.origin.x
    }

    fn editor_area_w(&self) -> f64 {
        let (a, b) = (self.sci.view.frame(), self.other.sci.view.frame());
        if self.is_split() {
            a.size.width + b.size.width + crate::app::SPLITTER_W
        } else {
            a.size.width
        }
    }

    /// Notifications from the view that isn't active.
    pub(crate) fn handle_inactive_notification(&mut self, pane: u8, n: &SCNotification) {
        let code = n.code as i64;
        match code {
            SCN_FOCUSIN => self.activate_pane(pane),
            SCN_SAVEPOINTREACHED | SCN_SAVEPOINTLEFT => {
                if self.other.cur < self.other.docs.len() {
                    let sd = self.other.docs[self.other.cur].sci_doc;
                    self.set_modified_flag(sd, code == SCN_SAVEPOINTLEFT);
                }
                self.refresh_chrome();
            }
            SCN_ZOOM => {
                if self.settings.zoom_sync {
                    let z = self.other.sci.call(SCI_GETZOOM);
                    self.sci.send(SCI_SETZOOM, z as usize, 0);
                }
            }
            _ => {}
        }
    }

    /// Set the cached "modified" flag of every copy of a Scintilla document.
    pub(crate) fn set_modified_flag(&mut self, sci_doc: isize, modified: bool) {
        for d in self.docs.iter_mut().chain(self.other.docs.iter_mut()) {
            if d.sci_doc == sci_doc {
                d.modified = modified;
            }
        }
    }

    /// Copy the current document's metadata onto its clone in the other
    /// view (Notepad++ shares one Buffer between both).
    pub(crate) fn sync_clones(&mut self) {
        if self.docs.is_empty() || self.other.docs.is_empty() {
            return;
        }
        let modified = self.sci.call(SCI_GETMODIFY) != 0;
        let d = &self.docs[self.cur];
        for o in self.other.docs.iter_mut().filter(|o| o.sci_doc == d.sci_doc) {
            o.path = d.path.clone();
            o.untitled = d.untitled.clone();
            o.encoding = d.encoding;
            o.eol = d.eol;
            o.lang = d.lang.clone();
            o.udl = d.udl.clone();
            o.mtime = d.mtime;
            o.read_only = d.read_only;
            o.force_dirty = d.force_dirty;
            o.missing_reported = d.missing_reported;
            o.lexer_set = d.lexer_set;
            o.modified = modified;
        }
    }

    pub(crate) fn has_clone_in_other(&self, idx: usize) -> bool {
        let sd = self.docs[idx].sci_doc;
        self.other.docs.iter().any(|d| d.sci_doc == sd)
    }

    pub(crate) fn other_tab_infos(&self) -> Vec<TabInfo> {
        let shown_modified = self.other.sci.call(SCI_GETMODIFY) != 0;
        self.other
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| TabInfo {
                title: d.display_name(),
                dirty: d.force_dirty || if i == self.other.cur { shown_modified } else { d.modified },
                read_only: d.read_only,
                pinned: d.pinned,
                color: d.tab_color,
            })
            .collect()
    }

    /// Synchronized vertical/horizontal scrolling (View ▸ Synchronize …).
    pub(crate) fn sync_scroll(&mut self) {
        let first = self.sci.call(SCI_GETFIRSTVISIBLELINE);
        let x = self.sci.call(SCI_GETXOFFSET);
        if self.is_split() {
            if self.sync_v && first != self.last_first_line {
                self.other.sci.send(SCI_LINESCROLL, 0, first - self.last_first_line);
            }
            if self.sync_h && x != self.last_x_offset {
                let ox = self.other.sci.call(SCI_GETXOFFSET);
                self.other.sci.send(SCI_SETXOFFSET, (ox + x - self.last_x_offset).max(0) as usize, 0);
            }
        }
        self.last_first_line = first;
        self.last_x_offset = x;
    }
}
