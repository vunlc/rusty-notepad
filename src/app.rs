//! Application core: documents (Notepad++ `Buffer`/`FileManager`), the
//! main editor view (`ScintillaEditView`), window chrome, session handling
//! (`NppIO.cpp`) and Scintilla notification handling
//! (`NppNotification.cpp`).

use crate::cmd;
use crate::config::{self, Session, SessionFile, Settings};
use crate::dialogs;
use crate::encoding::{self, Eol, TextEncoding};
use crate::langs::{self, Langs};
use crate::menu::{self, Menus};
use crate::sci::{self, Sci, SCNotification};
use crate::scintilla_consts::*;
use crate::styles::{rgb_to_sci, Theme, FONT_BOLD, FONT_ITALIC, FONT_UNDERLINE};
use crate::ui::{self, AppDelegate, SciDelegate, TabBarView, TabInfo};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy,
    NSAutoresizingMaskOptions, NSBackingStoreType, NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString,
    NSTextField, NSView, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString, NSTimer, NSURL};
use std::collections::HashMap;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const APP_NAME: &str = "Rusty Notepad";

// Margins (same roles as Notepad++'s _SC_MARGE_LINENUMBER etc.)
pub const MARGIN_LINENUM: usize = 0;
pub const MARGIN_BOOKMARK: usize = 1;
pub const MARGIN_HISTORY: usize = 2;
pub const MARGIN_FOLD: usize = 3;

/// Bookmark marker number (MARK_BOOKMARK in Notepad++).
pub const MARK_BOOKMARK: usize = 20;

// Indicators (SCE_UNIVERSAL_FOUND_STYLE* in Notepad++).
pub const INDIC_FOUND: usize = 31;
pub const INDIC_SMART: usize = 29;
/// Mark styles 1..5 → indicators 25..21
pub fn indic_mark_style(n: usize) -> usize {
    26 - n
}

const TABBAR_H: f64 = 30.0;
pub const SPLITTER_W: f64 = 5.0;
const STATUS_H: f64 = 22.0;
/// Documents up to this size are lexed completely when their language is set.
const COLOURISE_ALL_MAX: usize = 4 << 20;

#[derive(Clone, Copy, Default, Debug)]
pub struct ViewState {
    pub first_line: usize,
    pub anchor: usize,
    pub caret: usize,
    pub x_offset: isize,
}

pub struct Doc {
    pub id: u64,
    pub sci_doc: isize,
    pub path: Option<PathBuf>,
    pub untitled: String,
    pub encoding: TextEncoding,
    pub eol: Eol,
    pub lang: String,
    pub mtime: Option<SystemTime>,
    pub read_only: bool,
    /// Cached Scintilla "modified" flag (valid when the doc isn't shown).
    pub modified: bool,
    /// Dirty for reasons Scintilla doesn't know about (encoding change,
    /// restored snapshot).
    pub force_dirty: bool,
    pub state: ViewState,
    /// File no longer exists on disk (reported once).
    pub missing_reported: bool,
    /// A lexer has been attached to the Scintilla document.
    pub lexer_set: bool,
    /// Pinned tab (Notepad++ 8.8+): kept at the front, skipped by Close All
    /// but Pinned.
    pub pinned: bool,
    /// Tab colour 1..5.
    pub tab_color: Option<u8>,
    /// User Defined Language applied to this document (name).
    pub udl: Option<String>,
    /// View ▸ Monitoring (tail -f).
    pub monitoring: bool,
    /// Opened under the large file restriction (Notepad++ 8.4+, Preferences
    /// ▸ Performance): no syntax highlighting (the Scintilla document has no
    /// style bytes), no word wrap, brace matching, word completion,
    /// Function List or Markdown preview.
    pub large_file: bool,
    /// `doc_generation` of the text last written as a session snapshot.
    pub snapshot_gen: Option<u64>,
    /// Shown in the hex editor (View ▸ Hex Editor): the bytes being edited.
    pub hex: Option<crate::hexview::SharedHex>,
    /// The Scintilla document holds the file's text. False for a binary
    /// file opened straight into the hex editor.
    pub text_loaded: bool,
}

impl Doc {
    pub fn display_name(&self) -> String {
        match &self.path {
            Some(p) => p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string_lossy().to_string()),
            None => self.untitled.clone(),
        }
    }
    pub fn full_name(&self) -> String {
        match &self.path {
            Some(p) => p.to_string_lossy().to_string(),
            None => self.untitled.clone(),
        }
    }
}

/// Macro recorder state (kept apart from App so that recording works even
/// while App is borrowed).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum MacroStep {
    Sci { msg: i64, w: usize, l: isize, text: Option<String> },
    Cmd(isize),
}

#[derive(Default)]
pub struct MacroState {
    pub recording: bool,
    pub steps: Vec<MacroStep>,
    pub suppress: u32,
}

/// One line of the search results panel and where it points to.
#[derive(Clone, Debug)]
pub struct ResultTarget {
    pub doc_id: Option<u64>,
    pub path: Option<PathBuf>,
    pub start: usize,
    pub end: usize,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static PENDING: Cell<u32> = const { Cell::new(0) };
    pub static DELEGATE: OnceCell<Retained<AppDelegate>> = const { OnceCell::new() };
    pub static PENDING_OPEN: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    pub static MACRO: RefCell<MacroState> = RefCell::new(MacroState::default());
    /// Text changes per Scintilla document (insertions and deletions seen in
    /// the editor views), so the session snapshot can skip documents whose
    /// text hasn't changed since they were last written.
    static DOC_GEN: RefCell<HashMap<isize, u64>> = RefCell::new(HashMap::new());
}

/// Generation of a Scintilla document's text: changes whenever text is
/// inserted or deleted in it.
pub fn doc_generation(sci_doc: isize) -> u64 {
    DOC_GEN.with(|g| g.borrow().get(&sci_doc).copied().unwrap_or(0))
}

const PENDING_CHROME: u32 = 1;
const PENDING_UI: u32 = 2;

/// Run `f` with the application state, unless it is already borrowed
/// (re-entrant callbacks from Scintilla or nested run loops).
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let r = APP.with(|cell| {
        let mut b = cell.try_borrow_mut().ok()?;
        let app = b.as_mut()?;
        Some(f(app))
    });
    if r.is_some() {
        flush_pending();
    }
    r
}

fn flush_pending() {
    for _ in 0..3 {
        let p = PENDING.with(|c| c.replace(0));
        if p == 0 {
            break;
        }
        APP.with(|cell| {
            if let Ok(mut b) = cell.try_borrow_mut() {
                if let Some(app) = b.as_mut() {
                    if p & PENDING_CHROME != 0 {
                        app.refresh_chrome();
                    }
                    if p & PENDING_UI != 0 {
                        app.on_update_ui(true);
                    }
                }
            }
        });
    }
}

/// The hex editor view changed the caret, selection or bytes.
pub fn hex_view_changed(modified: bool) {
    if with_app(|a| a.hex_changed(modified)).is_none() {
        mark_pending(PENDING_CHROME | PENDING_UI);
    }
}

fn mark_pending(flag: u32) {
    PENDING.with(|c| c.set(c.get() | flag));
}

pub fn dispatch(id: isize) {
    let recording = MACRO.with(|m| m.borrow().recording);
    if recording && cmd::is_recordable(id) {
        MACRO.with(|m| {
            let mut m = m.borrow_mut();
            m.steps.push(MacroStep::Cmd(id));
            m.suppress += 1;
        });
    }
    with_app(|a| a.run_command(id));
    if recording && cmd::is_recordable(id) {
        MACRO.with(|m| m.borrow_mut().suppress -= 1);
    }
}

/// Called from applicationDidFinishLaunching.
pub fn launch(mtm: MainThreadMarker, delegate: &AppDelegate) {
    let nsapp = NSApplication::sharedApplication(mtm);
    nsapp.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    // Application icon (also when run unbundled with `cargo run`).
    {
        let data = objc2_foundation::NSData::with_bytes(include_bytes!("../resources/AppIcon.icns"));
        if let Some(img) = objc2_app_kit::NSImage::initWithData(<objc2_app_kit::NSImage as objc2::AnyThread>::alloc(), &data) {
            unsafe { nsapp.setApplicationIconImage(Some(&img)) };
        }
    }
    // Documents are tabs inside our own tab bar (Notepad++ style): turn off
    // macOS window tabbing, so AppKit doesn't add View ▸ Show Tab Bar /
    // Show All Tabs, which would open native window tabs instead.
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    let menus = menu::build_main_menu(mtm, delegate);
    let mut app = App::new(mtm, menus);
    app.reload_udls();
    if let Some(dir) = crate::selftest::selftest_dir() {
        // Non-interactive end-to-end test: never touches the user's session.
        app.settings = Settings::default();
        // Independent of the theme saved in the user's settings.
        app.theme = crate::styles::Theme::default_theme();
        app.apply_theme_chrome();
        app.apply_styles();
        let code = crate::selftest::run(&mut app, &dir);
        std::process::exit(code);
    }
    if let Some((file, dir)) = crate::perftest::perftest_args() {
        app.settings = Settings::default();
        let code = crate::perftest::run(&mut app, &file, &dir);
        std::process::exit(code);
    }
    app.build_dynamic_main_menus();
    if app.settings.ui_language != "english" {
        app.apply_ui_language();
    }
    app.startup();
    app.restore_panels();
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    crate::context_menu::upgrade_user_file();
    crate::context_menu::install_monitor();
    let pending: Vec<PathBuf> = PENDING_OPEN.with(|p| std::mem::take(&mut *p.borrow_mut()));
    with_app(|a| {
        if !pending.is_empty() {
            a.open_paths(&pending);
        }
        a.refresh_chrome();
        a.sci.set_focus();
    });
    // Periodic backup (Notepad++ snapshot timer).
    unsafe {
        let _ = NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(30.0, delegate, sel!(backupTimer:), None, true);
        let _ = NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(1.0, delegate, sel!(panelTimer:), None, true);
    }
    #[allow(deprecated)]
    nsapp.activateIgnoringOtherApps(true);
}

pub fn on_sci_notification(which: u8, n: &SCNotification) {
    if n.code as i64 == SCN_MODIFIED {
        // Counted here, not in App: our own edits notify while App is
        // borrowed.
        if (which == 0 || which == 2) && n.modification_type as i64 & (SC_MOD_INSERTTEXT | SC_MOD_DELETETEXT) != 0 {
            if let Some(doc) = sci::doc_pointer_of(n.hwnd_from) {
                DOC_GEN.with(|g| *g.borrow_mut().entry(doc).or_insert(0) += 1);
            }
        }
        return;
    }
    // Macro recording must work regardless of App borrow state.
    if (which == 0 || which == 2) && n.code as i64 == SCN_MACRORECORD {
        MACRO.with(|m| {
            let mut m = m.borrow_mut();
            if m.recording && m.suppress == 0 {
                let msg = n.message as i64;
                let text = match msg {
                    SCI_REPLACESEL | SCI_SEARCHNEXT | SCI_SEARCHPREV => sci::c_str_to_string(n.l_param as *const _),
                    _ => None,
                };
                m.steps.push(MacroStep::Sci { msg, w: n.w_param, l: n.l_param, text });
            }
        });
        return;
    }
    let handled = with_app(|a| a.handle_notification(which, n));
    if handled.is_none() {
        match n.code as i64 {
            SCN_SAVEPOINTREACHED | SCN_SAVEPOINTLEFT => mark_pending(PENDING_CHROME),
            SCN_UPDATEUI => mark_pending(PENDING_UI),
            _ => {}
        }
    }
}

pub struct StatusBar {
    pub view: Retained<NSView>,
    pub lang: Retained<NSTextField>,
    pub size: Retained<NSTextField>,
    pub pos: Retained<NSTextField>,
    pub eol: Retained<NSTextField>,
    pub enc: Retained<NSTextField>,
    pub mode: Retained<NSTextField>,
}

/// The inactive editor view (Notepad++'s second `ScintillaEditView` +
/// `DocTabView`). The active view always lives in `App::sci`, `App::tabbar`,
/// `App::docs` and `App::cur`; switching views swaps the two.
pub struct Pane {
    pub sci: Sci,
    pub hex_view: Retained<crate::hexview::HexView>,
    pub tabbar: Retained<TabBarView>,
    pub docs: Vec<Doc>,
    pub cur: usize,
}

pub struct App {
    pub mtm: MainThreadMarker,
    pub window: Retained<NSWindow>,
    pub sci: Sci,
    /// Hex editor of the active view, shown instead of `sci` for a document
    /// in hex mode.
    pub hex_view: Retained<crate::hexview::HexView>,
    /// The other view (empty `docs` = not split).
    pub other: Pane,
    /// Which view is active: 0 = main (left), 1 = second (right).
    pub active_pane: u8,
    pub sync_v: bool,
    pub sync_h: bool,
    pub(crate) last_first_line: isize,
    pub(crate) last_x_offset: isize,
    pub splitter: Retained<crate::views::SplitterView>,
    pub results: Sci,
    pub results_visible: bool,
    pub results_targets: Vec<Option<ResultTarget>>,
    pub tabbar: Retained<TabBarView>,
    pub status: StatusBar,
    _sci_delegates: Vec<Retained<SciDelegate>>,
    pub docs: Vec<Doc>,
    pub cur: usize,
    pub settings: Settings,
    pub langs: Langs,
    pub theme: Theme,
    pub find: Option<crate::find::FindPanel>,
    pub closed: Vec<PathBuf>,
    pub next_id: u64,
    pub menus: Menus,
    pub always_on_top: bool,
    pub line_num_digits: usize,
    pub last_smart_word: String,
    pub panels: crate::panels::Panels,
    pub distraction_free: bool,
    pub completer: crate::autocomplete::AutoCompleter,
    /// Most-recently-used document ids (last = current), for Window ▸ Recent Window.
    pub mru: Vec<u64>,
    pub begin_select: Option<(usize, bool)>,
    pub postit: Option<crate::extras::PostIt>,
    pub find_char_range_last: String,
    /// User Defined Languages (built-in samples + user folder).
    pub udls: Vec<crate::udl::UserLang>,
    pub incsearch: Option<crate::incsearch::IncSearchBar>,
    /// Tools ▸ JSON/YAML: the schema file used last, and the last path
    /// typed in "Go to … Path".
    pub last_schema: Option<PathBuf>,
    pub last_data_path: String,
    pub last_xml_schema: Option<PathBuf>,
    pub last_xpath: String,
    /// Last SCI_BRACEMATCH: (document, brace position, text generation) →
    /// match. Matching the outermost bracket of a big file scans all of it,
    /// and UI updates also come for scrolling.
    last_brace: Option<((isize, usize, u64), isize)>,
}

