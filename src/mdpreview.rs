//! Markdown Preview dock panel: the current Markdown document rendered in a
//! WKWebView, with Mermaid diagrams, live updates while typing and scroll
//! following the editor.
//!
//! The page (styles, Mermaid and a small script) is loaded once per theme;
//! after that each update only sends the sanitized HTML body through
//! `rnUpdate(html)`. Mermaid output is cached by source in the page so
//! unchanged diagrams do not flicker while the text around them is edited.
//! Links never navigate the preview: web links open in the default browser
//! and links to local files open in the editor.

use crate::app::{with_app, App};
use crate::markdown;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, sel, MainThreadOnly};
use objc2_app_kit::{NSView, NSWorkspace};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer, NSURL};
use objc2_web_kit::{
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType, WKWebView,
    WKWebViewConfiguration,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};

const MERMAID_JS: &str = include_str!("../resources/mermaid/mermaid.min.js");

thread_local! {
    /// The preview page finished loading and `rnUpdate` exists.
    static LOADED: Cell<bool> = const { Cell::new(false) };
    /// The user asked the page to reload.
    static RELOAD: Cell<bool> = const { Cell::new(false) };
}

/// How long typing must pause before the preview re-renders.
const DEBOUNCE_SECS: f64 = 0.3;

pub struct MdPreview {
    pub web: Retained<WKWebView>,
    _delegate: Retained<MdNavDelegate>,
    /// (dark, background, foreground) the page was built with.
    page_theme: Option<(bool, u32, u32)>,
    /// Last HTML sent to the page.
    last_html: Option<String>,
    last_scroll: f64,
    /// (document id, is Markdown) shown last; a change forces a refresh.
    last_key: Option<(u64, bool)>,
    /// Content changed since the last render.
    dirty: bool,
    timer_pending: bool,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RNMarkdownNavDelegate"]
    pub struct MdNavDelegate;

    unsafe impl NSObjectProtocol for MdNavDelegate {}

    unsafe impl WKNavigationDelegate for MdNavDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            _web: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let url = unsafe { action.request() }.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string()).unwrap_or_default();
            let kind = unsafe { action.navigationType() };
            let link = kind == WKNavigationType::LinkActivated;
            // Reload (context menu, ⌘R): the page was loaded from a string, so
            // WebKit would reload an empty about:blank. Rebuild it instead.
            if kind == WKNavigationType::Reload {
                handler.call((WKNavigationActionPolicy::Cancel,));
                request_reload();
                return;
            }
            // The page itself (loaded from a string) and in-page #anchors.
            if url.starts_with("about:") {
                handler.call((WKNavigationActionPolicy::Allow,));
                return;
            }
            handler.call((WKNavigationActionPolicy::Cancel,));
            if link {
                open_link(&url);
            }
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _web: &WKWebView, _nav: Option<&WKNavigation>) {
            LOADED.with(|l| l.set(true));
            with_app(|a| a.md_loaded());
        }
    }
);

impl MdNavDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// Rebuild the preview page from the next timer tick (not from inside a
/// WebKit callback).
fn request_reload() {
    RELOAD.with(|r| r.set(true));
    schedule_tick();
}

/// One-shot `panelTimer:` (→ `panels_tick` → `md_tick`).
fn schedule_tick() {
    crate::app::DELEGATE.with(|d| {
        if let Some(d) = d.get() {
            unsafe {
                let _ = NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(DEBOUNCE_SECS, d, sel!(panelTimer:), None, false);
            }
        }
    });
}

/// A link clicked in the preview.
fn open_link(url: &str) {
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        if let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) {
            NSWorkspace::sharedWorkspace().openURL(&u);
        }
        return;
    }
    let Some(link) = markdown::path_from_file_url(url) else { return };
    // Decide on what the link really points to: a symlink named x.png must
    // not smuggle a script or app past the checks below.
    let Some(path) = markdown::safe_local_path(&link) else { return };
    let Ok(meta) = std::fs::metadata(&path) else { return };
    let file_url = || NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    if meta.is_dir() {
        // Folders, and packages such as .app bundles, are only revealed in
        // Finder: a link in a document must never launch a program.
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&objc2_foundation::NSArray::from_retained_slice(&[file_url()]));
    } else if is_viewable_ext(&path) {
        // Documents macOS shows in a viewer (Preview, Quick Look apps).
        NSWorkspace::sharedWorkspace().openURL(&file_url());
    } else {
        // Anything else, scripts and executables included, opens as text.
        with_app(|a| a.open_paths(&[path.clone()]));
    }
}

/// Non-text documents handed to their viewer app. Deliberately excludes
/// anything executable or installable (.app, .dmg, .pkg, archives, …).
fn is_viewable_ext(p: &Path) -> bool {
    let e = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "heic", "pdf", "mp3", "mp4", "mov", "wav", "m4a"]
        .contains(&e.as_str())
}

