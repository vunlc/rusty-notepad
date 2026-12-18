//! Docking panels (Notepad++'s `DockingManager` and its dialogs): Function
//! List, Document Map, Document List, Folder as Workspace, Project Panels,
//! Clipboard History and the Character (ASCII codes insertion) Panel.
//!
//! The dock sits on the right of the editors. Panels share one generic
//! outline/table component (`TreePanel`) except the Document Map, which is
//! a third Scintilla view showing the current document zoomed out.

use crate::app::{with_app, App};
use crate::cmd;
use crate::dialogs;
use crate::sci::{Sci, SCNotification};
use crate::scintilla_consts::*;
use crate::ui::SciDelegate;
use crate::views::{SplitterView, SPLIT_DOCK};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSBezierPath, NSButton, NSColor, NSControlTextEditingDelegate, NSFont, NSMenu, NSMenuDelegate, NSMenuItem, NSOutlineView, NSOutlineViewDataSource,
    NSOutlineViewDelegate, NSPasteboard, NSPasteboardTypeString, NSPopUpButton, NSResponder, NSScrollView, NSSearchField,
    NSTableColumn, NSTableViewDelegate, NSTableViewDataSource, NSTextField, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSIndexSet, NSInteger, NSNotification, NSNumber, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString,
};
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const FUNCLIST: &str = "funclist";
pub const DOCMAP: &str = "docmap";
pub const DOCLIST: &str = "doclist";
pub const WORKSPACE: &str = "workspace";
pub const CLIPBOARD: &str = "clipboard";
pub const CHARPANEL: &str = "charpanel";
pub const MDPREVIEW: &str = "mdpreview";

/// Panel ids in VIEW_PANEL_BASE order.
pub const PANEL_IDS: [&str; 10] =
    [FUNCLIST, DOCMAP, DOCLIST, WORKSPACE, "project1", "project2", "project3", CLIPBOARD, CHARPANEL, MDPREVIEW];

pub fn panel_title(id: &str) -> String {
    match id {
        FUNCLIST => "Function List".into(),
        DOCMAP => "Document Map".into(),
        DOCLIST => "Document List".into(),
        WORKSPACE => "Folder as Workspace".into(),
        CLIPBOARD => "Clipboard History".into(),
        CHARPANEL => "ASCII Codes Insertion Panel".into(),
        MDPREVIEW => "Markdown Preview".into(),
        p if p.starts_with("project") => format!("Project Panel {}", &p[7..]),
        _ => id.into(),
    }
}

const HEADER_H: f64 = 28.0;
const TOOLBAR_H: f64 = 28.0;

// ---------------------------------------------------------------------------
// Generic tree / table
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub cells: Vec<String>,
    /// Payload: a path, a position, an index path…
    pub key: String,
    pub kind: u8,
    pub children: Vec<usize>,
    /// Children are loaded on demand by the panel's loader.
    pub lazy: bool,
    pub expanded: bool,
}

impl Node {
    pub fn new(cells: Vec<String>, key: impl Into<String>, kind: u8) -> Node {
        Node { cells, key: key.into(), kind, ..Default::default() }
    }
}

/// Builds a node arena from a nested description.
#[derive(Clone, Debug, Default)]
pub struct TreeBuilder {
    pub nodes: Vec<Node>,
    pub roots: Vec<usize>,
}

impl TreeBuilder {
    pub fn add(&mut self, parent: Option<usize>, node: Node) -> usize {
        let i = self.nodes.len();
        self.nodes.push(node);
        match parent {
            Some(p) => self.nodes[p].children.push(i),
            None => self.roots.push(i),
        }
        i
    }
}

pub type Loader = Box<dyn Fn(&Node) -> Vec<Node>>;

pub struct TreeIvars {
    panel: RefCell<String>,
    nodes: RefCell<Vec<Node>>,
    roots: RefCell<Vec<usize>>,
    loader: RefCell<Option<Loader>>,
    outline: OnceCell<Retained<NSOutlineView>>,
    scroll: OnceCell<Retained<NSScrollView>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNTreePanel"]
    #[ivars = TreeIvars]
    pub struct TreePanel;

    unsafe impl NSObjectProtocol for TreePanel {}

    unsafe impl NSTableViewDataSource for TreePanel {}
    unsafe impl NSTableViewDelegate for TreePanel {}
    unsafe impl NSControlTextEditingDelegate for TreePanel {}

    unsafe impl NSOutlineViewDataSource for TreePanel {
        #[unsafe(method(outlineView:numberOfChildrenOfItem:))]
        fn number_of_children(&self, _ov: &NSOutlineView, item: Option<&AnyObject>) -> NSInteger {
            match item.and_then(node_index) {
                None => self.ivars().roots.borrow().len() as NSInteger,
                Some(i) => {
                    self.ensure_loaded(i);
                    self.ivars().nodes.borrow().get(i).map(|n| n.children.len()).unwrap_or(0) as NSInteger
                }
            }
        }

        #[unsafe(method_id(outlineView:child:ofItem:))]
        fn child(&self, _ov: &NSOutlineView, index: NSInteger, item: Option<&AnyObject>) -> Retained<AnyObject> {
            let idx = match item.and_then(node_index) {
                None => self.ivars().roots.borrow().get(index as usize).copied().unwrap_or(0),
                Some(i) => self.ivars().nodes.borrow().get(i).and_then(|n| n.children.get(index as usize).copied()).unwrap_or(0),
            };
            Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_usize(idx))))
        }

        #[unsafe(method(outlineView:isItemExpandable:))]
        fn expandable(&self, _ov: &NSOutlineView, item: &AnyObject) -> bool {
            node_index(item)
                .and_then(|i| self.ivars().nodes.borrow().get(i).map(|n| n.lazy || !n.children.is_empty()))
                .unwrap_or(false)
        }

        #[unsafe(method_id(outlineView:objectValueForTableColumn:byItem:))]
        fn value(&self, _ov: &NSOutlineView, col: Option<&NSTableColumn>, item: Option<&AnyObject>) -> Option<Retained<AnyObject>> {
            let c: usize = col.map(|c| c.identifier().to_string().parse().unwrap_or(0)).unwrap_or(0);
            match item.and_then(node_index) {
                None => None,
                Some(i) => {
                    let s = self.ivars().nodes.borrow().get(i).and_then(|n| n.cells.get(c).cloned()).unwrap_or_default();
                    Some(Retained::into_super(Retained::into_super(NSString::from_str(&s))))
                }
            }
        }
    }

    unsafe impl NSOutlineViewDelegate for TreePanel {
        #[unsafe(method(outlineView:shouldEditTableColumn:item:))]
        fn should_edit(&self, _ov: &NSOutlineView, _c: Option<&NSTableColumn>, _item: &AnyObject) -> bool {
            false
        }

        #[unsafe(method(outlineViewItemDidExpand:))]
        fn did_expand(&self, n: &NSNotification) {
            self.set_expanded_from(n, true);
        }

        #[unsafe(method(outlineViewItemDidCollapse:))]
        fn did_collapse(&self, n: &NSNotification) {
            self.set_expanded_from(n, false);
        }
    }

    unsafe impl NSMenuDelegate for TreePanel {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            menu.removeAllItems();
            let node = self.clicked_node();
            let panel = self.ivars().panel.borrow().clone();
            with_app(|a| a.build_panel_menu(&panel, node, menu));
        }
    }

    impl TreePanel {
        #[unsafe(method(singleClick:))]
        fn single_click(&self, _sender: &AnyObject) {
            self.fire(false);
        }

        #[unsafe(method(doubleClick:))]
        fn double_click(&self, _sender: &AnyObject) {
            self.fire(true);
        }
    }
);