impl App {
    fn new(mtm: MainThreadMarker, menus: Menus) -> App {
        let settings = Settings::load();
        let frame = settings
            .window_frame
            .map(|f| NSRect::new(NSPoint::new(f[0], f[1]), NSSize::new(f[2], f[3])))
            .unwrap_or(NSRect::new(NSPoint::new(120.0, 120.0), NSSize::new(1100.0, 760.0)));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTabbingMode(objc2_app_kit::NSWindowTabbingMode::Disallowed);
        window.setTitle(&NSString::from_str(APP_NAME));
        window.setMinSize(NSSize::new(480.0, 300.0));
        if settings.window_frame.is_none() {
            window.center();
        }
        DELEGATE.with(|d| {
            if let Some(d) = d.get() {
                window.setDelegate(Some(ProtocolObject::from_ref(&**d)));
            }
        });

        let content = window.contentView().expect("content view");
        let b = content.bounds();
        let sci = Sci::new(mtm, b);
        let sci2 = Sci::new(mtm, b);
        let results = Sci::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(b.size.width, 0.0)));
        let d0 = SciDelegate::new(mtm, 0);
        let d1 = SciDelegate::new(mtm, 1);
        let d2 = SciDelegate::new(mtm, 2);
        sci.set_delegate(d0.as_ref());
        results.set_delegate(d1.as_ref());
        sci2.set_delegate(d2.as_ref());
        content.addSubview(&sci.view);
        content.addSubview(&sci2.view);
        let hex1 = crate::hexview::HexView::new(mtm);
        let hex2 = crate::hexview::HexView::new(mtm);
        for h in [&hex1, &hex2] {
            content.addSubview(h);
            h.setHidden(true);
        }
        content.addSubview(&results.view);
        results.view.setHidden(true);
        sci2.view.setHidden(true);

        let tabbar = TabBarView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(b.size.width, TABBAR_H)), 0);
        content.addSubview(&tabbar);
        let tabbar2 = TabBarView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(b.size.width, TABBAR_H)), 1);
        content.addSubview(&tabbar2);
        tabbar2.setHidden(true);
        let splitter = crate::views::SplitterView::new(mtm, crate::views::SPLIT_EDITORS);
        content.addSubview(&splitter);
        splitter.setHidden(true);

        let sv = NSView::initWithFrame(NSView::alloc(mtm), NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(b.size.width, STATUS_H)));
        let mk = |x: f64, w: f64| ui::make_label(mtm, NSRect::new(NSPoint::new(x, 3.0), NSSize::new(w, 16.0)));
        let status = StatusBar {
            lang: mk(8.0, 200.0),
            size: mk(0.0, 200.0),
            pos: mk(0.0, 260.0),
            eol: mk(0.0, 110.0),
            enc: mk(0.0, 110.0),
            mode: mk(0.0, 40.0),
            view: sv,
        };
        for l in [&status.lang, &status.size, &status.pos, &status.eol, &status.enc, &status.mode] {
            status.view.addSubview(l);
        }
        content.addSubview(&status.view);
        content.setAutoresizesSubviews(false);
        let _ = NSAutoresizingMaskOptions::ViewWidthSizable;

        let panels = crate::panels::Panels::new(mtm, &content);
        let theme = if settings.theme == "Default" { Theme::default_theme() } else { Theme::load(&settings.theme) };
        let mut app = App {
            mtm,
            window,
            sci,
            hex_view: hex1,
            other: Pane { sci: sci2, hex_view: hex2, tabbar: tabbar2, docs: Vec::new(), cur: 0 },
            active_pane: 0,
            sync_v: false,
            sync_h: false,
            last_first_line: 0,
            last_x_offset: 0,
            splitter,
            results,
            results_visible: false,
            results_targets: Vec::new(),
            tabbar,
            status,
            _sci_delegates: vec![d0, d1, d2],
            docs: Vec::new(),
            cur: 0,
            settings,
            langs: Langs::load(),
            theme,
            find: None,
            closed: Vec::new(),
            next_id: 1,
            menus,
            always_on_top: false,
            line_num_digits: 0,
            last_smart_word: String::new(),
            panels,
            distraction_free: false,
            completer: crate::autocomplete::AutoCompleter::new(),
            mru: Vec::new(),
            begin_select: None,
            postit: None,
            find_char_range_last: "128-255".into(),
            udls: Vec::new(),
            incsearch: None,
            last_schema: None,
            last_data_path: String::new(),
            last_xml_schema: None,
            last_xpath: String::new(),
            last_brace: None,
        };
        app.init_editor();
        app.init_results_view();
        app.layout();
        app.window.makeKeyAndOrderFront(None);
        app
    }

    // ------------------------------------------------------------------
    // Layout
    // ------------------------------------------------------------------

    pub fn layout(&mut self) {
        let Some(content) = self.window.contentView() else { return };
        let b = content.bounds();
        let (w, h) = (b.size.width, b.size.height);
        let df = self.distraction_free;
        let show_status = self.settings.show_status_bar && !df;
        let show_tabs = self.settings.show_tab_bar && !df;
        let status_h = if show_status { STATUS_H } else { 0.0 };
        let tab_h = if show_tabs { TABBAR_H } else { 0.0 };
        let results_h = if self.results_visible { (h * 0.28).clamp(120.0, 320.0) } else { 0.0 };
        let inc_h = if self.incsearch_visible() { crate::incsearch::INCSEARCH_H } else { 0.0 };
        if let Some(bar) = &self.incsearch {
            bar.view.setFrame(NSRect::new(NSPoint::new(0.0, status_h + results_h), NSSize::new(w, inc_h)));
        }
        self.status.view.setHidden(!show_status);
        self.results.view.setHidden(!self.results_visible);
        self.status.view.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, status_h)));
        self.results.view.setFrame(NSRect::new(NSPoint::new(0.0, status_h), NSSize::new(w, results_h)));
        let ed_y = status_h + results_h + inc_h;
        // Editor area, minus the docking panels.
        let (ed_x, ed_w) = self.layout_docks(ed_y, h - ed_y, w);
        let ed_h = (h - ed_y - tab_h).max(0.0);
        let split = !self.other.docs.is_empty();
        let (left_w, right_x) = if split {
            let lw = ((ed_w - SPLITTER_W) * self.settings.split_ratio.clamp(0.1, 0.9)).round();
            (lw, ed_x + lw + SPLITTER_W)
        } else {
            (ed_w, ed_x + ed_w)
        };
        let right_w = (ed_x + ed_w - right_x).max(0.0);
        // Each view shows its hex editor instead of Scintilla when its
        // document is in hex mode.
        let act_hex = self.docs.get(self.cur).is_some_and(|d| d.hex.is_some());
        let oth_hex = self.other.docs.get(self.other.cur).is_some_and(|d| d.hex.is_some());
        let (p0_sci, p0_hex, p0_tab, p1_sci, p1_hex, p1_tab, p0_is_hex, p1_is_hex) = if self.active_pane == 0 {
            (&self.sci.view, &self.hex_view, &self.tabbar, &self.other.sci.view, &self.other.hex_view, &self.other.tabbar, act_hex, oth_hex)
        } else {
            (&self.other.sci.view, &self.other.hex_view, &self.other.tabbar, &self.sci.view, &self.hex_view, &self.tabbar, oth_hex, act_hex)
        };
        let f0 = NSRect::new(NSPoint::new(ed_x, ed_y), NSSize::new(left_w, ed_h));
        p0_sci.setFrame(f0);
        p0_hex.setFrame(f0);
        p0_tab.setFrame(NSRect::new(NSPoint::new(ed_x, h - tab_h), NSSize::new(left_w, tab_h)));
        p0_sci.setHidden(p0_is_hex);
        p0_hex.setHidden(!p0_is_hex);
        p0_tab.setHidden(!show_tabs);
        p1_sci.setHidden(!split || p1_is_hex);
        p1_hex.setHidden(!split || !p1_is_hex);
        p1_tab.setHidden(!split || !show_tabs);
        if split {
            let f1 = NSRect::new(NSPoint::new(right_x, ed_y), NSSize::new(right_w, ed_h));
            p1_sci.setFrame(f1);
            p1_hex.setFrame(f1);
            p1_tab.setFrame(NSRect::new(NSPoint::new(right_x, h - tab_h), NSSize::new(right_w, tab_h)));
        }
        self.splitter.setHidden(!split);
        self.splitter.setFrame(NSRect::new(NSPoint::new(ed_x + left_w, ed_y), NSSize::new(SPLITTER_W, h - ed_y)));
        self.tabbar.setNeedsDisplay(true);
        self.other.tabbar.setNeedsDisplay(true);

        // Status bar fields, right-aligned like Notepad++'s.
        let widths = [40.0, 110.0, 110.0, 270.0, 190.0];
        let fields = [&self.status.mode, &self.status.enc, &self.status.eol, &self.status.pos, &self.status.size];
        let mut x = w - 8.0;
        for (f, fw) in fields.iter().zip(widths) {
            x -= fw;
            f.setFrame(NSRect::new(NSPoint::new(x, 3.0), NSSize::new(fw - 6.0, 16.0)));
        }
        self.status.lang.setFrame(NSRect::new(NSPoint::new(8.0, 3.0), NSSize::new((x - 16.0).max(40.0), 16.0)));
    }

    // ------------------------------------------------------------------
    // Editor setup (ScintillaEditView::init equivalents)
    // ------------------------------------------------------------------

    fn init_editor(&mut self) {
        init_editor_view(&self.sci);
        init_editor_view(&self.other.sci);
        self.apply_view_settings();
    }

    fn init_results_view(&mut self) {
        let r = &self.results;
        r.send(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
        r.send(SCI_SETMODEVENTMASK, 0, 0);
        r.send(SCI_SETMARGINWIDTHN, 1, 0);
        r.send(SCI_SETMARGINWIDTHN, 0, 0);
        r.send(SCI_SETMARGINTYPEN, 2, SC_MARGIN_SYMBOL as isize);
        r.send(SCI_SETMARGINMASKN, 2, SC_MASK_FOLDERS as isize);
        r.send(SCI_SETMARGINWIDTHN, 2, 14);
        r.send(SCI_SETMARGINSENSITIVEN, 2, 1);
        for (m, sym) in [
            (SC_MARKNUM_FOLDEROPEN, SC_MARK_BOXMINUS),
            (SC_MARKNUM_FOLDER, SC_MARK_BOXPLUS),
            (SC_MARKNUM_FOLDERSUB, SC_MARK_VLINE),
            (SC_MARKNUM_FOLDERTAIL, SC_MARK_LCORNER),
            (SC_MARKNUM_FOLDEREND, SC_MARK_BOXPLUSCONNECTED),
            (SC_MARKNUM_FOLDEROPENMID, SC_MARK_BOXMINUSCONNECTED),
            (SC_MARKNUM_FOLDERMIDTAIL, SC_MARK_TCORNER),
        ] {
            r.send(SCI_MARKERDEFINE, m as usize, sym as isize);
        }
        r.send(SCI_SETREADONLY, 1, 0);
        r.send(SCI_SETCARETLINEVISIBLE, 1, 0);
        r.send(SCI_SETCARETLINEVISIBLEALWAYS, 1, 0);
        r.send(SCI_SETWRAPMODE, 0, 0);
    }

    /// Apply view-level options that don't depend on the document.
    pub fn apply_view_settings(&mut self) {
        apply_view_settings_to(&self.sci, &self.settings);
        apply_view_settings_to(&self.other.sci, &self.settings);
        if self.cur_large() {
            self.sci.send(SCI_SETWRAPMODE, 0, 0);
        }
        if self.with_other_pane(|a| a.cur_large()) == Some(true) {
            self.other.sci.send(SCI_SETWRAPMODE, 0, 0);
        }
        self.line_num_digits = 0;
        self.update_line_number_width();
    }
}