impl MdPreview {
    pub fn new(mtm: MainThreadMarker, container: &NSView) -> MdPreview {
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(10.0, 10.0));
        let web = unsafe { WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config) };
        let delegate = MdNavDelegate::new(mtm);
        unsafe {
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            web.setAllowsBackForwardNavigationGestures(false);
        }
        container.addSubview(&web);
        MdPreview {
            web,
            _delegate: delegate,
            page_theme: None,
            last_html: None,
            last_scroll: -1.0,
            last_key: None,
            dirty: true,
            timer_pending: false,
        }
    }

    pub fn close(&self) {
        unsafe {
            self.web.stopLoading();
            self.web.setNavigationDelegate(None);
        }
        self.web.removeFromSuperview();
        LOADED.with(|l| l.set(false));
    }

    /// Run one of the page's own functions. Callers pass only fixed calls
    /// (`rnUpdate`, `rnScroll`) whose argument is JSON-encoded or a number,
    /// so document text can never become script here.
    fn eval(&self, js: &str) {
        unsafe { self.web.evaluateJavaScript_completionHandler(&NSString::from_str(js), None) };
    }
}

impl App {
    fn md_visible(&self) -> bool {
        self.panels.md.is_some() && self.settings.dock_active == crate::panels::MDPREVIEW && !self.distraction_free
    }

    /// (dark, background, foreground) of the current theme.
    fn md_theme(&self) -> (bool, u32, u32) {
        (self.theme.is_dark(), self.theme.default_bg(), self.theme.default_fg())
    }

    /// Load (or reload) the preview page for the current theme.
    fn md_load_page(&mut self) {
        let theme = self.md_theme();
        let Some(md) = self.panels.md.as_mut() else { return };
        LOADED.with(|l| l.set(false));
        md.page_theme = Some(theme);
        md.last_html = None;
        md.last_scroll = -1.0;
        md.dirty = true;
        let page = page_html(theme.0, theme.1, theme.2);
        unsafe {
            md.web.setUnderPageBackgroundColor(Some(&crate::styles::ns_color(theme.1)));
            let _ = md.web.loadHTMLString_baseURL(&NSString::from_str(&page), None);
        }
    }

    /// The page finished loading: show the current document.
    pub(crate) fn md_loaded(&mut self) {
        if let Some(md) = self.panels.md.as_mut() {
            md.last_html = None;
            md.last_scroll = -1.0;
        }
        self.md_refresh();
    }

    /// Render the current document now (when the panel is showing).
    pub(crate) fn md_refresh(&mut self) {
        if self.panels.md.is_none() {
            return;
        }
        if self.panels.md.as_ref().map(|m| m.page_theme != Some(self.md_theme())).unwrap_or(false) {
            self.md_load_page();
            return;
        }
        if !self.md_visible() || !LOADED.with(|l| l.get()) {
            if let Some(md) = self.panels.md.as_mut() {
                md.dirty = true;
            }
            return;
        }
        let (key, html) = match self.docs.get(self.cur) {
            None => (None, message_html("No document.")),
            Some(d) if d.large_file => (
                Some((d.id, false)),
                message_html("This document is too large to preview (Preferences ▸ Large file restriction)."),
            ),
            Some(d) if markdown::is_markdown(d.path.as_deref(), d.udl.as_deref()) => {
                let base: Option<PathBuf> = d.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
                (Some((d.id, true)), markdown::render(&self.sci.text_cow(), base.as_deref()))
            }
            Some(d) => (
                Some((d.id, false)),
                message_html(
                    "This document is not Markdown.<br>Open a .md file, or choose Language ▸ User Defined Language ▸ Markdown, to preview it here.",
                ),
            ),
        };
        let Some(md) = self.panels.md.as_mut() else { return };
        md.dirty = false;
        md.last_key = key;
        if md.last_html.as_deref() != Some(html.as_str()) {
            let js = format!("rnUpdate({})", serde_json::to_string(&html).unwrap_or_else(|_| "\"\"".into()));
            md.eval(&js);
            md.last_html = Some(html);
            md.last_scroll = -1.0;
        }
        self.md_scrolled();
    }

    /// The text changed: re-render once typing pauses.
    pub(crate) fn md_content_changed(&mut self) {
        let Some(md) = self.panels.md.as_mut() else { return };
        md.dirty = true;
        if md.timer_pending || !self.md_visible() {
            return;
        }
        if let Some(md) = self.panels.md.as_mut() {
            md.timer_pending = true;
        }
        schedule_tick();
    }