fn node_index(item: &AnyObject) -> Option<usize> {
    let n: &NSNumber = unsafe { &*(item as *const AnyObject as *const NSNumber) };
    Some(n.as_usize())
}

impl TreePanel {
    /// `columns`: (title, width). A single column hides the header.
    pub fn new(mtm: MainThreadMarker, panel: &str, columns: &[(&str, f64)]) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TreeIvars {
            panel: RefCell::new(panel.into()),
            nodes: RefCell::new(Vec::new()),
            roots: RefCell::new(Vec::new()),
            loader: RefCell::new(None),
            outline: OnceCell::new(),
            scroll: OnceCell::new(),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        let ov = NSOutlineView::new(mtm);
        let font = NSFont::systemFontOfSize(12.0);
        for (i, (title, w)) in columns.iter().enumerate() {
            let col = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &NSString::from_str(&i.to_string()));
            col.setTitle(&NSString::from_str(title));
            col.setWidth(*w);
            let cell = col.dataCell();
            unsafe {
                let _: () = msg_send![&*cell, setFont: &*font];
                let _: () = msg_send![&*cell, setLineBreakMode: 4isize]; // truncate tail
            }
            ov.addTableColumn(&col);
            if i == 0 {
                unsafe { ov.setOutlineTableColumn(Some(&col)) };
            }
        }
        if columns.len() == 1 {
            ov.setHeaderView(None);
            ov.setColumnAutoresizingStyle(objc2_app_kit::NSTableViewColumnAutoresizingStyle::FirstColumnOnlyAutoresizingStyle);
        }
        ov.setRowHeight(18.0);
        unsafe {
            ov.setDataSource(Some(ProtocolObject::from_ref(&*this)));
            ov.setDelegate(Some(ProtocolObject::from_ref(&*this)));
            ov.setTarget(Some(&this));
            ov.setAction(Some(sel!(singleClick:)));
            ov.setDoubleAction(Some(sel!(doubleClick:)));
        }
        let menu = NSMenu::new(mtm);
        menu.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        unsafe { ov.setMenu(Some(&menu)) };
        let sv = NSScrollView::new(mtm);
        sv.setDocumentView(Some(&ov));
        sv.setHasVerticalScroller(true);
        sv.setHasHorizontalScroller(columns.len() > 1);
        sv.setAutohidesScrollers(true);
        let _ = this.ivars().outline.set(ov);
        let _ = this.ivars().scroll.set(sv);
        this
    }

    pub fn view(&self) -> &NSScrollView {
        self.ivars().scroll.get().unwrap()
    }

    pub fn outline(&self) -> &NSOutlineView {
        self.ivars().outline.get().unwrap()
    }

    pub fn set_loader(&self, l: Loader) {
        *self.ivars().loader.borrow_mut() = Some(l);
    }

    /// Replace the content and redisplay; nodes with `expanded` are opened.
    pub fn set_tree(&self, t: TreeBuilder) {
        *self.ivars().nodes.borrow_mut() = t.nodes;
        *self.ivars().roots.borrow_mut() = t.roots;
        self.outline().reloadData();
        self.expand_marked();
    }

    fn expand_marked(&self) {
        let n = self.ivars().nodes.borrow().len();
        for i in 0..n {
            let exp = self.ivars().nodes.borrow()[i].expanded;
            if exp {
                let item = NSNumber::new_usize(i);
                unsafe { self.outline().expandItem(Some(&item)) };
            }
        }
    }

    pub fn node(&self, i: usize) -> Option<Node> {
        self.ivars().nodes.borrow().get(i).cloned()
    }

    pub fn find_key(&self, key: &str) -> Option<usize> {
        self.ivars().nodes.borrow().iter().position(|n| n.key == key)
    }

    pub fn select(&self, i: Option<usize>) {
        let ov = self.outline();
        match i {
            Some(i) => {
                let item = NSNumber::new_usize(i);
                let row = unsafe { ov.rowForItem(Some(&item)) };
                if row >= 0 {
                    ov.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row as usize), false);
                    ov.scrollRowToVisible(row);
                }
            }
            None => unsafe { ov.deselectAll(None) },
        }
    }

    pub fn selected(&self) -> Option<usize> {
        let ov = self.outline();
        let row = ov.selectedRow();
        if row < 0 {
            return None;
        }
        ov.itemAtRow(row).and_then(|it| node_index(&it))
    }

    /// All selected node indices (multi-selection).
    pub fn selected_all(&self) -> Vec<usize> {
        let ov = self.outline();
        let rows = ov.selectedRowIndexes();
        let mut out = Vec::new();
        let mut r = rows.firstIndex();
        while r != objc2_foundation::NSNotFound as usize {
            if let Some(i) = ov.itemAtRow(r as isize).and_then(|it| node_index(&it)) {
                out.push(i);
            }
            r = rows.indexGreaterThanIndex(r);
        }
        out
    }

    pub fn expand_all(&self, expand: bool) {
        unsafe {
            if expand {
                self.outline().expandItem_expandChildren(None, true);
            } else {
                self.outline().collapseItem_collapseChildren(None, true);
            }
        }
    }

    fn clicked_node(&self) -> Option<usize> {
        let ov = self.outline();
        let row = ov.clickedRow();
        if row < 0 {
            return None;
        }
        ov.itemAtRow(row).and_then(|it| node_index(&it))
    }

    fn fire(&self, double: bool) {
        let ov = self.outline();
        let col = ov.clickedColumn().max(0) as usize;
        let Some(node) = self.clicked_node() else { return };
        let panel = self.ivars().panel.borrow().clone();
        with_app(|a| a.panel_event(&panel, node, col, double));
    }

    fn ensure_loaded(&self, i: usize) {
        let need = self.ivars().nodes.borrow().get(i).map(|n| n.lazy).unwrap_or(false);
        if !need {
            return;
        }
        let node = self.ivars().nodes.borrow()[i].clone();
        let kids = match &*self.ivars().loader.borrow() {
            Some(l) => l(&node),
            None => Vec::new(),
        };
        let mut nodes = self.ivars().nodes.borrow_mut();
        nodes[i].lazy = false;
        for k in kids {
            let ci = nodes.len();
            nodes.push(k);
            nodes[i].children.push(ci);
        }
    }

    fn set_expanded_from(&self, n: &NSNotification, v: bool) {
        let Some(info) = n.userInfo() else { return };
        let Some(item) = info.objectForKey(&NSString::from_str("NSObject")) else { return };
        if let Some(i) = node_index(&item) {
            if let Some(node) = self.ivars().nodes.borrow_mut().get_mut(i) {
                node.expanded = v;
            }
        }
    }

    /// Keys of expanded nodes (to restore them after a rebuild).
    pub fn expanded_keys(&self) -> Vec<String> {
        self.ivars().nodes.borrow().iter().filter(|n| n.expanded).map(|n| n.key.clone()).collect()
    }
}