fn apply_view_settings_to(s: &Sci, st: &Settings) {
    {
        s.send(SCI_SETWRAPMODE, if st.word_wrap { SC_WRAP_WORD as usize } else { 0 }, 0);
        s.send(SCI_SETVIEWWS, if st.show_whitespace { SCWS_VISIBLEALWAYS as usize } else { 0 }, 0);
        s.send(SCI_SETVIEWEOL, st.show_eol as usize, 0);
        s.send(SCI_SETINDENTATIONGUIDES, if st.show_indent_guides { SC_IV_LOOKBOTH as usize } else { 0 }, 0);
        s.send(SCI_SETCARETLINEVISIBLE, st.highlight_current_line as usize, 0);
        s.send(SCI_SETZOOM, st.zoom as usize, 0);
        s.send(SCI_SETMARGINWIDTHN, MARGIN_BOOKMARK, if st.show_bookmark_margin { 16 } else { 0 });
        s.send(SCI_SETMARGINWIDTHN, MARGIN_HISTORY, if st.show_change_history { 7 } else { 0 });
        s.send(SCI_SETMARGINWIDTHN, MARGIN_FOLD, if st.show_fold_margin { 16 } else { 0 });
        if st.edge_column > 0 {
            s.send(SCI_SETEDGEMODE, EDGE_LINE as usize, 0);
            s.send(SCI_SETEDGECOLUMN, st.edge_column as usize, 0);
        } else {
            s.send(SCI_SETEDGEMODE, EDGE_NONE as usize, 0);
        }
        s.send(SCI_SETWRAPVISUALFLAGS, if st.show_wrap_symbol { SC_WRAPVISUALFLAG_END as usize } else { 0 }, 0);
        s.send(SCI_SETVIEWWS, if st.show_whitespace { SCWS_VISIBLEALWAYS as usize } else { 0 }, 0);
        // Non-printing characters / control characters & Unicode EOL
        // (ScintillaEditView::showNpc / showCcUniEol).
        s.call(SCI_CLEARALLREPRESENTATIONS);
        if st.show_npc {
            for (k, abbr) in crate::npc::NON_PRINTING {
                s.set_representation(k, abbr);
            }
        }
        for (k, abbr) in crate::npc::CC_UNI_EOL {
            if k[0] == 0 {
                continue;
            }
            if st.show_cc_unicode_eol {
                s.set_representation(k, abbr);
            } else {
                s.set_representation(k, "\u{200B}");
                s.send_bytes_key(SCI_SETREPRESENTATIONAPPEARANCE, k, SC_REPRESENTATION_PLAIN as isize);
            }
        }
    }
}

impl App {

    /// Dynamic line-number margin width (Notepad++ "dynamic width").
    pub fn update_line_number_width(&mut self) {
        if !self.settings.show_line_numbers {
            self.sci.send(SCI_SETMARGINWIDTHN, MARGIN_LINENUM, 0);
            self.line_num_digits = 0;
            return;
        }
        let lines = self.sci.line_count().max(1);
        let digits = (lines.to_string().len()).max(3);
        if digits != self.line_num_digits {
            self.line_num_digits = digits;
            let sample = format!("_{}", "9".repeat(digits));
            let w = self.sci.send_str(SCI_TEXTWIDTH, STYLE_LINENUMBER as usize, &sample);
            self.sci.send(SCI_SETMARGINWIDTHN, MARGIN_LINENUM, (w + 8) as isize);
        }
    }

    /// Per-document settings (Scintilla stores these in the document).
    fn apply_doc_settings(&mut self) {
        let st = &self.settings;
        let d = &self.docs[self.cur];
        let s = &self.sci;
        s.send(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
        s.send(SCI_SETEOLMODE, d.eol.sci_mode(), 0);
        s.send(SCI_SETTABWIDTH, st.tab_width as usize, 0);
        s.send(SCI_SETUSETABS, (!st.use_spaces) as usize, 0);
        s.send(SCI_SETINDENT, 0, 0);
        s.send(SCI_SETREADONLY, d.read_only as usize, 0);
        // Wrapping 5 million lines keeps Scintilla busy for minutes.
        let wrap = st.word_wrap && !d.large_file;
        s.send(SCI_SETWRAPMODE, if wrap { SC_WRAP_WORD as usize } else { 0 }, 0);
    }

    // ------------------------------------------------------------------
    // Language & styles (ScintillaEditView::defineDocType)
    // ------------------------------------------------------------------

    /// Attach the lexer and keyword lists for the current document.
    pub fn apply_language(&mut self) {
        if self.apply_udl_language() {
            return;
        }
        let lang = self.docs[self.cur].lang.clone();
        self.docs[self.cur].lexer_set = true;
        let info = langs::info(&lang);
        // A large document has no style bytes to lex into.
        let lexer = if self.cur_large() { "null" } else { info.map(|i| i.lexer).unwrap_or("null") };
        {
        let s = &self.sci;
        s.set_lexer(lexer);
        // Folding properties as set by Notepad++.
        for (k, v) in [
            ("fold", "1"),
            ("fold.compact", "0"),
            ("fold.comment", "1"),
            ("fold.preprocessor", "1"),
            ("fold.html", "1"),
            ("fold.hypertext.comment", "1"),
            ("fold.cpp.comment.explicit", "0"),
            ("fold.quotes.python", "1"),
            ("lexer.props.allow.initial.spaces", "0"),
            ("lexer.cpp.track.preprocessor", "0"),
            ("lexer.cpp.backquoted.strings", "1"),
        ] {
            s.set_property(k, v);
        }
        match lang.as_str() {
            "html" | "asp" | "jsp" | "php" => {
                // Hypertext lexer: 0 HTML, 1 JS, 2 VBS, 3 Python, 4 PHP, 5 SGML
                s.set_keywords(0, self.langs.keywords("html", "instre1"));
                s.set_keywords(1, self.langs.keywords("javascript", "instre1"));
                s.set_keywords(2, self.langs.keywords("vb", "instre1"));
                s.set_keywords(3, self.langs.keywords("python", "instre1"));
                s.set_keywords(4, self.langs.keywords("php", "instre1"));
                s.set_keywords(5, self.langs.keywords("html", "instre2"));
            }
            "xml" => {
                s.set_property("lexer.xml.allow.scripts", "0");
                s.set_keywords(5, self.langs.keywords("xml", "instre1"));
            }
            "javascript.js" | "typescript" | "swift" | "go" => {
                // These use the cpp lexer with their own lists.
                s.set_keywords(0, self.langs.keywords(&lang, "instre1"));
                s.set_keywords(1, self.langs.keywords(&lang, "type1"));
                s.set_keywords(3, self.langs.keywords(&lang, "instre2"));
            }
            _ => {
                if let Some(def) = self.langs.get(&lang) {
                    for (class, words) in &def.keywords {
                        if let Some(i) = langs::keyword_class_index(class) {
                            s.set_keywords(i, words);
                        }
                    }
                }
            }
        }
        }
        self.apply_styles();
        // Lexing a whole 500 MB JSON file up front takes ~25 s. Small files
        // are lexed now (fold levels ready for the fold commands); larger
        // ones as they are shown, with idle styling (init_editor_view).
        if self.sci.length() <= COLOURISE_ALL_MAX {
            self.sci.send(SCI_COLOURISE, 0, -1);
        }
    }

    /// Apply theme styles for the current document's language
    /// (ScintillaEditView::makeStyle + setSpecialStyle).
    pub fn apply_styles(&mut self) {
        let lang = self.docs.get(self.cur).map(|d| d.lang.clone()).unwrap_or_else(|| "normal".into());
        apply_theme_to(&self.sci, &self.theme, &self.settings, &lang);
        let udl = self.docs.get(self.cur).and_then(|d| d.udl.as_deref());
        crate::udl_ui::apply_udl_styles(&self.sci, &self.theme, &self.udls, udl);
        self.line_num_digits = 0;
        self.update_line_number_width();
    }

    pub fn apply_theme_chrome(&mut self) {
        unsafe {
            let name = if self.theme.is_dark() { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua };
            let appearance = NSAppearance::appearanceNamed(name);
            self.window.setAppearance(appearance.as_deref());
            if let Some(f) = &self.find {
                f.panel.setAppearance(appearance.as_deref());
            }
        }
        apply_theme_to(&self.results, &self.theme, &self.settings, "searchResult");
        if self.is_split() {
            let lang = self.other.docs[self.other.cur].lang.clone();
            apply_theme_to(&self.other.sci, &self.theme, &self.settings, &lang);
            let udl = self.other.docs[self.other.cur].udl.as_deref();
            crate::udl_ui::apply_udl_styles(&self.other.sci, &self.theme, &self.udls, udl);
        }
        self.panels_theme_changed();
        self.results.send(SCI_SETMARGINWIDTHN, 0, 0);
        self.tabbar.setNeedsDisplay(true);
    }

    // ------------------------------------------------------------------
    // Documents
    // ------------------------------------------------------------------

    fn next_untitled_name(&self) -> String {
        let mut n = 1;
        loop {
            let name = format!("new {n}");
            if !self.docs.iter().any(|d| d.path.is_none() && d.untitled == name) {
                return name;
            }
            n += 1;
        }
    }

    /// Create a Scintilla document and register it (not shown yet).
    pub(crate) fn create_doc(&mut self, path: Option<PathBuf>) -> usize {
        self.create_doc_opts(path, false)
    }

    /// `create_doc`; a `large` document is created the way Notepad++ creates
    /// one under the large file restriction: without style bytes (half the
    /// memory, no lexing) and with 64-bit positions (files over 2 GiB).
    pub(crate) fn create_doc_opts(&mut self, path: Option<PathBuf>, large: bool) -> usize {
        let opts = if large { SC_DOCUMENTOPTION_STYLES_NONE | SC_DOCUMENTOPTION_TEXT_LARGE } else { SC_DOCUMENTOPTION_DEFAULT };
        let sci_doc = self.sci.send(SCI_CREATEDOCUMENT, 0, opts as isize);
        let untitled = if path.is_none() { self.next_untitled_name() } else { String::new() };
        let id = self.next_id;
        self.next_id += 1;
        self.docs.push(Doc {
            id,
            sci_doc,
            path,
            untitled,
            encoding: TextEncoding::Utf8,
            eol: self.settings.default_eol,
            lang: "normal".into(),
            mtime: None,
            read_only: false,
            modified: false,
            force_dirty: false,
            state: ViewState::default(),
            missing_reported: false,
            lexer_set: false,
            pinned: false,
            tab_color: None,
            udl: None,
            monitoring: false,
            large_file: large,
            snapshot_gen: None,
            hex: None,
            text_loaded: true,
        });
        self.docs.len() - 1
    }

    pub fn new_doc(&mut self) -> usize {
        let idx = self.create_doc(None);
        self.switch_to(idx);
        self.enable_change_history();
        self.refresh_chrome();
        idx
    }

    fn enable_change_history(&self) {
        let flags = if self.settings.show_change_history { SC_CHANGE_HISTORY_ENABLED | SC_CHANGE_HISTORY_MARKERS } else { 0 };
        self.sci.send(SCI_SETCHANGEHISTORY, flags as usize, 0);
    }

    pub(crate) fn save_view_state(&mut self) {
        if self.cur >= self.docs.len() {
            return;
        }
        let s = &self.sci;
        let st = ViewState {
            first_line: s.call(SCI_GETFIRSTVISIBLELINE) as usize,
            anchor: s.call(SCI_GETANCHOR) as usize,
            caret: s.call(SCI_GETCURRENTPOS) as usize,
            x_offset: s.call(SCI_GETXOFFSET),
        };
        let modified = s.call(SCI_GETMODIFY) != 0;
        let d = &mut self.docs[self.cur];
        d.state = st;
        d.modified = modified;
    }

    /// Show document `idx` in the editor (Notepad_plus::activateBuffer).
    pub fn switch_to(&mut self, idx: usize) {
        if idx >= self.docs.len() {
            return;
        }
        let shown = self.sci.call(SCI_GETDOCPOINTER);
        if shown == self.docs[idx].sci_doc && idx == self.cur {
            return;
        }
        if shown != 0 && self.cur < self.docs.len() && self.docs[self.cur].sci_doc == shown {
            self.save_view_state();
        }
        self.cur = idx;
        self.sci.send(SCI_SETDOCPOINTER, 0, self.docs[idx].sci_doc);
        self.apply_doc_settings();
        // Styles are view-level; the lexer lives in the document.
        self.apply_styles();
        if !self.docs[idx].lexer_set {
            self.apply_language();
        }
        let st = self.docs[idx].state;
        self.sci.send(SCI_SETFIRSTVISIBLELINE, st.first_line, 0);
        self.sci.set_sel(st.anchor, st.caret);
        self.sci.send(SCI_SETXOFFSET, st.x_offset.max(0) as usize, 0);
        self.sci.send(SCI_SETFIRSTVISIBLELINE, st.first_line, 0);
        self.reset_scroll_tracking();
        self.sync_hex_view();
        self.refresh_chrome();
        self.on_update_ui(true);
        self.panels_doc_changed();
    }

    pub fn is_large_doc(&self, idx: usize) -> bool {
        self.docs.get(idx).is_some_and(|d| d.large_file)
    }

    /// The current document is open under the large file restriction.
    pub fn cur_large(&self) -> bool {
        self.is_large_doc(self.cur)
    }

    /// Would a file of `bytes` bytes be opened under the large file
    /// restriction?
    pub fn is_large_size(&self, bytes: u64) -> bool {
        self.settings.large_file_restriction && bytes >= self.settings.large_file_size_mb.max(1) * 1024 * 1024
    }

    pub fn is_dirty(&self, idx: usize) -> bool {
        let d = &self.docs[idx];
        let modified = if idx == self.cur { self.sci.call(SCI_GETMODIFY) != 0 } else { d.modified };
        modified || d.force_dirty || d.hex_modified()
    }

    fn is_pristine_untitled(&self, idx: usize) -> bool {
        let d = &self.docs[idx];
        d.path.is_none() && !self.is_dirty(idx) && idx == self.cur && self.sci.length() == 0
    }

    pub fn find_doc_by_path(&self, path: &Path) -> Option<usize> {
        let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.docs.iter().position(|d| {
            d.path.as_ref().map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canon).unwrap_or(false)
        })
    }

    pub fn open_paths(&mut self, paths: &[PathBuf]) {
        let mut last = None;
        for p in paths {
            if p.is_dir() {
                continue;
            }
            match self.open_file(p) {
                Ok(i) => last = Some(i),
                Err(e) => dialogs::info(self.mtm, "Cannot open file", &format!("{}\n\n{}", p.display(), e)),
            }
        }
        if let Some(i) = last {
            self.switch_to(i);
        }
        self.refresh_chrome();
    }