    /// Periodic/debounced tick: pending re-render, language or file name
    /// changes that make a document (not) Markdown.
    pub(crate) fn md_tick(&mut self) {
        let Some(md) = self.panels.md.as_mut() else { return };
        md.timer_pending = false;
        if RELOAD.with(|r| r.replace(false)) {
            md.page_theme = None;
        }
        let key = self.docs.get(self.cur).map(|d| (d.id, markdown::is_markdown(d.path.as_deref(), d.udl.as_deref())));
        let md = self.panels.md.as_ref().unwrap();
        if md.dirty || md.last_key != key || md.page_theme != Some(self.md_theme()) {
            self.md_refresh();
        }
    }

    /// Follow the editor: scroll the preview to the same relative position.
    pub(crate) fn md_scrolled(&mut self) {
        if !self.md_visible() || !LOADED.with(|l| l.get()) {
            return;
        }
        let s = &self.sci;
        let first = s.call(crate::scintilla_consts::SCI_GETFIRSTVISIBLELINE) as f64;
        let on_screen = s.call(crate::scintilla_consts::SCI_LINESONSCREEN).max(1) as f64;
        let total = s.send(crate::scintilla_consts::SCI_VISIBLEFROMDOCLINE, s.line_count(), 0).max(1) as f64;
        let frac = if total <= on_screen { 0.0 } else { (first / (total - on_screen)).clamp(0.0, 1.0) };
        let Some(md) = self.panels.md.as_mut() else { return };
        if (md.last_scroll - frac).abs() > 1e-4 {
            md.last_scroll = frac;
            md.eval(&format!("rnScroll({frac:.5})"));
        }
    }

    /// For the self test: the HTML last sent to the page.
    #[allow(dead_code)]
    pub(crate) fn md_last_html(&self) -> Option<String> {
        self.panels.md.as_ref().and_then(|m| m.last_html.clone())
    }

    /// Render (bypassing the page-load wait), for the self test.
    #[allow(dead_code)]
    pub(crate) fn md_force_loaded(&mut self) {
        LOADED.with(|l| l.set(true));
    }
}

fn message_html(msg: &str) -> String {
    format!("<p class=\"rn-message\">{msg}</p>")
}

fn css_color(c: u32) -> String {
    format!("#{:06x}", c & 0xFFFFFF)
}

/// The preview page: styles, Mermaid and the update/scroll script.
pub fn page_html(dark: bool, bg: u32, fg: u32) -> String {
    let link = if dark { "#58a6ff" } else { "#0969da" };
    let css = format!(
        r#":root {{ color-scheme: {scheme}; --bg: {bg}; --fg: {fg}; --link: {link}; --muted: rgba(127,127,127,.85);
  --border: rgba(127,127,127,.35); --code-bg: rgba(127,127,127,.14); }}
html, body {{ background: var(--bg); color: var(--fg); margin: 0; }}
body {{ font: 14px/1.6 -apple-system, BlinkMacSystemFont, "Helvetica Neue", sans-serif; padding: 12px 18px 40px; word-wrap: break-word; }}
#content > :first-child {{ margin-top: 0; }}
h1, h2, h3, h4, h5, h6 {{ margin: 1.2em 0 .5em; line-height: 1.25; font-weight: 600; }}
h1 {{ font-size: 1.9em; padding-bottom: .25em; border-bottom: 1px solid var(--border); }}
h2 {{ font-size: 1.45em; padding-bottom: .25em; border-bottom: 1px solid var(--border); }}
h3 {{ font-size: 1.2em; }} h4 {{ font-size: 1em; }} h5 {{ font-size: .9em; }} h6 {{ font-size: .85em; color: var(--muted); }}
p, ul, ol, blockquote, table, pre, dl {{ margin: 0 0 1em; }}
a {{ color: var(--link); text-decoration: none; }} a:hover {{ text-decoration: underline; }}
code, kbd, pre {{ font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: .9em; }}
code {{ background: var(--code-bg); border-radius: 4px; padding: .15em .35em; }}
pre {{ background: var(--code-bg); border-radius: 6px; padding: 10px 12px; overflow: auto; line-height: 1.45; }}
pre code {{ background: none; padding: 0; }}
kbd {{ border: 1px solid var(--border); border-bottom-width: 2px; border-radius: 4px; padding: 0 .3em; }}
blockquote {{ margin-left: 0; padding: 0 1em; color: var(--muted); border-left: .25em solid var(--border); }}
table {{ border-collapse: collapse; display: block; overflow: auto; }}
th, td {{ border: 1px solid var(--border); padding: 5px 12px; }}
th {{ font-weight: 600; }} tr:nth-child(2n) td {{ background: rgba(127,127,127,.06); }}
img {{ max-width: 100%; }}
hr {{ border: 0; border-top: 1px solid var(--border); margin: 1.5em 0; }}
li:has(> input[type=checkbox]) {{ list-style: none; }}
li > input[type=checkbox] {{ margin: 0 .45em 0 -1.3em; }}
.footnote-definition {{ font-size: .9em; color: var(--muted); }} .footnote-definition p {{ display: inline; }}
.mermaid-diagram {{ margin: 0 0 1em; text-align: center; overflow: auto; }}
.mermaid-diagram svg {{ max-width: 100%; height: auto; }}
pre.mermaid {{ color: var(--muted); }}
.mermaid-error {{ white-space: pre-wrap; font-family: ui-monospace, Menlo, monospace; font-size: .85em; color: #d1242f;
  border: 1px solid rgba(209,36,47,.5); border-radius: 6px; padding: 8px 10px; margin: 0 0 1em; }}
