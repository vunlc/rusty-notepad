//! Objective-C classes defined in Rust: the application/window/menu
//! delegate, the Scintilla notification delegate and the document tab bar
//! (the macOS counterpart of Notepad++'s `DocTabView`/`TabBar`).

use crate::app::{self, with_app};
use crate::cmd;
use crate::sci::SCNotification;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSBezierPath, NSColor, NSDragOperation, NSDraggingInfo,
    NSEvent, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSMenu, NSMenuDelegate, NSMenuItem,
    NSPasteboardTypeFileURL, NSResponder, NSStringDrawing, NSView, NSWindowDelegate,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedStringKey, NSDictionary, NSNotification, NSObject, NSObjectProtocol, NSPoint,
    NSRect, NSSize, NSString, NSURL,
};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// Application delegate: also the target of every menu item and button.
// ---------------------------------------------------------------------------

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNAppDelegate"]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            app::launch(self.mtm(), self);
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            match with_app(|a| a.quit_requested()) {
                Some(true) | None => NSApplicationTerminateReply::TerminateNow,
                Some(false) => NSApplicationTerminateReply::TerminateCancel,
            }
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn terminate_after_last_window(&self, _sender: &NSApplication) -> bool {
            true
        }

        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _application: &NSApplication, urls: &NSArray<NSURL>) {
            let paths: Vec<PathBuf> = urls.iter().filter_map(|u| u.path().map(|p| PathBuf::from(p.to_string()))).collect();
            if !with_app(|a| a.open_paths(&paths)).is_some() {
                // Not launched yet: remember them for launch.
                app::PENDING_OPEN.with(|p| p.borrow_mut().extend(paths));
            }
        }

        #[unsafe(method(applicationDidBecomeActive:))]
        fn did_become_active(&self, _n: &NSNotification) {
            with_app(|a| a.check_file_changes());
        }
    }

    unsafe impl NSWindowDelegate for AppDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &AnyObject) -> bool {
            // Closing the (single) main window quits, like Notepad++.
            NSApplication::sharedApplication(self.mtm()).terminate(None);
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _n: &NSNotification) {
            with_app(|a| a.layout());
        }
    }

    unsafe impl NSMenuDelegate for AppDelegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            with_app(|a| a.update_dynamic_menu(menu));
        }
    }

    impl AppDelegate {
        /// Single action for every menu item / button: the sender's tag is
        /// the command id (see cmd.rs).
        #[unsafe(method(command:))]
        fn command(&self, sender: &AnyObject) {
            let tag: isize = unsafe { msg_send![sender, tag] };
            app::dispatch(tag);
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            with_app(|a| a.validate_menu_item(item)).unwrap_or(true)
        }

        /// Radio buttons in the Find panel group by sharing this action.
        #[unsafe(method(radioChanged:))]
        fn radio_changed(&self, _sender: &AnyObject) {}

        #[unsafe(method(backupTimer:))]
        fn backup_timer(&self, _timer: &AnyObject) {
            with_app(|a| a.periodic_backup());
        }

        #[unsafe(method(panelTimer:))]
        fn panel_timer(&self, _timer: &AnyObject) {
            with_app(|a| a.panels_tick());
        }

        /// Pop-up buttons: the chosen item's tag is the command.
        #[unsafe(method(popupCommand:))]
        fn popup_command(&self, sender: &objc2_app_kit::NSPopUpButton) {
            if let Some(item) = sender.selectedItem() {
                app::dispatch(item.tag());
            }
        }
    }
);

impl AppDelegate {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}


// ---------------------------------------------------------------------------
// Scintilla notification delegate (one per Scintilla view).
// ---------------------------------------------------------------------------

pub struct SciDelegateIvars {
    pub which: Cell<u8>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNSciDelegate"]
    #[ivars = SciDelegateIvars]
    pub struct SciDelegate;

    unsafe impl NSObjectProtocol for SciDelegate {}

    impl SciDelegate {
        #[unsafe(method(notification:))]
        fn notification(&self, scn: *mut std::ffi::c_void) {
            if scn.is_null() {
                return;
            }
            let n = unsafe { &*(scn as *const SCNotification) };
            app::on_sci_notification(self.ivars().which.get(), n);
        }
    }
);

impl SciDelegate {
    pub fn new(mtm: MainThreadMarker, which: u8) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(SciDelegateIvars { which: Cell::new(which) });
        unsafe { msg_send![super(this), init] }
    }
}