    /// Notepad_plus::doOpen.
    pub fn open_file(&mut self, path: &Path) -> Result<usize, String> {
        if let Some(i) = self.find_doc_by_path(path) {
            self.switch_to(i);
            return Ok(i);
        }
        // Already open in the other view: go there (Notepad++ behaviour).
        if self.with_other_pane(|a| a.find_doc_by_path(path)).flatten().is_some() {
            let p = self.active_pane ^ 1;
            self.activate_pane(p);
            if let Some(i) = self.find_doc_by_path(path) {
                self.switch_to(i);
                return Ok(i);
            }
        }
        self.open_file_here(path)
    }

    /// Open `path` in the active view (no check of the other view).
    pub(crate) fn open_file_here(&mut self, path: &Path) -> Result<usize, String> {
        if let Some(i) = self.find_doc_by_path(path) {
            self.switch_to(i);
            return Ok(i);
        }
        if !path.exists() {
            // Notepad++ offers to create it.
            let r = dialogs::alert(
                self.mtm,
                "File does not exist",
                &format!("\"{}\" doesn't exist. Create it?", path.display()),
                &["Yes", "No"],
                false,
            );
            if r != 0 {
                return Err("File not found".into());
            }
            std::fs::write(path, b"").map_err(|e| e.to_string())?;
        }
        let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
        let large = self.is_large_size(size);
        // Replace a pristine "new 1" like Notepad++ does.
        let replace = self.docs.len() == 1 && self.cur == 0 && self.is_pristine_untitled(0);
        // Binary data goes to the hex editor, never through a text decoder.
        if let Some(r) = self.open_binary(path, replace) {
            return r;
        }
        let idx = self.create_doc_opts(Some(path.to_path_buf()), large);
        self.switch_to(idx);
        if let Err(e) = self.load_file(path, None) {
            self.close_doc_silently(idx);
            return Err(e.to_string());
        }
        let d = &mut self.docs[idx];
        d.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        d.read_only = std::fs::metadata(path).map(|m| m.permissions().readonly()).unwrap_or(false);
        // A UDL claiming the extension wins over the built-in languages.
        let (lang, udl) = if large { (None, None) } else { self.detect_language_of(path) };
        let lang = lang.or_else(|| {
            if large {
                return None;
            }
            let head = self.sci.text_range(0, self.sci.length().min(1024));
            Langs::detect_from_content(&head).map(|s| s.to_string())
        });
        self.docs[idx].lang = lang.unwrap_or_else(|| "normal".into());
        self.docs[idx].udl = udl;
        self.apply_doc_settings();
        self.apply_language();
        self.settings.push_recent(&path.to_string_lossy());
        self.closed.retain(|p| p != path);
        if replace {
            self.close_doc_silently(0);
        }
        let idx = self.find_doc_by_path(path).unwrap_or(self.cur);
        self.refresh_chrome();
        Ok(idx)
    }

    /// Load a file into the current document.
    pub(crate) fn load_file(&mut self, path: &Path, enc: Option<TextEncoding>) -> std::io::Result<()> {
        let mut f = std::fs::File::open(path)?;
        let size = f.metadata()?.len() as usize;
        self.load_reader(&mut f, size, enc)
    }

    /// Read, decode and load a file's bytes into the current document.
    ///
    /// The text goes into Scintilla a few megabytes at a time as it is read
    /// and decoded, with undo collection off: a 500 MB file is held once,
    /// in Scintilla, instead of also as file bytes, as a decoded string and
    /// as the undo record of the insertion.
    pub(crate) fn load_reader<R: std::io::Read + std::io::Seek>(&mut self, r: &mut R, size: usize, enc: Option<TextEncoding>) -> std::io::Result<()> {
        let ro = self.sci.call(SCI_GETREADONLY);
        let s = &self.sci;
        s.send(SCI_SETREADONLY, 0, 0);
        s.send(SCI_SETCHANGEHISTORY, 0, 0);
        s.send(SCI_SETUNDOCOLLECTION, 0, 0);
        s.call(SCI_CLEARALL);
        s.send(SCI_ALLOCATE, size + 1024, 0);
        let sized = Cell::new(false);
        let result = encoding::decode_stream(r, enc, || {
            // Clearing everything frees Scintilla's buffers: allocate again
            // so that the second pass doesn't grow them step by step.
            s.call(SCI_CLEARALL);
            s.send(SCI_ALLOCATE, size + 1024, 0);
            sized.set(false);
        }, |piece| {
            if !sized.get() && piece.len() >= 1 << 20 {
                // Size the line index once, from the line density of the
                // first piece, instead of letting it grow (and copy) step
                // by step over millions of lines.
                sized.set(true);
                let nl = piece.bytes().filter(|&b| b == b'\n').count();
                let est = (nl as f64 * size as f64 / piece.len() as f64 * 1.05) as usize + 1024;
                s.send(SCI_ALLOCATELINES, est, 0);
            }
            s.send_bytes(SCI_APPENDTEXT, piece.as_bytes());
        });
        s.send(SCI_SETUNDOCOLLECTION, 1, 0);
        s.call(SCI_EMPTYUNDOBUFFER);
        s.call(SCI_SETSAVEPOINT);
        let eol = encoding::detect_eol_bytes(s.range_bytes(0, s.length())).unwrap_or(self.settings.default_eol);
        self.enable_change_history();
        self.sci.send(SCI_SETREADONLY, ro as usize, 0);
        self.sci.goto_pos(0);
        let d = &mut self.docs[self.cur];
        d.encoding = result.as_ref().map(|e| *e).unwrap_or(TextEncoding::Utf8);
        d.eol = eol;
        d.force_dirty = false;
        d.modified = false;
        self.sci.send(SCI_SETEOLMODE, eol.sci_mode(), 0);
        self.line_num_digits = 0;
        self.update_line_number_width();
        result.map(|_| ())
    }

    /// Reload current document from disk (File ▸ Reload from Disk).
    pub fn reload_current(&mut self, ask: bool, enc: Option<TextEncoding>) {
        let Some(path) = self.docs[self.cur].path.clone() else { return };
        if ask && self.is_dirty(self.cur) {
            let r = dialogs::alert(
                self.mtm,
                "Reload",
                &format!("Are you sure you want to reload the current file and lose the changes made in {APP_NAME}?"),
                &["Reload", "Cancel"],
                true,
            );
            if r != 0 {
                return;
            }
        }
        if self.cur_hex().is_some() {
            self.reload_hex(&path);
            return;
        }
        // Opened before the document is cleared, so that a missing or
        // unreadable file leaves the text as it was.
        match std::fs::File::open(&path) {
            Ok(mut file) => {
                let caret = self.sci.current_pos();
                let first = self.sci.call(SCI_GETFIRSTVISIBLELINE) as usize;
                let size = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
                if let Err(e) = self.load_reader(&mut file, size, enc) {
                    // Only part of the file is loaded: don't let it be
                    // saved over the real one.
                    self.docs[self.cur].read_only = true;
                    self.sci.send(SCI_SETREADONLY, 1, 0);
                    dialogs::info(self.mtm, "Reload failed", &format!("{e}\n\nThe document shows only part of the file and was made read-only."));
                }
                self.docs[self.cur].mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                self.docs[self.cur].missing_reported = false;
                self.apply_language();
                let caret = caret.min(self.sci.length());
                self.sci.goto_pos(caret);
                self.sci.send(SCI_SETFIRSTVISIBLELINE, first, 0);
            }
            Err(e) => dialogs::info(self.mtm, "Reload failed", &e.to_string()),
        }
        self.refresh_chrome();
    }

    /// Write current text of document `idx` to `path`.
    pub(crate) fn write_doc(&mut self, idx: usize, path: &Path) -> Result<(), String> {
        let prev = self.cur;
        if idx != self.cur {
            self.switch_to(idx);
        }
        let r = self.write_shown_doc(idx, path);
        if prev != idx {
            self.switch_to(prev);
        }
        r
    }

    /// `write_doc` for the shown document `idx`.
    fn write_shown_doc(&mut self, idx: usize, path: &Path) -> Result<(), String> {
        if let Some(h) = self.docs[idx].hex.clone() {
            // The bytes, exactly.
            return std::fs::write(path, &h.borrow().bytes).map_err(|e| e.to_string());
        }
        let enc = self.docs[idx].encoding;
        if matches!(enc, TextEncoding::Legacy(_)) && encoding::has_unmappable(&self.sci.text_cow(), enc) {
            let r = dialogs::alert(
                self.mtm,
                "Encoding warning",
                &format!(
                    "Some characters in \"{}\" cannot be represented in {} and will be replaced. Save anyway?\n\nTip: use Encoding ▸ Convert to UTF-8.",
                    self.docs[idx].display_name(),
                    enc.display_name()
                ),
                &["Save", "Cancel"],
                true,
            );
            if r != 0 {
                return Err("Cancelled".into());
            }
        }
        self.write_text_to(path, enc).map_err(|e| e.to_string())
    }