// ---------------------------------------------------------------------------
// Document Map visible-zone overlay
// ---------------------------------------------------------------------------

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNZoneView"]
    pub struct ZoneView;

    unsafe impl NSObjectProtocol for ZoneView {}

    impl ZoneView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            NSColor::colorWithSRGBRed_green_blue_alpha(0.4, 0.55, 0.85, 0.22).setFill();
            NSBezierPath::fillRect(self.bounds());
            NSColor::colorWithSRGBRed_green_blue_alpha(0.3, 0.45, 0.8, 0.6).setStroke();
            NSBezierPath::strokeRect(self.bounds());
        }

        /// Clicks go through to the map underneath.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _p: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }
);

impl ZoneView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0))] }
    }
}

pub struct DocMap {
    pub sci: Sci,
    pub zone: Retained<ZoneView>,
    _delegate: Retained<SciDelegate>,
}

// ---------------------------------------------------------------------------
// Dock state
// ---------------------------------------------------------------------------

pub struct PanelUi {
    /// Container shown in the dock (toolbar + content).
    pub container: Retained<NSView>,
    pub toolbar: Option<Retained<NSView>>,
    pub tree: Option<Retained<TreePanel>>,
    pub search: Option<Retained<NSSearchField>>,
}

pub struct Panels {
    pub dock: Retained<NSView>,
    pub splitter: Retained<SplitterView>,
    pub popup: Retained<NSPopUpButton>,
    pub close: Retained<NSButton>,
    pub ui: HashMap<String, PanelUi>,
    pub map: Option<DocMap>,
    pub md: Option<crate::mdpreview::MdPreview>,
    pub clipboard: Vec<String>,
    pub clip_change: isize,
    pub funclist_dirty: bool,
    pub funclist_sorted: bool,
    /// (panel, node) the context menu was opened on.
    pub ctx: Option<(String, Option<usize>)>,
    pub projects: [crate::project::ProjectWorkspace; 3],
}

impl Panels {
    pub fn new(mtm: MainThreadMarker, content: &NSView) -> Panels {
        let dock = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 10.0)));
        dock.setHidden(true);
        content.addSubview(&dock);
        let splitter = SplitterView::new(mtm, SPLIT_DOCK);
        splitter.setHidden(true);
        content.addSubview(&splitter);
        let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), NSRect::new(NSPoint::new(4.0, 2.0), NSSize::new(200.0, 24.0)), false);
        unsafe {
            crate::app::DELEGATE.with(|d| {
                if let Some(d) = d.get() {
                    popup.setTarget(Some(d));
                }
            });
            popup.setAction(Some(sel!(popupCommand:)));
        }
        popup.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        dock.addSubview(&popup);
        let close = button(mtm, "×", cmd::DOCK_CLOSE, NSRect::new(NSPoint::new(0.0, 2.0), NSSize::new(26.0, 24.0)));
        close.setToolTip(Some(&NSString::from_str("Close panel")));
        dock.addSubview(&close);
        Panels {
            dock,
            splitter,
            popup,
            close,
            ui: HashMap::new(),
            map: None,
            md: None,
            clipboard: Vec::new(),
            clip_change: -1,
            funclist_dirty: true,
            funclist_sorted: false,
            ctx: None,
            projects: Default::default(),
        }
    }
}

/// Push button sending `command:` with `tag` to the app delegate.
pub fn button(mtm: MainThreadMarker, title: &str, tag: isize, frame: NSRect) -> Retained<NSButton> {
    let b = crate::app::DELEGATE.with(|d| unsafe {
        let target: Option<&AnyObject> = d.get().map(|d| &**d as &AnyObject);
        NSButton::buttonWithTitle_target_action(&NSString::from_str(title), target, Some(sel!(command:)), mtm)
    });
    b.setTag(tag);
    b.setFrame(frame);
    b.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    b.setBezelStyle(objc2_app_kit::NSBezelStyle::Push);
    b
}

fn flipped_toolbar(mtm: MainThreadMarker, buttons: &[(&str, isize, &str)]) -> Retained<NSView> {
    let v = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(300.0, TOOLBAR_H)));
    let mut x = 4.0;
    for (title, tag, tip) in buttons {
        let w = (title.chars().count() as f64 * 8.0 + 16.0).max(28.0);
        let b = button(mtm, title, *tag, NSRect::new(NSPoint::new(x, 2.0), NSSize::new(w, 24.0)));
        b.setToolTip(Some(&NSString::from_str(tip)));
        v.addSubview(&b);
        x += w + 4.0;
    }
    v
}

impl App {
    // ------------------------------------------------------------------
    // Dock management
    // ------------------------------------------------------------------