// ---------------------------------------------------------------------------
// Tab bar
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct TabInfo {
    pub title: String,
    pub dirty: bool,
    pub read_only: bool,
    pub pinned: bool,
    /// Tab colour 1..5 (View ▸ Tab ▸ Apply Color).
    pub color: Option<u8>,
}

#[derive(Default)]
pub struct TabState {
    pub tabs: Vec<TabInfo>,
    pub active: usize,
    /// (x, width) of each tab in view coordinates, from the last draw.
    pub rects: Vec<(f64, f64)>,
    pub drag_from: Option<usize>,
    pub press_close: Option<usize>,
    pub scroll: f64,
}

pub struct TabBarIvars {
    /// Which editor pane (0 = main view, 1 = second view) the bar belongs to.
    pub pane: Cell<u8>,
    pub focused: Cell<bool>,
    pub state: RefCell<TabState>,
}

const TAB_MIN_W: f64 = 70.0;
const TAB_MAX_W: f64 = 230.0;
const CLOSE_W: f64 = 18.0;
const ICON_W: f64 = 16.0;

define_class!(
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNTabBarView"]
    #[ivars = TabBarIvars]
    pub struct TabBarView;

    unsafe impl NSObjectProtocol for TabBarView {}

    impl TabBarView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            draw_tabs(self);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let p = self.local_point(event);
            let hit = self.hit_test(p.x);
            let pane = self.ivars().pane.get();
            match hit {
                Some((i, true)) => self.ivars().state.borrow_mut().press_close = Some(i),
                Some((i, false)) => {
                    {
                        let mut t = self.ivars().state.borrow_mut();
                        t.drag_from = Some(i);
                        t.press_close = None;
                    }
                    with_app(|a| {
                        a.activate_pane(pane);
                        a.switch_to(i);
                    });
                }
                None => {
                    with_app(|a| a.activate_pane(pane));
                    if event.clickCount() >= 2 {
                        app::dispatch(cmd::FILE_NEW);
                    }
                }
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let p = self.local_point(event);
            let from = self.ivars().state.borrow().drag_from;
            if let Some(from) = from {
                if let Some((to, _)) = self.hit_test(p.x) {
                    if to != from {
                        with_app(|a| a.move_tab(from, to));
                        self.ivars().state.borrow_mut().drag_from = Some(to);
                    }
                }
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let p = self.local_point(event);
            let (dragged, pressed) = {
                let mut t = self.ivars().state.borrow_mut();
                (t.drag_from.take(), t.press_close.take())
            };
            if let (Some(i), Some((j, true))) = (pressed, self.hit_test(p.x)) {
                if i == j {
                    with_app(|a| a.close_doc_at(i));
                }
            } else if let Some(i) = dragged {
                // Dropped outside the bar: onto the other view moves the tab.
                let b = self.bounds();
                if p.y < 0.0 || p.y > b.size.height || p.x < 0.0 || p.x > b.size.width {
                    let wp = event.locationInWindow();
                    with_app(|a| a.drop_tab_at(i, wp));
                }
            }
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            // Middle click closes a tab, as in Notepad++.
            if event.buttonNumber() == 2 {
                let p = self.local_point(event);
                let pane = self.ivars().pane.get();
                if let Some((i, _)) = self.hit_test(p.x) {
                    with_app(|a| {
                        a.activate_pane(pane);
                        a.close_doc_at(i);
                    });
                }
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let d = event.scrollingDeltaX() - event.scrollingDeltaY();
            {
                let mut t = self.ivars().state.borrow_mut();
                t.scroll = (t.scroll - d).max(0.0);
            }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            let p = self.local_point(event);
            let pane = self.ivars().pane.get();
            match self.hit_test(p.x) {
                Some((i, _)) => {
                    with_app(|a| {
                        a.activate_pane(pane);
                        a.switch_to(i);
                    });
                    Some(tab_context_menu(self.mtm()))
                }
                None => None,
            }
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, _sender: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            NSDragOperation::Copy
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, sender: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let paths = dropped_paths(sender);
            if paths.is_empty() {
                false
            } else {
                let pane = self.ivars().pane.get();
                with_app(|a| {
                    a.activate_pane(pane);
                    a.open_paths(&paths);
                });
                true
            }
        }
    }
);

impl TabBarView {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, pane: u8) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TabBarIvars { pane: Cell::new(pane), focused: Cell::new(true), state: RefCell::new(TabState::default()) });
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        unsafe {
            let types = NSArray::from_slice(&[NSPasteboardTypeFileURL]);
            view.registerForDraggedTypes(&types);
        }
        view
    }

    fn local_point(&self, event: &NSEvent) -> NSPoint {
        self.convertPoint_fromView(event.locationInWindow(), None)
    }

    fn hit_test(&self, x: f64) -> Option<(usize, bool)> {
        let t = self.ivars().state.borrow();
        for (i, &(tx, w)) in t.rects.iter().enumerate() {
            if x >= tx && x < tx + w {
                let on_close = x >= tx + w - CLOSE_W - 4.0;
                return Some((i, on_close));
            }
        }
        None
    }
}