    /// Write the shown document to `path` in `enc` straight from
    /// Scintilla's buffer, encoding a piece at a time: saving never builds
    /// the whole file in memory (UTF-8 is written as it is stored).
    fn write_text_to(&self, path: &Path, enc: TextEncoding) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
        match enc {
            TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
                f.write_all(enc.bom())?;
                f.write_all(self.sci.range_bytes(0, self.sci.length()))?;
            }
            _ => encoding::write_encoded(&mut f, &self.sci.text_cow(), enc)?,
        }
        f.flush()
    }

    /// Save document `idx` (asking for a name if untitled).
    pub fn save_doc(&mut self, idx: usize) -> bool {
        let Some(path) = self.docs[idx].path.clone() else {
            return self.save_doc_as(idx, false);
        };
        match self.write_doc(idx, &path) {
            Ok(()) => {
                self.mark_saved(idx, &path);
                true
            }
            Err(e) => {
                if e != "Cancelled" {
                    dialogs::info(
                        self.mtm,
                        "Save failed",
                        &format!("Please check whether this file is opened in another program or is write-protected.\n\n{}\n{}", path.display(), e),
                    );
                }
                false
            }
        }
    }

    fn mark_saved(&mut self, idx: usize, path: &Path) {
        let prev = self.cur;
        if idx != self.cur {
            self.switch_to(idx);
        }
        self.sci.call(SCI_SETSAVEPOINT);
        if let Some(h) = &self.docs[idx].hex {
            h.borrow_mut().mark_saved();
        }
        let sd = self.docs[idx].sci_doc;
        self.set_modified_flag(sd, false);
        let d = &mut self.docs[idx];
        d.force_dirty = false;
        d.modified = false;
        d.mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        d.missing_reported = false;
        if prev != idx {
            self.switch_to(prev);
        }
        self.refresh_chrome();
    }

    pub fn save_doc_as(&mut self, idx: usize, copy: bool) -> bool {
        let d = &self.docs[idx];
        let name = d.path.as_ref().and_then(|p| p.file_name()).map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| format!("{}.txt", d.untitled));
        let dir = d.path.as_ref().and_then(|p| p.parent().map(|x| x.to_path_buf()));
        let Some(path) = dialogs::save_file(self.mtm, &name, dir.as_deref()) else { return false };
        if let Some(other) = self.find_doc_by_path(&path) {
            if other != idx {
                dialogs::info(self.mtm, "Save As", "The file is already opened in another tab. Please close it first.");
                return false;
            }
        }
        if let Err(e) = self.write_doc(idx, &path) {
            if e != "Cancelled" {
                dialogs::info(self.mtm, "Save failed", &e);
            }
            return false;
        }
        if copy {
            return true;
        }
        self.docs[idx].path = Some(path.clone());
        self.docs[idx].untitled.clear();
        self.settings.push_recent(&path.to_string_lossy());
        // Re-detect the language for a newly named file.
        if self.docs[idx].lang == "normal" {
            let (lang, udl) = self.detect_language_of(&path);
            if let Some(l) = lang {
                self.docs[idx].lang = l;
                self.docs[idx].udl = udl;
                if idx == self.cur {
                    self.apply_language();
                }
            }
        }
        self.mark_saved(idx, &path);
        true
    }

    pub fn save_all(&mut self) {
        let ok = self.save_all_pane();
        if ok {
            self.with_other_pane(|a| a.save_all_pane());
        }
        self.refresh_chrome();
    }

    fn save_all_pane(&mut self) -> bool {
        for i in 0..self.docs.len() {
            if self.is_dirty(i) && !self.save_doc(i) {
                return false;
            }
        }
        true
    }

    /// Close without prompting.
    pub(crate) fn close_doc_silently(&mut self, idx: usize) {
        if idx >= self.docs.len() {
            return;
        }
        if self.docs.len() == 1 && !self.other.docs.is_empty() {
            // The view becomes empty: the other view takes over.
            let d = self.docs.remove(0);
            if let Some(p) = &d.path {
                if !self.other.docs.iter().any(|o| o.sci_doc == d.sci_doc) {
                    self.closed.push(p.clone());
                }
            }
            self.sci.send(SCI_SETDOCPOINTER, 0, 0);
            self.sci.send(SCI_RELEASEDOCUMENT, 0, d.sci_doc);
            self.cur = 0;
            self.swap_raw();
            self.after_view_change();
            return;
        }
        if self.docs.len() == 1 {
            // Keep one document open, like Notepad++ (replace by new 1).
            let new_idx = self.create_doc(None);
            self.switch_to(new_idx);
        } else if idx == self.cur {
            let next = if idx + 1 < self.docs.len() { idx + 1 } else { idx - 1 };
            self.switch_to(next);
        }
        let d = self.docs.remove(idx);
        if let Some(p) = &d.path {
            if !self.other.docs.iter().any(|o| o.sci_doc == d.sci_doc) {
                self.closed.push(p.clone());
            }
        }
        if self.cur > idx {
            self.cur -= 1;
        }
        self.sci.send(SCI_RELEASEDOCUMENT, 0, d.sci_doc);
        // Make the untitled name reusable ("new 1" again) like Notepad++.
        if self.docs.len() == 1 && self.docs[0].path.is_none() && !self.is_dirty(0) && self.sci.length() == 0 {
            self.docs[0].untitled = "new 1".into();
        }
    }

    /// Close with "Save changes?" prompt. Returns false if cancelled.
    pub fn close_doc(&mut self, idx: usize) -> bool {
        if idx >= self.docs.len() {
            return true;
        }
        if self.is_dirty(idx) && !self.has_clone_in_other(idx) {
            if idx != self.cur {
                self.switch_to(idx);
            }
            match dialogs::ask_save(self.mtm, &self.docs[idx].full_name()) {
                Some(true) => {
                    if !self.save_doc(idx) {
                        return false;
                    }
                }
                Some(false) => {}
                None => return false,
            }
        }
        self.close_doc_silently(idx);
        self.refresh_chrome();
        true
    }

    pub fn close_doc_at(&mut self, idx: usize) {
        self.close_doc(idx);
    }

    /// Close several documents (by id, since indices shift).
    pub fn close_docs(&mut self, ids: Vec<u64>) {
        for id in ids {
            if let Some(i) = self.docs.iter().position(|d| d.id == id) {
                if !self.close_doc(i) {
                    break;
                }
            }
        }
        self.refresh_chrome();
    }

    pub fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.docs.len() || to >= self.docs.len() || from == to {
            return;
        }
        let cur_id = self.docs[self.cur].id;
        let d = self.docs.remove(from);
        self.docs.insert(to, d);
        self.cur = self.docs.iter().position(|d| d.id == cur_id).unwrap_or(0);
        self.refresh_chrome();
    }

    pub fn current_doc(&self) -> &Doc {
        &self.docs[self.cur]
    }

    // ------------------------------------------------------------------
    // Chrome: tabs, title, status bar
    // ------------------------------------------------------------------

    pub fn refresh_chrome(&mut self) {
        if self.docs.is_empty() {
            return;
        }
        self.sync_clones();
        let id = self.docs[self.cur].id;
        if self.mru.last() != Some(&id) {
            self.mru.retain(|&x| x != id);
            self.mru.push(id);
            if self.mru.len() > 64 {
                self.mru.remove(0);
            }
        }
        let tabs: Vec<TabInfo> = (0..self.docs.len())
            .map(|i| TabInfo {
                title: self.docs[i].display_name(),
                dirty: self.is_dirty(i),
                read_only: self.docs[i].read_only,
                pinned: self.docs[i].pinned,
                color: self.docs[i].tab_color,
            })
            .collect();
        let split = self.is_split();
        ui::update_tabs(&self.tabbar, tabs, self.cur, true);
        if split {
            let other = self.other_tab_infos();
            ui::update_tabs(&self.other.tabbar, other, self.other.cur, false);
        }
        self.panels_chrome_changed();
        let d = &self.docs[self.cur];
        let dirty = self.is_dirty(self.cur);
        let title = format!("{}{} - {}", if dirty { "*" } else { "" }, d.full_name(), APP_NAME);
        self.window.setTitle(&NSString::from_str(&title));
        self.window.setDocumentEdited(dirty);
        match &d.path {
            Some(p) => self.window.setRepresentedURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy())))),
            None => self.window.setRepresentedURL(None),
        }
        self.update_status();
    }

    pub fn update_status(&mut self) {
        if self.docs.is_empty() {
            return;
        }
        if let Some(fields) = self.hex_status() {
            let st = &self.status;
            for (f, t) in [&st.lang, &st.size, &st.pos, &st.eol, &st.enc, &st.mode].into_iter().zip(fields) {
                f.setStringValue(&NSString::from_str(&t));
            }
            return;
        }
        let s = &self.sci;
        let d = &self.docs[self.cur];
        let mut lang = match &d.udl {
            Some(u) => format!("User Defined language file - {u}"),
            None => langs::info(&d.lang).map(|i| i.long).unwrap_or("Normal text file").to_string(),
        };
        if d.large_file {
            lang.push_str(" (large file)");
        }
        let len = s.length();
        let lines = s.line_count();
        let pos = s.current_pos();
        let line = s.line_from_pos(pos);
        let col = s.send(SCI_GETCOLUMN, pos, 0) as usize;
        let (ss, se) = s.selection();
        let nsel = s.call(SCI_GETSELECTIONS) as usize;
        let sel = if nsel > 1 {
            let total: usize = (0..nsel)
                .map(|i| (s.send(SCI_GETSELECTIONNEND, i, 0) - s.send(SCI_GETSELECTIONNSTART, i, 0)).max(0) as usize)
                .sum();
            format!("Sel: {} | {} ranges", total, nsel)
        } else if se > ss {
            let chars = s.count_chars(ss, se);
            let sel_lines = s.line_from_pos(se) - s.line_from_pos(ss) + 1;
            format!("Sel: {} | {}", chars, sel_lines)
        } else {
            format!("Pos: {}", pos + 1)
        };
        let set = |f: &NSTextField, t: &str| f.setStringValue(&NSString::from_str(t));
        set(&self.status.lang, &lang);
        set(&self.status.size, &format!("length: {}    lines: {}", len, lines));
        set(&self.status.pos, &format!("Ln: {}    Col: {}    {}", line + 1, col + 1, sel));
        set(&self.status.eol, d.eol.display_name());
        set(&self.status.enc, &d.encoding.display_name());
        set(&self.status.mode, if s.call(SCI_GETOVERTYPE) != 0 { "OVR" } else { "INS" });
    }

    pub fn set_status_message(&self, msg: &str) {
        self.status.lang.setStringValue(&NSString::from_str(msg));
    }

    // ------------------------------------------------------------------
    // Notifications (NppNotification.cpp)
    // ------------------------------------------------------------------

    fn handle_notification(&mut self, which: u8, n: &SCNotification) {
        let code = n.code as i64;
        let pane = match which {
            0 => Some(0u8),
            2 => Some(1u8),
            _ => None,
        };
        if let Some(p) = pane {
            if p != self.active_pane {
                self.handle_inactive_notification(p, n);
                return;
            }
        }
        if which >= 3 {
            self.panel_sci_notification(which, n);
            return;
        }
        if which == 1 {
            if code == SCN_DOUBLECLICK {
                let line = self.results.line_from_pos(n.position.max(0) as usize);
                self.goto_result_line(line);
            } else if code == SCN_MARGINCLICK {
                let line = self.results.line_from_pos(n.position.max(0) as usize);
                self.results.send(SCI_TOGGLEFOLD, line, 0);
            }
            return;
        }
        match code {
            SCN_SAVEPOINTREACHED | SCN_SAVEPOINTLEFT => {
                if self.cur < self.docs.len() {
                    let sd = self.docs[self.cur].sci_doc;
                    self.set_modified_flag(sd, code == SCN_SAVEPOINTLEFT);
                }
                self.refresh_chrome();
            }
            SCN_UPDATEUI => {
                let content_or_sel = n.updated & (SC_UPDATE_CONTENT | SC_UPDATE_SELECTION) as i32 != 0;
                if n.updated & SC_UPDATE_CONTENT as i32 != 0 {
                    self.panels_content_changed();
                }
                if n.updated & (SC_UPDATE_V_SCROLL | SC_UPDATE_H_SCROLL) as i32 != 0 {
                    self.sync_scroll();
                    self.panels_scrolled();
                }
                self.on_update_ui(content_or_sel);
                self.autocomplete_update_ui();
            }
            SCN_CALLTIPCLICK => self.autocomplete_calltip_click(n.position as i32),
            SCN_AUTOCSELECTION => self.autocomplete_selection(n.list_completion_method),
            SCN_CHARADDED => {
                self.on_char_added(n.ch);
                self.autocomplete_char_added(n.ch);
            }
            SCN_MARGINCLICK => {
                let line = self.sci.line_from_pos(n.position.max(0) as usize);
                if n.margin as usize == MARGIN_FOLD {
                    self.sci.send(SCI_TOGGLEFOLD, line, 0);
                } else if n.margin as usize == MARGIN_BOOKMARK || n.margin as usize == MARGIN_LINENUM {
                    if !self.show_hidden_after(line) {
                        self.toggle_bookmark(line);
                    }
                }
            }
            SCN_ZOOM => {
                self.settings.zoom = self.sci.call(SCI_GETZOOM) as i32;
                self.line_num_digits = 0;
                self.update_line_number_width();
                if self.settings.zoom_sync {
                    self.other.sci.send(SCI_SETZOOM, self.settings.zoom as usize, 0);
                }
            }
            _ => {}
        }
    }

    pub fn on_update_ui(&mut self, sel_or_content_changed: bool) {
        self.update_line_number_width();
        self.update_status();
        if self.settings.brace_highlight && !self.cur_large() {
            self.brace_match();
        }
        if sel_or_content_changed || self.settings.smart_highlight {
            self.smart_highlight();
        }
    }

    /// Notepad_plus::braceMatch.
    fn brace_match(&mut self) {
        let s = &self.sci;
        let caret = s.current_pos();
        let len = s.length();
        let is_brace = |c: isize| matches!(c as u8, b'(' | b')' | b'[' | b']' | b'{' | b'}');
        let mut brace_at = None;
        if caret > 0 && is_brace(s.send(SCI_GETCHARAT, caret - 1, 0)) {
            brace_at = Some(caret - 1);
        } else if caret < len && is_brace(s.send(SCI_GETCHARAT, caret, 0)) {
            brace_at = Some(caret);
        }
        match brace_at {
            None => {
                s.send(SCI_BRACEHIGHLIGHT, usize::MAX, -1);
                s.send(SCI_SETHIGHLIGHTGUIDE, 0, 0);
            }
            Some(a) => {
                let doc = s.call(SCI_GETDOCPOINTER);
                let key = (doc, a, doc_generation(doc));
                let b = match self.last_brace {
                    Some((k, b)) if k == key => b,
                    _ => {
                        let b = s.send(SCI_BRACEMATCH, a, 0);
                        self.last_brace = Some((key, b));
                        b
                    }
                };
                if b < 0 {
                    s.send(SCI_BRACEBADLIGHT, a, 0);
                    s.send(SCI_SETHIGHLIGHTGUIDE, 0, 0);
                } else {
                    s.send(SCI_BRACEHIGHLIGHT, a, b);
                    if self.settings.show_indent_guides {
                        let ca = s.send(SCI_GETCOLUMN, a, 0);
                        let cb = s.send(SCI_GETCOLUMN, b as usize, 0);
                        s.send(SCI_SETHIGHLIGHTGUIDE, ca.min(cb) as usize, 0);
                    }
                }
            }
        }
    }

    /// SmartHighlighter::highlightView: mark all visible occurrences of the
    /// selected word.
    fn smart_highlight(&mut self) {
        let s = &self.sci;
        let len = s.length();
        let (ss, se) = s.selection();
        let word = if self.settings.smart_highlight && se > ss && se - ss < 256 && s.call(SCI_GETSELECTIONS) == 1 {
            let w = s.text_range(ss, se);
            if !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || c == '_') {
                // Only whole words (Notepad++ default "match whole word only").
                let ws = s.send(SCI_WORDSTARTPOSITION, ss, 1) as usize;
                let we = s.send(SCI_WORDENDPOSITION, ss, 1) as usize;
                if ws == ss && we == se {
                    w
                } else {
                    String::new()
                }
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        s.send(SCI_SETINDICATORCURRENT, INDIC_SMART, 0);
        s.send(SCI_INDICATORCLEARRANGE, 0, len as isize);
        self.last_smart_word = word.clone();
        if word.is_empty() {
            return;
        }
        let first_vis = s.call(SCI_GETFIRSTVISIBLELINE) as usize;
        let first = s.send(SCI_DOCLINEFROMVISIBLE, first_vis, 0) as usize;
        let last = s.send(SCI_DOCLINEFROMVISIBLE, first_vis + s.call(SCI_LINESONSCREEN) as usize + 1, 0) as usize;
        let start = s.line_start(first);
        let end = s.line_end(last.min(s.line_count().saturating_sub(1)));
        let text = s.text_range(start, end);
        let opts = crate::search::SearchOptions { match_case: true, whole_word: true, ..Default::default() };
        if let Ok(m) = crate::search::Matcher::new(&word, &opts) {
            for hit in m.iter(&text, 0, text.len()) {
                s.send(SCI_INDICATORFILLRANGE, start + hit.start, (hit.end - hit.start) as isize);
            }
        }
    }

    #[allow(dead_code)]
    pub(crate) fn handle_char_added_for_test(&mut self, ch: i32) {
        self.on_char_added(ch);
    }

    /// Auto-indent (Notepad_plus::maintainIndentation) and auto-close.
    fn on_char_added(&mut self, ch: i32) {
        let s = &self.sci;
        let eol = self.docs[self.cur].eol;
        let is_newline = (ch == '\n' as i32 && eol != Eol::Cr) || (ch == '\r' as i32 && eol == Eol::Cr);
        if is_newline && self.settings.auto_indent {
            let cur_line = s.line_from_pos(s.current_pos());
            if cur_line == 0 {
                return;
            }
            let prev = cur_line - 1;
            let mut indent = s.send(SCI_GETLINEINDENTATION, prev, 0);
            let prev_text = s.line_text(prev);
            let trimmed = prev_text.trim_end();
            let lang = self.docs[self.cur].lang.as_str();
            let c_like = matches!(
                lang,
                "c" | "cpp" | "cs" | "java" | "javascript.js" | "typescript" | "rust" | "go" | "swift" | "php" | "objc" | "css" | "json" | "json5" | "perl"
            );
            if (c_like && trimmed.ends_with('{')) || (lang == "python" && trimmed.ends_with(':')) {
                indent += self.settings.tab_width as isize;
            }
            if indent > 0 {
                s.send(SCI_SETLINEINDENTATION, cur_line, indent);
                let p = s.send(SCI_GETLINEINDENTPOSITION, cur_line, 0);
                s.goto_pos(p as usize);
            }
            return;
        }
        if self.settings.auto_close_brackets && ch > 0 && ch < 128 {
            let close = match ch as u8 {
                b'(' => Some(")"),
                b'[' => Some("]"),
                b'{' => Some("}"),
                b'"' => Some("\""),
                b'\'' => Some("'"),
                _ => None,
            };
            if let Some(c) = close {
                let pos = s.current_pos();
                s.send_str(SCI_INSERTTEXT, pos, c);
            }
        }
    }

    pub fn toggle_bookmark(&self, line: usize) {
        let has = self.sci.send(SCI_MARKERGET, line, 0) & (1 << MARK_BOOKMARK) != 0;
        if has {
            self.sci.send(SCI_MARKERDELETE, line, MARK_BOOKMARK as isize);
        } else {
            self.sci.send(SCI_MARKERADD, line, MARK_BOOKMARK as isize);
        }
    }

    // ------------------------------------------------------------------
    // Startup / session / quit
    // ------------------------------------------------------------------

    fn startup(&mut self) {
        self.apply_theme_chrome();
        if self.settings.remember_session {
            self.restore_session(&Session::load(), true);
        }
        if self.docs.is_empty() {
            self.new_doc();
        }
        self.layout();
    }

    /// Restore a session. `trusted` is true only for the app's own
    /// session.json; imported session files (File ▸ Load Session) never
    /// restore snapshots and never bind documents to non-existent paths.
    pub fn restore_session(&mut self, session: &Session, trusted: bool) {
        self.restore_pane_files(&session.files, session.active, trusted);
        if !session.sub_files.is_empty() {
            if !self.docs.is_empty() {
                self.save_view_state();
            }
            self.swap_raw();
            self.restore_pane_files(&session.sub_files, session.sub_active, trusted);
            let want_sub = session.active_view == 1;
            if self.docs.is_empty() || !want_sub {
                if !self.docs.is_empty() {
                    self.save_view_state();
                }
                self.swap_raw();
            }
        }
        if self.docs.is_empty() && !self.other.docs.is_empty() {
            self.swap_raw();
        }
        if !self.docs.is_empty() {
            self.after_view_change();
        }
    }

    fn restore_pane_files(&mut self, files: &[SessionFile], active: usize, trusted: bool) {
        let backup_root = std::fs::canonicalize(config::backup_dir()).ok();
        for f in files {
            // Snapshots must live in our own backup folder.
            let backup: Option<PathBuf> = if trusted {
                f.backup.as_ref().and_then(|b| std::fs::canonicalize(b).ok()).filter(|b| {
                    backup_root.as_ref().map(|root| b.starts_with(root)).unwrap_or(false)
                })
            } else {
                None
            };
            let f = &SessionFile { backup: backup.map(|b| b.to_string_lossy().to_string()), ..f.clone() };
            let before = self.docs.len();
            let mut idx = None;
            if let Some(p) = &f.path {
                let path = PathBuf::from(p);
                if path.exists() {
                    // Open in the other view too: a clone (Notepad++ sessions
                    // can hold the same file in both views).
                    let in_other = self.with_other_pane(|a| a.find_doc_by_path(&path)).flatten();
                    if let (Some(oi), None) = (in_other, self.find_doc_by_path(&path)) {
                        let i = self.adopt_clone(oi);
                        self.switch_to(i);
                        idx = Some(i);
                    } else if let Ok(i) = self.open_file_here(&path) {
                        idx = Some(i);
                    }
                }
            }
            if idx.is_none() {
                if let Some(backup) = &f.backup {
                    if f.path.is_none() || f.path.as_ref().map(|p| !Path::new(p).exists()).unwrap_or(false) {
                        let i = self.create_doc(f.path.as_ref().map(PathBuf::from));
                        if let Some(name) = &f.untitled_name {
                            if f.path.is_none() {
                                self.docs[i].untitled = name.clone();
                            }
                        }
                        self.switch_to(i);
                        idx = Some(i);
                    }
                    let _ = backup;
                } else if f.path.is_none() {
                    continue;
                }
            }
            let Some(i) = idx else { continue };
            if self.docs.len() == before && self.docs.len() > 1 {
                continue;
            }
            self.switch_to(i);
            if f.hex {
                // Back in the hex editor, with its unsaved bytes.
                self.restore_hex(f.backup.as_deref().map(Path::new));
                let d = &mut self.docs[i];
                d.read_only = f.read_only || d.read_only;
                d.pinned = f.pinned;
                d.tab_color = f.tab_color;
                continue;
            }
            if let Some(enc) = TextEncoding::from_id(&f.encoding) {
                if enc != self.docs[i].encoding && f.backup.is_none() {
                    if let Some(p) = self.docs[i].path.clone() {
                        let _ = self.load_file(&p, Some(enc));
                    }
                }
                self.docs[i].encoding = enc;
            }
            // Unsaved snapshot.
            if let Some(b) = &f.backup {
                // Raw bytes: snapshots are written straight from Scintilla's
                // buffer, which may hold bytes that aren't valid UTF-8.
                if let Ok(text) = std::fs::read(b) {
                    self.sci.send(SCI_SETCHANGEHISTORY, 0, 0);
                    self.sci.send(SCI_SETUNDOCOLLECTION, 0, 0);
                    self.sci.set_text_bytes(&text);
                    self.sci.send(SCI_SETUNDOCOLLECTION, 1, 0);
                    self.sci.call(SCI_EMPTYUNDOBUFFER);
                    if self.docs[i].path.is_some() {
                        self.docs[i].force_dirty = true;
                    } else {
                        self.sci.call(SCI_SETSAVEPOINT);
                        self.docs[i].force_dirty = !text.is_empty();
                    }
                    self.enable_change_history();
                }
            }
            if let Some(eol) = f.eol {
                self.docs[i].eol = eol;
                self.sci.send(SCI_SETEOLMODE, eol.sci_mode(), 0);
            }
            if let Some(u) = f.udl.as_ref().filter(|u| crate::udl::find_by_name(&self.udls, u).is_some()) {
                self.docs[i].udl = Some(u.clone());
                self.docs[i].lang = "udf".into();
            } else if !f.lang.is_empty() && f.lang != "udf" && langs::info(&f.lang).is_some() {
                self.docs[i].udl = None;
                self.docs[i].lang = f.lang.clone();
            }
            self.docs[i].read_only = f.read_only || self.docs[i].read_only;
            self.docs[i].pinned = f.pinned;
            self.docs[i].tab_color = f.tab_color;
            self.apply_doc_settings();
            self.apply_language();
            for &l in &f.bookmarks {
                self.sci.send(SCI_MARKERADD, l, MARK_BOOKMARK as isize);
            }
            let len = self.sci.length();
            self.sci.set_sel(f.anchor.min(len), f.caret.min(len));
            self.sci.send(SCI_SETFIRSTVISIBLELINE, f.first_visible_line, 0);
            self.save_view_state();
            self.docs[i].state.first_line = f.first_visible_line;
        }
        if !self.docs.is_empty() {
            let a = active.min(self.docs.len() - 1);
            self.switch_to(a);
        }
    }

    /// Build the session; with `backups`, write snapshots of unsaved docs.
    pub fn build_session(&mut self, backups: bool) -> Session {
        let dir = config::backup_dir();
        if backups {
            let _ = std::fs::create_dir_all(&dir);
        }
        let mut keep_backups = Vec::new();
        let (files, active) = self.build_pane_files(backups, &mut keep_backups);
        let other = self.with_other_pane(|a| {
            let r = a.build_pane_files(backups, &mut keep_backups);
            a.restore_after_session_build();
            r
        });
        let (sub_files, sub_active) = other.unwrap_or_default();
        // Remove stale backup files.
        if backups {
            if let Ok(rd) = std::fs::read_dir(&dir) {
                for e in rd.flatten() {
                    if !keep_backups.contains(&e.path()) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        if self.active_pane == 0 {
            Session { files, active, sub_files, sub_active, active_view: 0 }
        } else {
            Session { files: sub_files, active: sub_active, sub_files: files, sub_active: active, active_view: 1 }
        }
    }

    fn build_pane_files(&mut self, backups: bool, keep_backups: &mut Vec<PathBuf>) -> (Vec<SessionFile>, usize) {
        self.save_view_state();
        let dir = config::backup_dir();
        let cur = self.cur;
        let mut files = Vec::new();
        for i in 0..self.docs.len() {
            let dirty = self.is_dirty(i);
            let d = &self.docs[i];
            if d.path.is_none() && !dirty && !backups {
                continue;
            }
            let mut backup = None;
            if let Some(h) = d.hex.clone().filter(|_| backups && (dirty || d.path.is_none())) {
                // A document in the hex editor: snapshot its bytes.
                let h = h.borrow();
                let gen = h.generation | 1 << 63;
                let file = dir.join(format!("{}@{}.txt", sanitize(&d.display_name()), d.id));
                let fresh = d.snapshot_gen == Some(gen) && file.exists();
                if fresh || std::fs::write(&file, &h.bytes).is_ok() {
                    drop(h);
                    self.docs[i].snapshot_gen = Some(gen);
                    keep_backups.push(file.clone());
                    backup = Some(file.to_string_lossy().to_string());
                }
            } else if backups && (dirty || (d.path.is_none())) {
                // Snapshot the text of the doc (written straight from
                // Scintilla's buffer, and only when it changed since the
                // last snapshot: rewriting an unchanged 500 MB document
                // every 30 s would stall typing and wear the disk).
                self.sci.send(SCI_SETDOCPOINTER, 0, self.docs[i].sci_doc);
                let gen = doc_generation(self.docs[i].sci_doc);
                let d = &self.docs[i];
                if d.path.is_some() || self.sci.length() > 0 || dirty {
                    let file = dir.join(format!("{}@{}.txt", sanitize(&d.display_name()), d.id));
                    let fresh = d.snapshot_gen == Some(gen) && file.exists();
                    let ok = fresh || std::fs::write(&file, self.sci.range_bytes(0, self.sci.length())).is_ok();
                    if ok {
                        self.docs[i].snapshot_gen = Some(gen);
                        keep_backups.push(file.clone());
                        backup = Some(file.to_string_lossy().to_string());
                    }
                } else if d.path.is_none() {
                    continue;
                }
            }
            let d = &self.docs[i];
            let bookmarks = self.bookmarked_lines_of(i);
            files.push(SessionFile {
                path: d.path.as_ref().map(|p| p.to_string_lossy().to_string()),
                untitled_name: if d.path.is_none() { Some(d.untitled.clone()) } else { None },
                backup,
                lang: d.lang.clone(),
                udl: d.udl.clone(),
                encoding: d.encoding.id(),
                eol: Some(d.eol),
                first_visible_line: d.state.first_line,
                caret: d.state.caret,
                anchor: d.state.anchor,
                bookmarks,
                read_only: d.read_only,
                pinned: d.pinned,
                tab_color: d.tab_color,
                hex: d.hex.is_some(),
            });
        }
        // Restore shown document.
        self.sci.send(SCI_SETDOCPOINTER, 0, self.docs[cur].sci_doc);
        let active = files.len().saturating_sub(1).min(self.cur);
        (files, active)
    }

    fn bookmarked_lines_of(&self, idx: usize) -> Vec<usize> {
        let shown = self.sci.call(SCI_GETDOCPOINTER);
        if shown != self.docs[idx].sci_doc {
            self.sci.send(SCI_SETDOCPOINTER, 0, self.docs[idx].sci_doc);
        }
        let mut out = Vec::new();
        let mut line = 0isize;
        loop {
            let l = self.sci.send(SCI_MARKERNEXT, line as usize, 1 << MARK_BOOKMARK);
            if l < 0 {
                break;
            }
            out.push(l as usize);
            line = l + 1;
        }
        if shown != self.docs[idx].sci_doc {
            self.sci.send(SCI_SETDOCPOINTER, 0, shown);
        }
        out
    }

    pub fn periodic_backup(&mut self) {
        if !(self.settings.remember_session && self.settings.backup_unsaved) {
            return;
        }
        // Avoid disturbing the user while they have a selection drag etc.
        let session = self.build_session(true);
        let _ = session.save();
        self.restore_after_session_build();
    }

    fn restore_after_session_build(&mut self) {
        // build_session swaps doc pointers; re-apply current doc state.
        let st = self.docs[self.cur].state;
        self.apply_doc_settings();
        self.sci.set_sel(st.anchor, st.caret);
        self.sci.send(SCI_SETFIRSTVISIBLELINE, st.first_line, 0);
    }

    pub fn save_settings(&mut self) {
        let f = self.window.frame();
        self.settings.window_frame = Some([f.origin.x, f.origin.y, f.size.width, f.size.height]);
        if let Some(fp) = &self.find {
            fp.store_into(&mut self.settings);
        }
        let _ = self.settings.save();
    }

    /// applicationShouldTerminate: true to quit.
    pub fn quit_requested(&mut self) -> bool {
        let keep_session = self.settings.remember_session;
        let snapshot = keep_session && self.settings.backup_unsaved;
        if !self.confirm_workspaces_at_quit() {
            return false;
        }
        if !snapshot {
            if !self.ask_save_dirty(false) {
                return false;
            }
            if self.with_other_pane(|a| a.ask_save_dirty(true)) == Some(false) {
                return false;
            }
        }
        if keep_session {
            let session = self.build_session(snapshot);
            let _ = session.save();
        } else {
            let _ = Session::default().save();
        }
        self.save_settings();
        true
    }

    /// Ask to save each dirty document of the active view; false if the
    /// user cancelled. `skip_clones`: documents also open in the other view
    /// were already asked about.
    fn ask_save_dirty(&mut self, skip_clones: bool) -> bool {
        for i in 0..self.docs.len() {
            if self.is_dirty(i) && !(skip_clones && self.has_clone_in_other(i)) {
                self.switch_to(i);
                match dialogs::ask_save(self.mtm, &self.docs[i].full_name()) {
                    Some(true) => {
                        if !self.save_doc(i) {
                            return false;
                        }
                    }
                    Some(false) => {}
                    None => return false,
                }
            }
        }
        true
    }

    /// Detect files modified/deleted by other programs (Notepad++
    /// "File Status Auto-Detection").
    pub fn check_file_changes(&mut self) {
        if !self.settings.check_file_changes {
            return;
        }
        self.check_file_changes_pane();
        self.with_other_pane(|a| a.check_file_changes_pane());
        self.refresh_chrome();
    }

    fn check_file_changes_pane(&mut self) {
        for i in 0..self.docs.len() {
            let Some(path) = self.docs[i].path.clone() else { continue };
            match std::fs::metadata(&path).and_then(|m| m.modified()) {
                Ok(mtime) => {
                    if self.docs[i].mtime.map(|t| t != mtime).unwrap_or(false) {
                        self.docs[i].mtime = Some(mtime);
                        self.switch_to(i);
                        let msg = if self.is_dirty(i) {
                            format!("{}\n\nThis file has been modified by another program.\nDo you want to reload it and lose the changes made in {APP_NAME}?", path.display())
                        } else {
                            format!("{}\n\nThis file has been modified by another program.\nDo you want to reload it?", path.display())
                        };
                        if dialogs::alert(self.mtm, "Reload", &msg, &["Reload", "No"], true) == 0 {
                            self.reload_current(false, None);
                        }
                    }
                }
                Err(_) => {
                    if !self.docs[i].missing_reported {
                        self.docs[i].missing_reported = true;
                        self.switch_to(i);
                        let r = dialogs::alert(
                            self.mtm,
                            "Keep non existing file",
                            &format!("The file \"{}\" doesn't exist anymore.\nKeep this file in editor?", path.display()),
                            &["Keep", "Close"],
                            true,
                        );
                        if r == 0 {
                            self.docs[i].force_dirty = true;
                        } else {
                            self.close_doc_silently(i);
                            self.refresh_chrome();
                            return;
                        }
                    }
                }
            }
        }
        self.refresh_chrome();
    }

    // ------------------------------------------------------------------
    // Dynamic menus and validation
    // ------------------------------------------------------------------

    pub fn update_dynamic_menu(&mut self, menu: &NSMenu) {
        let mtm = self.mtm;
        if std::ptr::eq(menu, &*self.menus.recent) {
            menu.removeAllItems();
            for (i, p) in self.settings.recent_files.iter().enumerate() {
                let title = format!("{}: {}", i + 1, p);
                menu.addItem(&menu::make_item(mtm, &title, cmd::RECENT_BASE + i as isize, "", Default::default()));
            }
            if !self.settings.recent_files.is_empty() {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            menu.addItem(&menu::make_item(mtm, "Open All Recent Files", cmd::FILE_OPEN_ALL_RECENT, "", Default::default()));
            menu.addItem(&menu::make_item(mtm, "Empty Recent Files List", cmd::FILE_CLEAR_RECENT, "", Default::default()));
        } else if std::ptr::eq(menu, &*self.menus.macros) {
            self.fill_macro_menu(menu);
        } else if std::ptr::eq(menu, &*self.menus.udl) {
            self.fill_udl_menu(menu);
        } else if std::ptr::eq(menu, &*self.menus.window) {
            // Keep the 7 static items (Minimize, Zoom, —, Sort By, Windows…,
            // Recent Window, —); the document list follows them.
            const STATIC: isize = 7;
            while menu.numberOfItems() > STATIC {
                menu.removeItemAtIndex(STATIC);
            }
            for (i, d) in self.docs.iter().enumerate() {
                let key = if i < 9 { (i + 1).to_string() } else { String::new() };
                let item = menu::make_item(mtm, &d.full_name(), cmd::TAB_BASE + i as isize, &key, menu::Mods(menu::CMD));
                if i == self.cur {
                    item.setState(1);
                }
                menu.addItem(&item);
            }
        }
        crate::localization::refresh_menu(menu);
        // Rebuilt items get their Shortcut Mapper overrides back.
        crate::shortcuts::apply_to_menu(menu, &self.settings.shortcuts);
    }

    pub fn validate_menu_item(&mut self, item: &NSMenuItem) -> bool {
        use cmd::*;
        let tag = item.tag();
        let hex = self.docs[self.cur].hex.as_ref().map(|h| h.borrow().insert_mode);
        if tag == VIEW_HEX {
            item.setState(hex.is_some() as isize);
            return true;
        }
        if tag == HEX_INSERT_MODE {
            item.setState((hex == Some(true)) as isize);
            return hex.is_some();
        }
        if hex.is_some() && crate::hexcmd::hex_refuses(tag) {
            return false;
        }
        let st = &self.settings;
        let d = &self.docs[self.cur];
        let check = |b: bool| item.setState(if b { 1 } else { 0 });
        match tag {
            VIEW_WRAP => check(st.word_wrap),
            VIEW_SHOW_WS => check(st.show_whitespace),
            VIEW_SHOW_EOL => check(st.show_eol),
            VIEW_SHOW_ALL => check(st.show_whitespace && st.show_eol),
            VIEW_INDENT_GUIDE => check(st.show_indent_guides),
            VIEW_LINE_NUMBERS => check(st.show_line_numbers),
            VIEW_BOOKMARK_MARGIN => check(st.show_bookmark_margin),
            VIEW_FOLD_MARGIN => check(st.show_fold_margin),
            VIEW_CHANGE_HISTORY => check(st.show_change_history),
            VIEW_CURRENT_LINE => check(st.highlight_current_line),
            VIEW_SMART_HIGHLIGHT => check(st.smart_highlight),
            VIEW_STATUS_BAR => check(st.show_status_bar),
            VIEW_TAB_BAR => check(st.show_tab_bar),
            VIEW_ALWAYS_ON_TOP => check(self.always_on_top),
            SEARCH_TOGGLE_RESULTS => check(self.results_visible),
            EDIT_SET_READONLY => check(d.read_only),
            EDIT_EOL_CRLF => check(d.eol == Eol::CrLf),
            EDIT_EOL_LF => check(d.eol == Eol::Lf),
            EDIT_EOL_CR => check(d.eol == Eol::Cr),
            ENC_ANSI => check(d.encoding == TextEncoding::Legacy(encoding_rs::WINDOWS_1252)),
            ENC_UTF8 => check(d.encoding == TextEncoding::Utf8),
            ENC_UTF8_BOM => check(d.encoding == TextEncoding::Utf8Bom),
            ENC_UTF16BE => check(d.encoding == TextEncoding::Utf16BeBom),
            ENC_UTF16LE => check(d.encoding == TextEncoding::Utf16LeBom),
            LANG_NONE => check(d.lang == "normal"),
            MACRO_START => return !MACRO.with(|m| m.borrow().recording),
            MACRO_STOP => return MACRO.with(|m| m.borrow().recording),
            MACRO_PLAY | MACRO_RUN_MULTI => {
                return MACRO.with(|m| {
                    let m = m.borrow();
                    !m.recording && !m.steps.is_empty()
                })
            }
            FILE_RELOAD | FILE_RENAME | FILE_REVEAL_IN_FINDER | FILE_DELETE | FILE_OPEN_FOLDER_TERMINAL => return d.path.is_some(),
            FILE_RESTORE_CLOSED => return !self.closed.is_empty(),
            _ if (LANG_BASE..LANG_BASE + 1000).contains(&tag) => {
                let langs = langs::menu_langs();
                check(d.udl.is_none() && langs.get((tag - LANG_BASE) as usize).map(|l| l.name == d.lang).unwrap_or(false));
            }
            VIEW_SHOW_NPC => check(st.show_npc),
            VIEW_SHOW_CC => check(st.show_cc_unicode_eol),
            VIEW_WRAP_SYMBOL => check(st.show_wrap_symbol),
            VIEW_ZOOM_SYNC => check(st.zoom_sync),
            VIEW_SYNC_V => check(self.sync_v),
            VIEW_SYNC_H => check(self.sync_h),
            VIEW_POSTIT => check(self.postit.is_some()),
            VIEW_DISTRACTION_FREE => check(self.distraction_free),
            VIEW_MONITOR => {
                check(d.monitoring);
                return d.path.is_some();
            }
            VIEW_TAB_PIN => check(d.pinned),
            _ if (VIEW_TAB_COLOR_BASE..=VIEW_TAB_COLOR_BASE + 5).contains(&tag) => check(d.tab_color.unwrap_or(0) as isize == tag - VIEW_TAB_COLOR_BASE),
            VIEW_RTL => check(self.sci.call(SCI_GETBIDIRECTIONAL) == SC_BIDIRECTIONAL_R2L as isize),
            VIEW_LTR => check(self.sci.call(SCI_GETBIDIRECTIONAL) != SC_BIDIRECTIONAL_R2L as isize),
            _ if (VIEW_PANEL_BASE..VIEW_PANEL_BASE + crate::panels::PANEL_IDS.len() as isize).contains(&tag) => {
                check(self.panel_open(crate::panels::PANEL_IDS[(tag - VIEW_PANEL_BASE) as usize]));
            }
            EDIT_CHAR_PANEL => check(self.panel_open(crate::panels::CHARPANEL)),
            EDIT_CLIPBOARD_HISTORY => check(self.panel_open(crate::panels::CLIPBOARD)),
            SEARCH_INCREMENTAL => check(self.incsearch_visible()),
            EDIT_SYSTEM_READONLY => {
                let ro = d.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.permissions().readonly()).unwrap_or(false);
                check(ro);
                return d.path.is_some();
            }
            VIEW_FOCUS_OTHER => return self.is_split(),
            WINDOW_RECENT => return self.mru.len() > 1,
            MACRO_SAVE => {
                return MACRO.with(|m| {
                    let m = m.borrow();
                    !m.recording && !m.steps.is_empty()
                })
            }
            FILE_OPEN_DEFAULT_VIEWER | FILE_CONTAINING_FOLDER_AS_WS => return d.path.is_some(),
            _ if (VIEW_IN_BROWSER_BASE..VIEW_IN_BROWSER_BASE + 4).contains(&tag) => return d.path.is_some(),
            _ if (THEME_BASE..THEME_BASE + 1000).contains(&tag) => {
                let name = if tag == THEME_BASE { "Default" } else { crate::styles::theme_names().get((tag - THEME_BASE - 1) as usize).copied().unwrap_or("") };
                check(name == self.settings.theme);
            }
            _ if (CHARSET_BASE..CHARSET_BASE + 1000).contains(&tag) => {
                let e = menu::charset_by_index((tag - CHARSET_BASE) as usize);
                check(e.map(|e| d.encoding == TextEncoding::Legacy(e)).unwrap_or(false));
            }
            _ => {}
        }
        true
    }

    // ------------------------------------------------------------------
    // Helpers used by commands
    // ------------------------------------------------------------------

    pub fn copy_to_clipboard(&self, text: &str) {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        unsafe {
            pb.setString_forType(&NSString::from_str(text), NSPasteboardTypeString);
        }
    }

    pub fn reveal_in_finder(&self, path: &Path) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
    }

    pub fn open_url(&self, url: &str) {
        if let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) {
            NSWorkspace::sharedWorkspace().openURL(&u);
        }
    }

    pub fn set_always_on_top(&mut self, on: bool) {
        self.always_on_top = on;
        // NSFloatingWindowLevel = 3, NSNormalWindowLevel = 0
        self.window.setLevel(if on { 3 } else { 0 });
    }

    pub fn delegate_obj(&self) -> Option<Retained<AnyObject>> {
        DELEGATE.with(|d| d.get().map(|d| Retained::into_super(Retained::into_super(d.clone()))))
    }
}

fn sanitize(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || c == '.' || c == '-' || c == '_' || c == ' ' { c } else { '_' }).collect()
}