    /// Lay out the dock; returns the editor area's (x, width).
    pub(crate) fn layout_docks(&mut self, y: f64, h: f64, w: f64) -> (f64, f64) {
        let open = !self.settings.dock_panels.is_empty() && !self.distraction_free;
        let p = &self.panels;
        p.dock.setHidden(!open);
        p.splitter.setHidden(!open);
        if !open {
            return (0.0, w);
        }
        let dw = self.settings.dock_width.clamp(150.0, (w - 200.0).max(150.0));
        let dx = w - dw;
        p.dock.setFrame(NSRect::new(NSPoint::new(dx, y), NSSize::new(dw, h)));
        p.splitter.setFrame(NSRect::new(NSPoint::new(dx - crate::app::SPLITTER_W, y), NSSize::new(crate::app::SPLITTER_W, h)));
        p.popup.setFrame(NSRect::new(NSPoint::new(4.0, h - HEADER_H + 2.0), NSSize::new(dw - 38.0, 24.0)));
        p.close.setFrame(NSRect::new(NSPoint::new(dw - 30.0, h - HEADER_H + 2.0), NSSize::new(26.0, 24.0)));
        let active = self.settings.dock_active.clone();
        for (id, ui) in &p.ui {
            let shown = *id == active;
            ui.container.setHidden(!shown);
            if !shown {
                continue;
            }
            let ch = (h - HEADER_H).max(0.0);
            ui.container.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(dw, ch)));
            let mut top = ch;
            if let Some(tb) = &ui.toolbar {
                top -= TOOLBAR_H;
                tb.setFrame(NSRect::new(NSPoint::new(0.0, top), NSSize::new(dw, TOOLBAR_H)));
            }
            if let Some(sf) = &ui.search {
                top -= 26.0;
                sf.setFrame(NSRect::new(NSPoint::new(4.0, top + 2.0), NSSize::new(dw - 8.0, 22.0)));
            }
            let body = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(dw, top.max(0.0)));
            if let Some(t) = &ui.tree {
                t.view().setFrame(body);
                if t.outline().numberOfColumns() == 1 {
                    t.outline().sizeLastColumnToFit();
                }
            }
            if id == DOCMAP {
                if let Some(m) = &p.map {
                    m.sci.view.setFrame(body);
                }
            }
            if id == MDPREVIEW {
                if let Some(m) = &p.md {
                    m.web.setFrame(body);
                }
            }
        }
        let gap = crate::app::SPLITTER_W;
        (0.0, (dx - gap).max(0.0))
    }

    /// View ▸ (panel): toggle a panel.
    pub fn toggle_panel(&mut self, id: &str) {
        if self.settings.dock_panels.iter().any(|p| p == id) && self.settings.dock_active == id {
            self.close_panel(id);
        } else {
            self.show_panel(id);
        }
    }

    pub fn show_panel(&mut self, id: &str) {
        if !self.panels.ui.contains_key(id) {
            self.create_panel(id);
        }
        if !self.settings.dock_panels.iter().any(|p| p == id) {
            self.settings.dock_panels.push(id.to_string());
        }
        self.settings.dock_active = id.to_string();
        self.rebuild_dock_popup();
        self.layout();
        self.refresh_panel(id);
    }

    pub fn close_panel(&mut self, id: &str) {
        self.settings.dock_panels.retain(|p| p != id);
        if self.settings.dock_active == id {
            self.settings.dock_active = self.settings.dock_panels.last().cloned().unwrap_or_default();
        }
        if id == DOCMAP {
            if let Some(m) = self.panels.map.take() {
                m.sci.send(SCI_SETDOCPOINTER, 0, 0);
                m.sci.view.removeFromSuperview();
            }
        }
        if id == MDPREVIEW {
            if let Some(m) = self.panels.md.take() {
                m.close();
            }
        }
        if let Some(ui) = self.panels.ui.remove(id) {
            ui.container.removeFromSuperview();
        }
        self.rebuild_dock_popup();
        self.layout();
        let active = self.settings.dock_active.clone();
        if !active.is_empty() {
            self.refresh_panel(&active);
        }
    }

    /// Restore the panels open at the last quit.
    pub(crate) fn restore_panels(&mut self) {
        let open = self.settings.dock_panels.clone();
        let active = self.settings.dock_active.clone();
        for id in &open {
            if PANEL_IDS.contains(&id.as_str()) {
                self.create_panel(id);
            }
        }
        self.settings.dock_panels.retain(|p| PANEL_IDS.contains(&p.as_str()));
        if !self.settings.dock_panels.contains(&active) {
            self.settings.dock_active = self.settings.dock_panels.last().cloned().unwrap_or_default();
        }
        self.rebuild_dock_popup();
        self.layout();
        for id in self.settings.dock_panels.clone() {
            self.refresh_panel(&id);
        }
    }

    fn rebuild_dock_popup(&mut self) {
        let p = &self.panels.popup;
        p.removeAllItems();
        for (i, id) in self.settings.dock_panels.iter().enumerate() {
            p.addItemWithTitle(&NSString::from_str(&panel_title(id)));
            if let Some(item) = p.lastItem() {
                item.setTag(cmd::DOCK_SELECT_BASE + i as isize);
            }
        }
        if let Some(i) = self.settings.dock_panels.iter().position(|x| *x == self.settings.dock_active) {
            p.selectItemAtIndex(i as isize);
        }
    }

    pub(crate) fn select_dock_panel(&mut self, i: usize) {
        if let Some(id) = self.settings.dock_panels.get(i).cloned() {
            self.settings.dock_active = id.clone();
            self.layout();
            self.refresh_panel(&id);
        }
    }

    fn create_panel(&mut self, id: &str) {
        let mtm = self.mtm;
        let container = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 10.0)));
        let mut ui = PanelUi { container, toolbar: None, tree: None, search: None };
        match id {
            FUNCLIST => {
                ui.toolbar = Some(flipped_toolbar(
                    mtm,
                    &[("⟳", cmd::FUNCLIST_RELOAD, "Reload"), ("A↓Z", cmd::FUNCLIST_SORT, "Sort"), ("⊞", cmd::PANEL_EXPAND_ALL, "Expand all"), ("⊟", cmd::PANEL_COLLAPSE_ALL, "Collapse all")],
                ));
                let sf = NSSearchField::new(mtm);
                sf.setTag(cmd::FUNCLIST_FILTER);
                crate::app::DELEGATE.with(|d| unsafe {
                    if let Some(d) = d.get() {
                        sf.setTarget(Some(d));
                    }
                    sf.setAction(Some(sel!(command:)));
                });
                sf.setPlaceholderString(Some(&NSString::from_str("Search")));
                ui.search = Some(sf);
                ui.tree = Some(TreePanel::new(mtm, id, &[("Function", 260.0)]));
            }
            DOCLIST => {
                ui.tree = Some(TreePanel::new(mtm, id, &[("Name", 150.0), ("Ext.", 50.0), ("Path", 300.0)]));
            }
            WORKSPACE => {
                ui.toolbar = Some(flipped_toolbar(
                    mtm,
                    &[("+", cmd::WS_ADD_FOLDER, "Add folder"), ("⟳", cmd::WS_REFRESH, "Refresh"), ("⊟", cmd::PANEL_COLLAPSE_ALL, "Collapse all"), ("Remove All", cmd::WS_REMOVE_ALL, "Remove all folders")],
                ));
                let t = TreePanel::new(mtm, id, &[("Folder", 260.0)]);
                let show_hidden = false;
                t.set_loader(Box::new(move |n: &Node| dir_children(Path::new(&n.key), show_hidden)));
                ui.tree = Some(t);
            }
            CLIPBOARD => {
                ui.toolbar = Some(flipped_toolbar(mtm, &[("Clear", cmd::CLIP_CLEAR, "Clear the history")]));
                ui.tree = Some(TreePanel::new(mtm, id, &[("Clipboard", 260.0)]));
                self.panels.clip_change = -1;
            }
            CHARPANEL => {
                ui.tree = Some(TreePanel::new(
                    mtm,
                    id,
                    &[("Value", 44.0), ("Hex", 36.0), ("Character", 64.0), ("HTML Name", 72.0), ("HTML Decimal", 82.0), ("HTML Hex", 72.0)],
                ));
            }
            DOCMAP => {
                let sci = Sci::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 10.0)));
                let del = SciDelegate::new(mtm, 3);
                sci.set_delegate(del.as_ref());
                ui.container.addSubview(&sci.view);
                let zone = ZoneView::new(mtm);
                ui.container.addSubview(&zone);
                init_map_view(&sci);
                self.panels.map = Some(DocMap { sci, zone, _delegate: del });
            }
            MDPREVIEW => {
                self.panels.md = Some(crate::mdpreview::MdPreview::new(mtm, &ui.container));
            }
            p if p.starts_with("project") => {
                let n: usize = p[7..].parse::<usize>().unwrap_or(1).clamp(1, 3) - 1;
                ui.toolbar = Some(flipped_toolbar(
                    mtm,
                    &[("Workspace ▾", cmd::PROJ_MENU_BASE + n as isize, "Workspace menu"), ("Edit ▾", cmd::PROJ_EDIT_MENU_BASE + n as isize, "Edit menu")],
                ));
                ui.tree = Some(TreePanel::new(mtm, id, &[("Project", 260.0)]));
                if let Some(Some(f)) = self.settings.project_workspaces.get(n).cloned() {
                    if let Ok(ws) = crate::project::ProjectWorkspace::load(Path::new(&f)) {
                        self.panels.projects[n] = ws;
                    }
                }
            }
            _ => {}
        }
        if let Some(tb) = &ui.toolbar {
            ui.container.addSubview(tb);
        }
        if let Some(sf) = &ui.search {
            ui.container.addSubview(sf);
        }
        if let Some(t) = &ui.tree {
            ui.container.addSubview(t.view());
        }
        self.panels.dock.addSubview(&ui.container);
        self.panels.ui.insert(id.to_string(), ui);
        if id == DOCMAP {
            self.panels_theme_changed();
        }
    }

    pub fn panel_open(&self, id: &str) -> bool {
        self.settings.dock_panels.iter().any(|p| p == id)
    }

    fn tree(&self, id: &str) -> Option<Retained<TreePanel>> {
        self.panels.ui.get(id).and_then(|u| u.tree.clone())
    }

    /// Rebuild a panel's content.
    pub fn refresh_panel(&mut self, id: &str) {
        match id {
            FUNCLIST => {
                self.panels.funclist_dirty = true;
                self.refresh_funclist();
            }
            DOCLIST => self.refresh_doclist(),
            WORKSPACE => self.refresh_workspace(),
            CLIPBOARD => self.refresh_clipboard_panel(),
            CHARPANEL => self.refresh_charpanel(),
            DOCMAP => self.refresh_docmap(),
            MDPREVIEW => self.md_refresh(),
            p if p.starts_with("project") => {
                let n: usize = p[7..].parse::<usize>().unwrap_or(1).clamp(1, 3) - 1;
                self.refresh_project(n);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Hooks from the editor
    // ------------------------------------------------------------------

    pub(crate) fn panels_doc_changed(&mut self) {
        if self.panel_open(FUNCLIST) {
            self.panels.funclist_dirty = true;
            self.refresh_funclist();
        }
        if self.panel_open(DOCMAP) {
            self.refresh_docmap();
        }
        if self.panel_open(DOCLIST) {
            self.refresh_doclist();
        }
        if self.panel_open(MDPREVIEW) {
            self.md_refresh();
        }
    }

    pub(crate) fn panels_chrome_changed(&mut self) {
        if self.panel_open(DOCLIST) {
            self.refresh_doclist();
        }
    }

    pub(crate) fn panels_theme_changed(&mut self) {
        if let Some(m) = &self.panels.map {
            let lang = self.docs.get(self.cur).map(|d| d.lang.clone()).unwrap_or_default();
            crate::app::apply_theme_to(&m.sci, &self.theme, &self.settings, &lang);
            m.sci.send(SCI_SETZOOM, (-10isize) as usize, 0);
            for i in 0..5 {
                m.sci.send(SCI_SETMARGINWIDTHN, i, 0);
            }
        }
        if self.panels.md.is_some() {
            self.md_refresh();
        }
    }

    pub(crate) fn panels_scrolled(&mut self) {
        if self.panels.map.is_some() {
            self.update_map_zone();
        }
        if self.panels.md.is_some() {
            self.md_scrolled();
        }
    }

    pub(crate) fn panels_content_changed(&mut self) {
        self.panels.funclist_dirty = true;
        if self.panels.md.is_some() {
            self.md_content_changed();
        }
    }

    /// Once a second: clipboard polling, deferred Function List reparse.
    pub fn panels_tick(&mut self) {
        if self.panel_open(CLIPBOARD) {
            self.poll_clipboard();
        }
        if self.panels.funclist_dirty && self.panel_open(FUNCLIST) {
            self.refresh_funclist();
        }
        if self.panels.md.is_some() {
            self.md_tick();
        }
        self.monitor_tick();
    }

    /// Notifications from panel Scintilla views (which >= 3).
    pub(crate) fn panel_sci_notification(&mut self, which: u8, n: &SCNotification) {
        if which != 3 {
            return;
        }
        let code = n.code as i64;
        if code == SCN_UPDATEUI && n.updated & SC_UPDATE_SELECTION as i32 != 0 {
            let Some(m) = &self.panels.map else { return };
            // Click in the map: centre the editor on that line.
            let pos = m.sci.current_pos();
            let line = m.sci.line_from_pos(pos);
            let vis = self.sci.send(SCI_VISIBLEFROMDOCLINE, line, 0);
            let on_screen = self.sci.call(SCI_LINESONSCREEN);
            self.sci.send(SCI_SETFIRSTVISIBLELINE, (vis - on_screen / 2).max(0) as usize, 0);
            self.update_map_zone();
            self.sci.set_focus();
        }
    }

    // ------------------------------------------------------------------
    // Document Map (DocumentMap.cpp)
    // ------------------------------------------------------------------

    fn refresh_docmap(&mut self) {
        let Some(m) = &self.panels.map else { return };
        if self.docs.is_empty() {
            return;
        }
        let sd = self.docs[self.cur].sci_doc;
        if m.sci.call(SCI_GETDOCPOINTER) != sd {
            m.sci.send(SCI_SETDOCPOINTER, 0, sd);
        }
        m.sci.send(SCI_SETWRAPMODE, if self.settings.word_wrap { SC_WRAP_WORD as usize } else { 0 }, 0);
        self.panels_theme_changed();
        self.update_map_zone();
    }

    fn update_map_zone(&mut self) {
        let Some(m) = &self.panels.map else { return };
        let s = &self.sci;
        let first_vis = s.call(SCI_GETFIRSTVISIBLELINE);
        let on_screen = s.call(SCI_LINESONSCREEN).max(1);
        let map_on_screen = m.sci.call(SCI_LINESONSCREEN).max(1);
        let total_vis = s.send(SCI_VISIBLEFROMDOCLINE, s.line_count(), 0).max(1);
        // Scroll the map proportionally so the zone stays visible.
        let map_first = if total_vis <= map_on_screen {
            0
        } else {
            let max_first = total_vis - map_on_screen;
            let max_main = (total_vis - on_screen).max(1);
            (first_vis as f64 / max_main as f64 * max_first as f64).round() as isize
        };
        m.sci.send(SCI_SETFIRSTVISIBLELINE, map_first.max(0) as usize, 0);
        let line_h = m.sci.send(SCI_TEXTHEIGHT, 0, 0).max(1) as f64;
        let top = (first_vis - map_first) as f64 * line_h;
        let height = on_screen as f64 * line_h;
        let f = m.sci.view.frame();
        let y = f.origin.y + f.size.height - top - height;
        m.zone.setFrame(NSRect::new(NSPoint::new(f.origin.x, y.max(f.origin.y)), NSSize::new(f.size.width, height.min(f.size.height))));
        m.zone.setNeedsDisplay(true);
    }

    // ------------------------------------------------------------------
    // Function List (FunctionListPanel.cpp)
    // ------------------------------------------------------------------

    pub(crate) fn refresh_funclist(&mut self) {
        let Some(t) = self.tree(FUNCLIST) else { return };
        if self.docs.is_empty() {
            return;
        }
        self.panels.funclist_dirty = false;
        let filter = self.panels.ui.get(FUNCLIST).and_then(|u| u.search.as_ref()).map(|s| s.stringValue().to_string()).unwrap_or_default().to_lowercase();
        let entries = self.function_entries();
        let name = self.docs[self.cur].display_name();
        let mut b = TreeBuilder::default();
        let root = b.add(None, Node { cells: vec![name], key: String::new(), kind: 0, expanded: true, ..Default::default() });
        match entries {
            None => {}
            Some(mut list) => {
                if self.panels.funclist_sorted {
                    list.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
                }
                let mut classes: Vec<(String, usize)> = Vec::new();
                for (fname, class, pos) in list {
                    if !filter.is_empty() && !fname.to_lowercase().contains(&filter) {
                        continue;
                    }
                    let parent = match class {
                        Some(c) => match classes.iter().find(|(n, _)| *n == c) {
                            Some((_, i)) => *i,
                            None => {
                                let i = b.add(Some(root), Node { cells: vec![c.clone()], key: String::new(), kind: 1, expanded: true, ..Default::default() });
                                classes.push((c, i));
                                i
                            }
                        },
                        None => root,
                    };
                    b.add(Some(parent), Node::new(vec![fname], pos.to_string(), 2));
                }
            }
        }
        t.set_tree(b);
    }

    // ------------------------------------------------------------------
    // Document List (VerticalFileSwitcher.cpp)
    // ------------------------------------------------------------------

    fn refresh_doclist(&mut self) {
        let Some(t) = self.tree(DOCLIST) else { return };
        let mut b = TreeBuilder::default();
        let mut sel = None;
        let add = |b: &mut TreeBuilder, pane: u8, i: usize, d: &crate::app::Doc, dirty: bool| {
            let name = d.display_name();
            let (stem, ext) = match name.rfind('.') {
                Some(p) if p > 0 => (name[..p].to_string(), name[p + 1..].to_string()),
                _ => (name.clone(), String::new()),
            };
            let path = d.path.as_ref().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default();
            b.add(None, Node::new(vec![format!("{}{}", if dirty { "*" } else { "" }, stem), ext, path], format!("{pane}:{i}"), 0))
        };
        let a = self.active_pane;
        let (first_pane, second_pane) = if a == 0 { (0u8, 1u8) } else { (1u8, 0u8) };
        // Main view documents first, then the second view's.
        let order: Vec<(u8, bool)> = vec![(first_pane, first_pane == a), (second_pane, second_pane == a)];
        let mut lists: Vec<(u8, bool)> = order;
        lists.sort_by_key(|(p, _)| *p);
        for (pane, active) in lists {
            if active {
                for i in 0..self.docs.len() {
                    let n = add(&mut b, pane, i, &self.docs[i], self.is_dirty(i));
                    if i == self.cur {
                        sel = Some(n);
                    }
                }
            } else {
                let infos = self.other_tab_infos();
                for (i, d) in self.other.docs.iter().enumerate() {
                    add(&mut b, pane, i, d, infos[i].dirty);
                }
            }
        }
        t.set_tree(b);
        t.select(sel);
    }

    // ------------------------------------------------------------------
    // Folder as Workspace (FileBrowser.cpp)
    // ------------------------------------------------------------------

    pub(crate) fn refresh_workspace(&mut self) {
        let Some(t) = self.tree(WORKSPACE) else { return };
        let expanded = t.expanded_keys();
        let mut b = TreeBuilder::default();
        for f in &self.settings.workspace_folders {
            let p = Path::new(f);
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.clone());
            b.add(None, Node { cells: vec![name], key: f.clone(), kind: 0, lazy: true, ..Default::default() });
        }
        t.set_tree(b);
        // Re-open what was open.
        for k in expanded {
            if let Some(i) = t.find_key(&k) {
                let item = NSNumber::new_usize(i);
                unsafe { t.outline().expandItem(Some(&item)) };
            }
        }
    }

    pub fn add_workspace_folder(&mut self, dir: &Path) {
        let s = dir.to_string_lossy().to_string();
        if !self.settings.workspace_folders.contains(&s) {
            self.settings.workspace_folders.push(s);
        }
        self.show_panel(WORKSPACE);
        self.refresh_workspace();
    }

    // ------------------------------------------------------------------
    // Clipboard History (clipboardHistoryPanel.cpp)
    // ------------------------------------------------------------------

    fn poll_clipboard(&mut self) {
        let pb = NSPasteboard::generalPasteboard();
        let cc = pb.changeCount();
        if cc == self.panels.clip_change {
            return;
        }
        self.panels.clip_change = cc;
        let Some(s) = (unsafe { pb.stringForType(NSPasteboardTypeString) }) else { return };
        let s = s.to_string();
        if s.is_empty() {
            return;
        }
        self.panels.clipboard.retain(|x| *x != s);
        self.panels.clipboard.insert(0, s);
        self.panels.clipboard.truncate(30);
        self.refresh_clipboard_panel();
    }

    fn refresh_clipboard_panel(&mut self) {
        let Some(t) = self.tree(CLIPBOARD) else { return };
        let mut b = TreeBuilder::default();
        for (i, s) in self.panels.clipboard.iter().enumerate() {
            let one: String = s.chars().take(64).map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
            b.add(None, Node::new(vec![one], i.to_string(), 0));
        }
        t.set_tree(b);
    }

    // ------------------------------------------------------------------
    // Character Panel (ansiCharPanel.cpp / ListView.cpp)
    // ------------------------------------------------------------------

    fn refresh_charpanel(&mut self) {
        let Some(t) = self.tree(CHARPANEL) else { return };
        let mut b = TreeBuilder::default();
        for v in 0u32..256 {
            let ch = char_for_code(v);
            let shown = match v {
                0..=31 | 127 => crate::npc::CC_UNI_EOL.iter().find(|(k, _)| k.len() == 1 && k[0] as u32 == v).map(|(_, a)| a.to_string()).unwrap_or_default(),
                _ => ch.map(|c| c.to_string()).unwrap_or_default(),
            };
            let (name, dec, hex) = match ch {
                Some(c) if v >= 32 && v != 127 => (html_entity_name(c).map(|n| format!("&{n};")).unwrap_or_default(), format!("&#{};", c as u32), format!("&#x{:X};", c as u32)),
                _ => (String::new(), String::new(), String::new()),
            };
            b.add(None, Node::new(vec![v.to_string(), format!("{v:02X}"), shown, name, dec, hex], v.to_string(), 0));
        }
        t.set_tree(b);
    }

    // ------------------------------------------------------------------
    // Clicks and context menus
    // ------------------------------------------------------------------

    pub fn panel_event(&mut self, panel: &str, node: usize, col: usize, double: bool) {
        let Some(t) = self.tree(panel) else { return };
        let Some(n) = t.node(node) else { return };
        match panel {
            FUNCLIST if n.kind == 2 => {
                if let Ok(pos) = n.key.parse::<usize>() {
                    let line = self.sci.line_from_pos(pos);
                    self.sci.send(SCI_ENSUREVISIBLE, line, 0);
                    let on_screen = self.sci.call(SCI_LINESONSCREEN);
                    let vis = self.sci.send(SCI_VISIBLEFROMDOCLINE, line, 0);
                    self.sci.send(SCI_SETFIRSTVISIBLELINE, (vis - on_screen / 3).max(0) as usize, 0);
                    self.sci.goto_pos(pos);
                    if double {
                        self.sci.set_focus();
                    }
                }
            }
            DOCLIST => {
                let mut it = n.key.split(':');
                let pane: u8 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                let i: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                self.activate_pane(pane);
                self.switch_to(i);
                self.sci.set_focus();
            }
            WORKSPACE if double && n.kind == 2 => {
                self.open_paths(&[PathBuf::from(&n.key)]);
            }
            CLIPBOARD if double => {
                if let Ok(i) = n.key.parse::<usize>() {
                    if let Some(s) = self.panels.clipboard.get(i).cloned() {
                        self.sci.send_str(SCI_REPLACESEL, 0, &s);
                        self.sci.set_focus();
                    }
                }
            }
            CHARPANEL if double => {
                // Double-click on an HTML column inserts the entity.
                let text = match col {
                    3..=5 => n.cells.get(col).cloned().unwrap_or_default(),
                    _ => n.key.parse::<u32>().ok().and_then(char_for_code).map(|c| c.to_string()).unwrap_or_default(),
                };
                if !text.is_empty() {
                    self.sci.send_str(SCI_REPLACESEL, 0, &text);
                    self.sci.set_focus();
                }
            }
            p if p.starts_with("project") && double && n.kind == crate::project::KIND_FILE => {
                let pn: usize = p[7..].parse::<usize>().unwrap_or(1).clamp(1, 3) - 1;
                self.project_open_node(pn, &n.key);
            }
            _ => {}
        }
    }

    pub fn build_panel_menu(&mut self, panel: &str, node: Option<usize>, menu: &NSMenu) {
        self.panels.ctx = Some((panel.to_string(), node));
        let mtm = self.mtm;
        let n = node.and_then(|i| self.tree(panel).and_then(|t| t.node(i)));
        let add = |title: &str, tag: isize| menu.addItem(&crate::menu::make_item(mtm, title, tag, "", Default::default()));
        let sep = || menu.addItem(&NSMenuItem::separatorItem(mtm));
        match panel {
            WORKSPACE => {
                if let Some(n) = &n {
                    if n.kind == 2 {
                        add("Open", cmd::WS_OPEN);
                    }
                    if n.kind == 0 {
                        add("Remove", cmd::WS_REMOVE);
                    }
                    add("Copy Path", cmd::WS_COPY_PATH);
                    add("Copy File Name", cmd::WS_COPY_NAME);
                    sep();
                    add("Find in Files…", cmd::WS_FIND_IN_FILES);
                    add("Reveal in Finder", cmd::WS_REVEAL);
                    add("Open in Terminal", cmd::WS_TERMINAL);
                    sep();
                }
                add("Add Folder…", cmd::WS_ADD_FOLDER);
                add("Remove All", cmd::WS_REMOVE_ALL);
            }
            CLIPBOARD => {
                if n.is_some() {
                    add("Insert", cmd::CLIP_INSERT);
                    add("Remove", cmd::CLIP_REMOVE);
                    sep();
                }
                add("Clear", cmd::CLIP_CLEAR);
            }
            FUNCLIST => {
                add("Reload", cmd::FUNCLIST_RELOAD);
                add("Sort", cmd::FUNCLIST_SORT);
                add("Copy", cmd::FUNCLIST_COPY);
            }
            DOCLIST => {
                if n.is_some() {
                    add("Close", cmd::DOCLIST_CLOSE);
                }
            }
            p if p.starts_with("project") => {
                let pn: usize = p[7..].parse::<usize>().unwrap_or(1).clamp(1, 3) - 1;
                self.build_project_menu(pn, n.as_ref(), menu);
            }
            _ => {}
        }
    }

    /// Panel commands (toolbar buttons and context menus).
    pub fn panel_command(&mut self, id: isize) {
        let (ctx_panel, ctx_node) = self.panels.ctx.clone().unwrap_or_default();
        let node = ctx_node.and_then(|i| self.tree(&ctx_panel).and_then(|t| t.node(i)));
        let node_path = node.as_ref().map(|n| PathBuf::from(&n.key));
        match id {
            cmd::DOCK_CLOSE => {
                let a = self.settings.dock_active.clone();
                self.close_panel(&a);
            }
            cmd::PANEL_EXPAND_ALL | cmd::PANEL_COLLAPSE_ALL => {
                let a = self.settings.dock_active.clone();
                if let Some(t) = self.tree(&a) {
                    t.expand_all(id == cmd::PANEL_EXPAND_ALL);
                }
            }
            cmd::FUNCLIST_RELOAD | cmd::FUNCLIST_FILTER => {
                self.panels.funclist_dirty = true;
                self.refresh_funclist();
            }
            cmd::FUNCLIST_SORT => {
                self.panels.funclist_sorted = !self.panels.funclist_sorted;
                self.refresh_funclist();
            }
            cmd::FUNCLIST_COPY => {
                if let Some(n) = node {
                    self.copy_to_clipboard(&n.cells[0]);
                }
            }
            cmd::DOCLIST_CLOSE => {
                if let Some(n) = node {
                    let mut it = n.key.split(':');
                    let pane: u8 = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                    let i: usize = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
                    self.activate_pane(pane);
                    self.close_doc_at(i);
                }
            }
            cmd::WS_ADD_FOLDER => {
                if let Some(d) = dialogs::choose_dir(self.mtm, None) {
                    self.add_workspace_folder(&d);
                }
            }
            cmd::WS_REMOVE_ALL => {
                self.settings.workspace_folders.clear();
                self.refresh_workspace();
            }
            cmd::WS_REFRESH => self.refresh_workspace(),
            cmd::WS_REMOVE => {
                if let Some(n) = node {
                    self.settings.workspace_folders.retain(|f| *f != n.key);
                    self.refresh_workspace();
                }
            }
            cmd::WS_OPEN => {
                if let Some(p) = node_path {
                    self.open_paths(&[p]);
                }
            }
            cmd::WS_COPY_PATH => {
                if let Some(p) = node_path {
                    self.copy_to_clipboard(&p.to_string_lossy());
                }
            }
            cmd::WS_COPY_NAME => {
                if let Some(p) = node_path {
                    self.copy_to_clipboard(&p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default());
                }
            }
            cmd::WS_REVEAL => {
                if let Some(p) = node_path {
                    self.reveal_in_finder(&p);
                }
            }
            cmd::WS_TERMINAL => {
                if let Some(p) = node_path {
                    let dir = if p.is_dir() { p } else { p.parent().map(|x| x.to_path_buf()).unwrap_or(p) };
                    let _ = std::process::Command::new("open").arg("-a").arg("Terminal").arg(&dir).spawn();
                }
            }
            cmd::WS_FIND_IN_FILES => {
                if let Some(p) = node_path {
                    let dir = if p.is_dir() { p } else { p.parent().map(|x| x.to_path_buf()).unwrap_or(p) };
                    self.show_find_in_files_dir(&dir);
                }
            }
            cmd::CLIP_CLEAR => {
                self.panels.clipboard.clear();
                self.refresh_clipboard_panel();
            }
            cmd::CLIP_INSERT => {
                if let Some(n) = node {
                    if let Some(s) = n.key.parse::<usize>().ok().and_then(|i| self.panels.clipboard.get(i).cloned()) {
                        self.sci.send_str(SCI_REPLACESEL, 0, &s);
                    }
                }
            }
            cmd::CLIP_REMOVE => {
                if let Some(i) = node.and_then(|n| n.key.parse::<usize>().ok()) {
                    if i < self.panels.clipboard.len() {
                        self.panels.clipboard.remove(i);
                    }
                    self.refresh_clipboard_panel();
                }
            }
            _ if (cmd::DOCK_SELECT_BASE..cmd::DOCK_SELECT_BASE + 20).contains(&id) => {
                self.select_dock_panel((id - cmd::DOCK_SELECT_BASE) as usize);
            }
            _ => self.project_command(id),
        }
    }
}

fn init_map_view(s: &Sci) {
    s.send(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
    s.send(SCI_SETMODEVENTMASK, 0, 0);
    for i in 0..5 {
        s.send(SCI_SETMARGINWIDTHN, i, 0);
    }
    s.send(SCI_SETZOOM, (-10isize) as usize, 0);
    s.send(SCI_SETVSCROLLBAR, 0, 0);
    s.send(SCI_SETHSCROLLBAR, 0, 0);
    s.send(SCI_SETCARETSTYLE, 0, 0);
    s.send(SCI_SETCARETLINEVISIBLE, 0, 0);
    s.send(SCI_SETEXTRAASCENT, 0, 0);
    s.send(SCI_SETENDATLASTLINE, 0, 0);
}

/// Directory listing for Folder as Workspace: folders first, then files,
/// each sorted case-insensitively.
pub fn dir_children(dir: &Path, hidden: bool) -> Vec<Node> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !hidden && name.starts_with('.') {
            continue;
        }
        let p = e.path();
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            dirs.push(Node { cells: vec![name], key: p.to_string_lossy().to_string(), kind: 1, lazy: true, ..Default::default() });
        } else {
            files.push(Node::new(vec![name], p.to_string_lossy().to_string(), 2));
        }
    }
    dirs.sort_by_key(|n| n.cells[0].to_lowercase());
    files.sort_by_key(|n| n.cells[0].to_lowercase());
    dirs.extend(files);
    dirs
}