pub fn dropped_paths(sender: &ProtocolObject<dyn NSDraggingInfo>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let pb = sender.draggingPasteboard();
    if let Some(items) = pb.pasteboardItems() {
        for item in items.iter() {
            if let Some(s) = unsafe { item.stringForType(NSPasteboardTypeFileURL) } {
                if let Some(url) = NSURL::URLWithString(&s) {
                    if let Some(p) = url.path() {
                        out.push(PathBuf::from(p.to_string()));
                    }
                }
            }
        }
    }
    out
}

fn tab_context_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let menu = NSMenu::new(mtm);
    let items: &[(&str, isize)] = &[
        ("Close", cmd::FILE_CLOSE),
        ("Close All BUT This", cmd::FILE_CLOSEALL_BUT_CURRENT),
        ("Close All to the Left", cmd::FILE_CLOSEALL_TOLEFT),
        ("Close All to the Right", cmd::FILE_CLOSEALL_TORIGHT),
        ("Close All Unchanged", cmd::FILE_CLOSEALL_UNCHANGED),
        ("-", 0),
        ("Save", cmd::FILE_SAVE),
        ("Save As…", cmd::FILE_SAVEAS),
        ("Rename…", cmd::FILE_RENAME),
        ("Reload", cmd::FILE_RELOAD),
        ("-", 0),
        ("Copy Full File Path", cmd::EDIT_COPY_FULLPATH),
        ("Copy Filename", cmd::EDIT_COPY_FILENAME),
        ("Copy Directory Path", cmd::EDIT_COPY_DIRPATH),
        ("Reveal in Finder", cmd::FILE_REVEAL_IN_FINDER),
        ("-", 0),
        ("Read-Only", cmd::EDIT_SET_READONLY),
        ("-", 0),
        ("Markdown Preview", cmd::VIEW_MDPREVIEW),
    ];
    for (title, tag) in items {
        if *title == "-" {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        } else {
            menu.addItem(&crate::menu::make_item(mtm, title, *tag, "", Default::default()));
        }
    }
    menu
}

fn attrs(font: &NSFont, color: &NSColor) -> Retained<NSDictionary<NSAttributedStringKey, AnyObject>> {
    let keys: [&NSAttributedStringKey; 2] = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let vals: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    NSDictionary::from_slices(&keys, &vals)
}

fn text_width(s: &str, a: &NSDictionary<NSAttributedStringKey, AnyObject>) -> f64 {
    unsafe { NSString::from_str(s).sizeWithAttributes(Some(a)).width }
}

fn truncate_to(s: &str, max_w: f64, a: &NSDictionary<NSAttributedStringKey, AnyObject>) -> String {
    if text_width(s, a) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let t: String = chars[..n].iter().collect::<String>() + "…";
        if text_width(&t, a) <= max_w {
            return t;
        }
    }
    "…".into()
}