/// Apply a theme's styles for `lang` to a Scintilla view.
pub fn apply_theme_to(s: &Sci, theme: &Theme, st: &Settings, lang: &str) {
    // Style Configurator overrides (Settings::style_overrides) are merged
    // over the theme's own values.
    use crate::style_config::{global_key, lexer_key, merged};
    let ovs = crate::style_config::overrides_for(st, theme);
    let ov = |key: String| ovs.and_then(|m| m.get(&key));
    let def = theme.global("Default Style").map(|d| merged(d, ov(global_key(&d.name))));
    let fg = def.as_ref().and_then(|d| d.fg).unwrap_or(0x000000);
    let bg = def.as_ref().and_then(|d| d.bg).unwrap_or(0xFFFFFF);
    let def_fs = theme.global("Default Style").and_then(|d| ov(global_key(&d.name))).and_then(|o| o.font_style).unwrap_or(0);
    s.style_set_font(STYLE_DEFAULT as usize, &st.font_name);
    s.send(SCI_STYLESETSIZE, STYLE_DEFAULT as usize, st.font_size as isize);
    s.style_fore(STYLE_DEFAULT as usize, rgb_to_sci(fg));
    s.style_back(STYLE_DEFAULT as usize, rgb_to_sci(bg));
    s.send(SCI_STYLESETBOLD, STYLE_DEFAULT as usize, (def_fs & FONT_BOLD != 0) as isize);
    s.send(SCI_STYLESETITALIC, STYLE_DEFAULT as usize, (def_fs & FONT_ITALIC != 0) as isize);
    s.send(SCI_STYLESETUNDERLINE, STYLE_DEFAULT as usize, (def_fs & FONT_UNDERLINE != 0) as isize);
    s.call(SCI_STYLECLEARALL);

    let apply = |sty: &crate::styles::Style, key: String| {
        let id = sty.style_id;
        if !(0..=255).contains(&id) {
            return;
        }
        let id = id as usize;
        let o = ov(key);
        let sty = &merged(sty, o);
        if let Some(c) = sty.fg {
            s.style_fore(id, rgb_to_sci(c));
        }
        if let Some(c) = sty.bg {
            s.style_back(id, rgb_to_sci(c));
        }
        if let Some(fs) = sty.font_style {
            s.send(SCI_STYLESETBOLD, id, (fs & FONT_BOLD != 0) as isize);
            s.send(SCI_STYLESETITALIC, id, (fs & FONT_ITALIC != 0) as isize);
            s.send(SCI_STYLESETUNDERLINE, id, (fs & FONT_UNDERLINE != 0) as isize);
        }
        if let Some(sz) = sty.font_size {
            // Theme sizes are relative to Notepad++'s 10pt default.
            let delta = sz as isize - 10;
            s.send(SCI_STYLESETSIZE, id, (st.font_size as isize + delta).max(6));
        }
        if let Some(o) = o {
            if let Some(f) = o.font_name.as_deref().filter(|f| !f.is_empty()) {
                s.style_set_font(id, f);
            }
            if let Some(sz) = o.font_size {
                s.send(SCI_STYLESETSIZE, id, (sz as isize).max(4));
            }
        }
    };

    if let Some(styles) = theme.lexers.get(lang) {
        for sty in styles {
            apply(sty, lexer_key(lang, sty.style_id));
        }
    }
    // Global special styles.
    for name in ["Line number margin", "Brace highlight style", "Bad brace colour", "Indent guideline style"] {
        if let Some(g) = theme.global(name) {
            apply(g, global_key(&g.name));
        }
    }
    s.style_back(STYLE_DEFAULT as usize, rgb_to_sci(bg));

    let g = |name: &str| theme.global(name).map(|x| merged(x, ov(global_key(&x.name))));
    if let Some(c) = g("Current line background colour").and_then(|x| x.bg) {
        s.set_element_colour(SC_ELEMENT_CARET_LINE_BACK, rgb_to_sci(c), 0xFF);
    }
    if let Some(sel) = g("Selected text colour") {
        if let Some(c) = sel.bg {
            s.set_element_colour(SC_ELEMENT_SELECTION_BACK, rgb_to_sci(c), 0xFF);
            s.set_element_colour(SC_ELEMENT_SELECTION_INACTIVE_BACK, rgb_to_sci(c), 0xA0);
        }
    }
    if let Some(c) = g("Multi-selected text color").and_then(|x| x.bg) {
        s.set_element_colour(SC_ELEMENT_SELECTION_ADDITIONAL_BACK, rgb_to_sci(c), 0xFF);
    }
    if let Some(c) = g("Caret colour").and_then(|x| x.fg) {
        s.set_element_colour(SC_ELEMENT_CARET, rgb_to_sci(c), 0xFF);
    }
    if let Some(c) = g("Multi-edit carets color").and_then(|x| x.fg) {
        s.set_element_colour(SC_ELEMENT_CARET_ADDITIONAL, rgb_to_sci(c), 0xFF);
    }
    if let Some(c) = g("Edge colour").and_then(|x| x.fg) {
        s.send(SCI_SETEDGECOLOUR, rgb_to_sci(c) as usize, 0);
    }
    if let Some(c) = g("White space symbol").and_then(|x| x.fg) {
        s.set_element_colour(SC_ELEMENT_WHITE_SPACE, rgb_to_sci(c), 0xFF);
    }
    if let Some(fm) = g("Fold margin") {
        let fold_bg = fm.bg.unwrap_or(0xE9E9E9);
        s.send(SCI_SETFOLDMARGINCOLOUR, 1, rgb_to_sci(fold_bg));
        s.send(SCI_SETFOLDMARGINHICOLOUR, 1, rgb_to_sci(fm.fg.unwrap_or(fold_bg)));
    }
    if let Some(c) = g("Bookmark margin").and_then(|x| x.bg) {
        s.send(SCI_SETMARGINBACKN, MARGIN_BOOKMARK, rgb_to_sci(c));
    }
    if let Some(c) = g("Change History margin").and_then(|x| x.bg) {
        s.send(SCI_SETMARGINBACKN, MARGIN_HISTORY, rgb_to_sci(c));
    }
    if let Some(f) = g("Fold") {
        let fore = f.bg.unwrap_or(0xF3F3F3);
        let back = f.fg.unwrap_or(0x808080);
        let active = g("Fold active").and_then(|x| x.fg).unwrap_or(0xFF0000);
        for m in SC_MARKNUM_FOLDEREND..=SC_MARKNUM_FOLDEROPEN {
            s.send(SCI_MARKERSETFORE, m as usize, rgb_to_sci(fore));
            s.send(SCI_MARKERSETBACK, m as usize, rgb_to_sci(back));
            s.send(SCI_MARKERSETBACKSELECTED, m as usize, rgb_to_sci(active));
        }
    }
    for (name, marker) in [
        ("Change History modified", SC_MARKNUM_HISTORY_MODIFIED),
        ("Change History revert modified", SC_MARKNUM_HISTORY_REVERTED_TO_MODIFIED),
        ("Change History revert origin", SC_MARKNUM_HISTORY_REVERTED_TO_ORIGIN),
        ("Change History saved", SC_MARKNUM_HISTORY_SAVED),
    ] {
        if let Some(st) = g(name) {
            if let Some(c) = st.fg {
                s.send(SCI_MARKERSETFORE, marker as usize, rgb_to_sci(c));
            }
            if let Some(c) = st.bg {
                s.send(SCI_MARKERSETBACK, marker as usize, rgb_to_sci(c));
            }
        }
    }
    let indic = |name: &str, ind: usize| {
        if let Some(c) = g(name).and_then(|x| x.bg) {
            s.send(SCI_INDICSETFORE, ind, rgb_to_sci(c));
        }
    };
    indic("Smart Highlighting", INDIC_SMART);
    indic("Find Mark Style", INDIC_FOUND);
    for n in 1..=5 {
        indic(&format!("Mark Style {n}"), indic_mark_style(n));
    }
}