.rn-message {{ color: var(--muted); text-align: center; margin-top: 3em; }}
"#,
        scheme = if dark { "dark" } else { "light" },
        bg = css_color(bg),
        fg = css_color(fg),
    );
    let script = format!(
        r#"(function () {{
  mermaid.initialize({{ startOnLoad: false, securityLevel: 'strict', theme: {theme},
    fontFamily: '-apple-system, BlinkMacSystemFont, "Helvetica Neue", sans-serif' }});
  var cache = new Map(), gen = 0, uid = 0, lastFrac = null;
  function place(pre, r) {{
    var d = document.createElement('div');
    if (r.svg) {{ d.className = 'mermaid-diagram'; d.innerHTML = r.svg; }}
    else {{ d.className = 'mermaid-error'; d.textContent = 'Mermaid: ' + r.err; }}
    pre.replaceWith(d);
  }}
  function scrollTo(f) {{
    var h = document.documentElement.scrollHeight - window.innerHeight;
    window.scrollTo(0, Math.max(0, h) * f);
  }}
  window.rnScroll = function (f) {{ lastFrac = f; scrollTo(f); }};
  window.rnUpdate = function (html) {{
    var c = document.getElementById('content');
    c.innerHTML = html;
    var todo = [];
    c.querySelectorAll('pre.mermaid').forEach(function (pre) {{
      var src = pre.textContent;
      if (cache.has(src)) place(pre, cache.get(src)); else todo.push([pre, src]);
    }});
    if (lastFrac !== null) scrollTo(lastFrac);
    var my = ++gen;
    (async function () {{
      for (var i = 0; i < todo.length; i++) {{
        if (my !== gen) return;
        var pre = todo[i][0], src = todo[i][1], id = 'rnm' + (++uid), r;
        try {{ r = {{ svg: (await mermaid.render(id, src)).svg }}; }}
        catch (e) {{
          r = {{ err: String((e && e.message) || e) }};
          ['#' + id, '#d' + id].forEach(function (s) {{ var n = document.querySelector(s); if (n) n.remove(); }});
        }}
        if (cache.size > 200) cache.clear();
        cache.set(src, r);
        if (my !== gen) return;
        place(pre, r);
      }}
      if (todo.length && lastFrac !== null) scrollTo(lastFrac);
    }})();
  }};
}})();"#,
        theme = if dark { "'dark'" } else { "'default'" },
    );
    let mut page = String::with_capacity(MERMAID_JS.len() + css.len() + script.len() + 1024);
    page.push_str("<!DOCTYPE html><html><head><meta charset=\"utf-8\">");
    page.push_str(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'unsafe-inline'; \
         style-src 'unsafe-inline'; img-src data: https: http:; font-src data:\">",
    );
    page.push_str("<style>");
    page.push_str(&css);
    page.push_str("</style><script>");
    page.push_str(MERMAID_JS);
    page.push_str("</script><script>");
    page.push_str(&script);
    page.push_str("</script></head><body><article id=\"content\"></article></body></html>");
    page
}

#[cfg(test)]
mod tests {
    #[test]
    fn menu_id_matches_panel() {
        let i = (crate::cmd::VIEW_MDPREVIEW - crate::cmd::VIEW_PANEL_BASE) as usize;
        assert_eq!(crate::panels::PANEL_IDS[i], crate::panels::MDPREVIEW);
    }

    #[test]
    fn page_is_self_contained() {
        let p = super::page_html(true, 0x1e1e1e, 0xdddddd);
        assert!(p.contains("--bg: #1e1e1e") && p.contains("theme: 'dark'"));
        // Mermaid must not end the inline <script> early.
        assert!(!super::MERMAID_JS.contains("</script"));
        assert_eq!(p.matches("<script>").count(), 2);
        assert!(p.contains("window.rnUpdate") && p.contains("securityLevel: 'strict'"));
    }
}