fn draw_tabs(view: &TabBarView) {
    let bounds = view.bounds();
    let (w, h) = (bounds.size.width, bounds.size.height);
    let font = NSFont::systemFontOfSize(12.0);
    let label = NSColor::labelColor();
    let secondary = NSColor::secondaryLabelColor();
    let a_active = attrs(&font, &label);
    let a_inactive = attrs(&font, &secondary);

    NSColor::windowBackgroundColor().setFill();
    NSBezierPath::fillRect(bounds);

    let focused = view.ivars().focused.get();
    {
        let mut st = view.ivars().state.borrow_mut();
        // Measure.
        let mut widths: Vec<f64> = st
            .tabs
            .iter()
            .map(|t| (text_width(&t.title, &a_active) + ICON_W + CLOSE_W + 24.0).clamp(TAB_MIN_W, TAB_MAX_W))
            .collect();
        let total: f64 = widths.iter().sum();
        if total > w && !widths.is_empty() {
            let scale = (w / total).max(TAB_MIN_W / TAB_MAX_W);
            for x in widths.iter_mut() {
                *x = (*x * scale).max(TAB_MIN_W);
            }
        }
        // Keep the active tab visible.
        let total: f64 = widths.iter().sum();
        let max_scroll = (total - w).max(0.0);
        let active_x: f64 = widths.iter().take(st.active).sum();
        let active_w = widths.get(st.active).copied().unwrap_or(0.0);
        if active_x < st.scroll {
            st.scroll = active_x;
        } else if active_x + active_w > st.scroll + w {
            st.scroll = active_x + active_w - w;
        }
        st.scroll = st.scroll.clamp(0.0, max_scroll);

        let mut x = -st.scroll;
        let mut rects = Vec::with_capacity(widths.len());
        for (i, tab) in st.tabs.iter().enumerate() {
            let tw = widths[i];
            rects.push((x, tw));
            let r = NSRect::new(NSPoint::new(x, 0.0), NSSize::new(tw, h));
            let active = i == st.active;
            if let Some(c) = tab.color.and_then(tab_colour) {
                c.setFill();
                NSBezierPath::fillRect(r);
            }
            if active {
                if tab.color.is_none() {
                    NSColor::textBackgroundColor().setFill();
                    NSBezierPath::fillRect(r);
                }
                // Notepad++'s orange "active tab focused indicator" (grey
                // when the view doesn't have the focus).
                if focused {
                    NSColor::colorWithSRGBRed_green_blue_alpha(0.98, 0.667, 0.235, 1.0).setFill();
                } else {
                    NSColor::systemGrayColor().setFill();
                }
                NSBezierPath::fillRect(NSRect::new(NSPoint::new(x, 0.0), NSSize::new(tw, 3.0)));
            }
            // Separator.
            NSColor::separatorColor().setFill();
            NSBezierPath::fillRect(NSRect::new(NSPoint::new(x + tw - 1.0, 6.0), NSSize::new(1.0, h - 12.0)));

            // Status icon: red = modified, grey = read-only, blue = saved.
            let icon_color = if tab.read_only {
                NSColor::systemGrayColor()
            } else if tab.dirty {
                NSColor::systemRedColor()
            } else {
                NSColor::systemBlueColor()
            };
            icon_color.setFill();
            let icon = NSRect::new(NSPoint::new(x + 9.0, h / 2.0 - 4.0), NSSize::new(8.0, 8.0));
            NSBezierPath::bezierPathWithOvalInRect(icon).fill();

            let a = if active { &a_active } else { &a_inactive };
            let avail = tw - ICON_W - CLOSE_W - 18.0;
            let shown = if tab.pinned { format!("📌 {}", tab.title) } else { tab.title.clone() };
            let title = truncate_to(&shown, avail, a);
            let th = 15.0;
            unsafe {
                NSString::from_str(&title).drawAtPoint_withAttributes(NSPoint::new(x + 9.0 + ICON_W, (h - th) / 2.0), Some(a));
                // Close button.
                let ca = attrs(&NSFont::systemFontOfSize(13.0), &secondary);
                NSString::from_str("×").drawAtPoint_withAttributes(NSPoint::new(x + tw - CLOSE_W - 2.0, (h - 17.0) / 2.0), Some(&ca));
            }
            x += tw;
        }
        st.rects = rects;
    }

    NSColor::separatorColor().setFill();
    NSBezierPath::fillRect(NSRect::new(NSPoint::new(0.0, h - 1.0), NSSize::new(w, 1.0)));
}

/// Push the latest tab list into the tab bar and redraw it.
pub fn update_tabs(view: &TabBarView, tabs: Vec<TabInfo>, active: usize, focused: bool) {
    {
        let mut t = view.ivars().state.borrow_mut();
        t.tabs = tabs;
        t.active = active;
    }
    view.ivars().focused.set(focused);
    view.setNeedsDisplay(true);
}

/// Notepad++'s five tab colours (light variants).
fn tab_colour(n: u8) -> Option<Retained<NSColor>> {
    let (r, g, b) = match n {
        1 => (0.96, 0.87, 0.55),
        2 => (0.70, 0.90, 0.66),
        3 => (0.66, 0.82, 0.96),
        4 => (0.98, 0.74, 0.55),
        5 => (0.88, 0.70, 0.96),
        _ => return None,
    };
    Some(NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 0.55))
}

/// Simple status bar label.
pub fn make_label(mtm: MainThreadMarker, frame: NSRect) -> Retained<objc2_app_kit::NSTextField> {
    let l = objc2_app_kit::NSTextField::labelWithString(&NSString::from_str(""), mtm);
    l.setFrame(frame);
    l.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    l.setTextColor(Some(&NSColor::secondaryLabelColor()));
    l.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    l
}