/// ScintillaEditView::init: per-view Scintilla options (both editor views).
fn init_editor_view(s: &Sci) {
    s.send(SCI_SETCODEPAGE, SC_CP_UTF8 as usize, 0);
    // Text insertions and deletions only: they count document generations
    // (on_sci_notification) so unchanged snapshots aren't rewritten.
    s.send(SCI_SETMODEVENTMASK, (SC_MOD_INSERTTEXT | SC_MOD_DELETETEXT) as usize, 0);
    // Style what is shown a slice at a time in idle time instead of
    // blocking on lexing everything above it (end of a large JSON file).
    s.send(SCI_SETIDLESTYLING, SC_IDLESTYLING_TOVISIBLE as usize, 0);
    s.send(SCI_SETMULTIPLESELECTION, 1, 0);
    s.send(SCI_SETADDITIONALSELECTIONTYPING, 1, 0);
    s.send(SCI_SETMULTIPASTE, SC_MULTIPASTE_EACH as usize, 0);
    s.send(SCI_SETVIRTUALSPACEOPTIONS, SCVS_RECTANGULARSELECTION as usize, 0);
    s.send(SCI_SETMOUSESELECTIONRECTANGULARSWITCH, 1, 0);
    s.send(SCI_SETSCROLLWIDTHTRACKING, 1, 0);
    s.send(SCI_SETSCROLLWIDTH, 1, 0);
    s.send(SCI_SETENDATLASTLINE, 1, 0);
    s.send(SCI_SETCARETWIDTH, 2, 0);
    s.send(SCI_SETCARETLINEVISIBLEALWAYS, 1, 0);
    s.send(SCI_SETWRAPVISUALFLAGS, SC_WRAPVISUALFLAG_END as usize, 0);
    s.send(SCI_SETWRAPINDENTMODE, SC_WRAPINDENT_SAME as usize, 0);
    s.send(SCI_SETAUTOMATICFOLD, (SC_AUTOMATICFOLD_SHOW | SC_AUTOMATICFOLD_CHANGE) as usize, 0);
    s.send(SCI_SETFOLDFLAGS, SC_FOLDFLAG_LINEAFTER_CONTRACTED as usize, 0);
    s.send(SCI_AUTOCSETIGNORECASE, 1, 0);
    s.send(SCI_AUTOCSETMAXHEIGHT, 10, 0);
    s.send(SCI_SETMARGINS, 4, 0);
    // The editor popup comes from contextMenu.xml (context_menu.rs).
    s.send(SCI_USEPOPUP, SC_POPUP_NEVER as usize, 0);

    // Margins
    s.send(SCI_SETMARGINTYPEN, MARGIN_LINENUM, SC_MARGIN_NUMBER as isize);
    s.send(SCI_SETMARGINTYPEN, MARGIN_BOOKMARK, SC_MARGIN_SYMBOL as isize);
    s.send(SCI_SETMARGINMASKN, MARGIN_BOOKMARK, (1 << MARK_BOOKMARK) | (1 << crate::extras::MARK_HIDDEN));
    s.send(SCI_SETMARGINSENSITIVEN, MARGIN_BOOKMARK, 1);
    s.send(SCI_SETMARGINTYPEN, MARGIN_HISTORY, SC_MARGIN_SYMBOL as isize);
    let hist_mask = (1 << SC_MARKNUM_HISTORY_REVERTED_TO_ORIGIN)
        | (1 << SC_MARKNUM_HISTORY_SAVED)
        | (1 << SC_MARKNUM_HISTORY_MODIFIED)
        | (1 << SC_MARKNUM_HISTORY_REVERTED_TO_MODIFIED);
    s.send(SCI_SETMARGINMASKN, MARGIN_HISTORY, hist_mask);
    s.send(SCI_SETMARGINTYPEN, MARGIN_FOLD, SC_MARGIN_SYMBOL as isize);
    s.send(SCI_SETMARGINMASKN, MARGIN_FOLD, SC_MASK_FOLDERS as isize);
    s.send(SCI_SETMARGINSENSITIVEN, MARGIN_FOLD, 1);
    s.send(SCI_SETMARGINSENSITIVEN, MARGIN_LINENUM, 0);

    // Bookmark marker
    s.send(SCI_MARKERDEFINE, MARK_BOOKMARK, SC_MARK_BOOKMARK as isize);
    // View ▸ Hide Lines: an arrow under which lines are hidden; click shows them.
    s.send(SCI_MARKERDEFINE, crate::extras::MARK_HIDDEN, SC_MARK_ARROWDOWN as isize);
    s.send(SCI_MARKERSETFORE, crate::extras::MARK_HIDDEN, rgb_to_sci(0x000000));
    s.send(SCI_MARKERSETBACK, crate::extras::MARK_HIDDEN, rgb_to_sci(0x6A9FD6));
    s.send(SCI_MARKERSETFORE, MARK_BOOKMARK, rgb_to_sci(0x1E5AA8));
    s.send(SCI_MARKERSETBACK, MARK_BOOKMARK, rgb_to_sci(0x4A90E2));

    // Folder markers: "box tree" style (Notepad++ default).
    let fold_markers = [
        (SC_MARKNUM_FOLDEROPEN, SC_MARK_BOXMINUS),
        (SC_MARKNUM_FOLDER, SC_MARK_BOXPLUS),
        (SC_MARKNUM_FOLDERSUB, SC_MARK_VLINE),
        (SC_MARKNUM_FOLDERTAIL, SC_MARK_LCORNER),
        (SC_MARKNUM_FOLDEREND, SC_MARK_BOXPLUSCONNECTED),
        (SC_MARKNUM_FOLDEROPENMID, SC_MARK_BOXMINUSCONNECTED),
        (SC_MARKNUM_FOLDERMIDTAIL, SC_MARK_TCORNER),
    ];
    for (m, sym) in fold_markers {
        s.send(SCI_MARKERDEFINE, m as usize, sym as isize);
    }
    s.send(SCI_MARKERENABLEHIGHLIGHT, 1, 0);

    // Indicators
    for (ind, style) in [
        (INDIC_FOUND, INDIC_ROUNDBOX),
        (INDIC_SMART, INDIC_ROUNDBOX),
        (indic_mark_style(1), INDIC_ROUNDBOX),
        (indic_mark_style(2), INDIC_ROUNDBOX),
        (indic_mark_style(3), INDIC_ROUNDBOX),
        (indic_mark_style(4), INDIC_ROUNDBOX),
        (indic_mark_style(5), INDIC_ROUNDBOX),
    ] {
        s.send(SCI_INDICSETSTYLE, ind, style as isize);
        s.send(SCI_INDICSETALPHA, ind, 100);
        s.send(SCI_INDICSETOUTLINEALPHA, ind, 150);
        s.send(SCI_INDICSETUNDER, ind, 1);
    }
}