/// Character for a code in the panel (Windows-1252 above 127, as Notepad++
/// shows for Western systems).
pub fn char_for_code(v: u32) -> Option<char> {
    if v < 128 {
        return char::from_u32(v);
    }
    let b = [v as u8];
    let (s, _, bad) = encoding_rs::WINDOWS_1252.decode(&b);
    if bad {
        None
    } else {
        s.chars().next()
    }
}

/// HTML named entities for Latin-1 and the Windows-1252 extras.
pub fn html_entity_name(c: char) -> Option<&'static str> {
    const NAMES: &[(char, &str)] = &[
        ('"', "quot"), ('&', "amp"), ('<', "lt"), ('>', "gt"), ('\u{A0}', "nbsp"), ('¡', "iexcl"), ('¢', "cent"), ('£', "pound"),
        ('¤', "curren"), ('¥', "yen"), ('¦', "brvbar"), ('§', "sect"), ('¨', "uml"), ('©', "copy"), ('ª', "ordf"), ('«', "laquo"),
        ('¬', "not"), ('\u{AD}', "shy"), ('®', "reg"), ('¯', "macr"), ('°', "deg"), ('±', "plusmn"), ('²', "sup2"), ('³', "sup3"),
        ('´', "acute"), ('µ', "micro"), ('¶', "para"), ('·', "middot"), ('¸', "cedil"), ('¹', "sup1"), ('º', "ordm"), ('»', "raquo"),
        ('¼', "frac14"), ('½', "frac12"), ('¾', "frac34"), ('¿', "iquest"), ('À', "Agrave"), ('Á', "Aacute"), ('Â', "Acirc"),
        ('Ã', "Atilde"), ('Ä', "Auml"), ('Å', "Aring"), ('Æ', "AElig"), ('Ç', "Ccedil"), ('È', "Egrave"), ('É', "Eacute"),
        ('Ê', "Ecirc"), ('Ë', "Euml"), ('Ì', "Igrave"), ('Í', "Iacute"), ('Î', "Icirc"), ('Ï', "Iuml"), ('Ð', "ETH"), ('Ñ', "Ntilde"),
        ('Ò', "Ograve"), ('Ó', "Oacute"), ('Ô', "Ocirc"), ('Õ', "Otilde"), ('Ö', "Ouml"), ('×', "times"), ('Ø', "Oslash"),
        ('Ù', "Ugrave"), ('Ú', "Uacute"), ('Û', "Ucirc"), ('Ü', "Uuml"), ('Ý', "Yacute"), ('Þ', "THORN"), ('ß', "szlig"),
        ('à', "agrave"), ('á', "aacute"), ('â', "acirc"), ('ã', "atilde"), ('ä', "auml"), ('å', "aring"), ('æ', "aelig"),
        ('ç', "ccedil"), ('è', "egrave"), ('é', "eacute"), ('ê', "ecirc"), ('ë', "euml"), ('ì', "igrave"), ('í', "iacute"),
        ('î', "icirc"), ('ï', "iuml"), ('ð', "eth"), ('ñ', "ntilde"), ('ò', "ograve"), ('ó', "oacute"), ('ô', "ocirc"), ('õ', "otilde"),
        ('ö', "ouml"), ('÷', "divide"), ('ø', "oslash"), ('ù', "ugrave"), ('ú', "uacute"), ('û', "ucirc"), ('ü', "uuml"),
        ('ý', "yacute"), ('þ', "thorn"), ('ÿ', "yuml"), ('€', "euro"), ('‚', "sbquo"), ('ƒ', "fnof"), ('„', "bdquo"), ('…', "hellip"),
        ('†', "dagger"), ('‡', "Dagger"), ('ˆ', "circ"), ('‰', "permil"), ('Š', "Scaron"), ('‹', "lsaquo"), ('Œ', "OElig"),
        ('‘', "lsquo"), ('’', "rsquo"), ('“', "ldquo"), ('”', "rdquo"), ('•', "bull"), ('–', "ndash"), ('—', "mdash"), ('˜', "tilde"),
        ('™', "trade"), ('š', "scaron"), ('›', "rsaquo"), ('œ', "oelig"), ('Ÿ', "Yuml"), ('Ž', "Zcaron"), ('ž', "zcaron"),
    ];
    NAMES.iter().find(|(ch, _)| *ch == c).map(|(_, n)| *n)
}

#[allow(dead_code)]
fn _unused(_: &NSTextField) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_codes() {
        assert_eq!(char_for_code(65), Some('A'));
        assert_eq!(char_for_code(0x80), Some('€'));
        assert_eq!(html_entity_name('é'), Some("eacute"));
        assert_eq!(html_entity_name('A'), None);
    }

    #[test]
    fn dir_listing_sorted() {
        let d = std::env::temp_dir().join(format!("rn_ws_{}", std::process::id()));
        let _ = std::fs::create_dir_all(d.join("Zdir"));
        let _ = std::fs::write(d.join("b.txt"), "");
        let _ = std::fs::write(d.join("A.txt"), "");
        let _ = std::fs::write(d.join(".hidden"), "");
        let kids = dir_children(&d, false);
        let names: Vec<_> = kids.iter().map(|n| n.cells[0].clone()).collect();
        assert_eq!(names, vec!["Zdir", "A.txt", "b.txt"]);
        assert!(kids[0].lazy);
        let _ = std::fs::remove_dir_all(&d);
    }
}
