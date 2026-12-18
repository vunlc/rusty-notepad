//! Settings ▸ Style Configurator (Notepad++ `WordStyleDlg`).
//!
//! Notepad++ writes Style Configurator edits back into the theme XML. The
//! bundled themes here are read-only, so edits are stored as per-theme
//! overrides in `Settings::style_overrides` and merged over the theme by
//! `app::apply_theme_to` wherever theme styles reach Scintilla.
//!
//! The dialog previews every change live in both editor views; "Save &
//! Close" keeps (and persists) the changes, "Cancel" restores the previous
//! styles.

use crate::app::{apply_theme_to, App};
use crate::config::Settings;
use crate::dialogs::Form;
use crate::sci::Sci;
use crate::styles::{theme_names, Style, Theme, FONT_BOLD, FONT_ITALIC, FONT_UNDERLINE};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBezelStyle, NSButton, NSButtonType, NSCellImagePosition, NSColorWell, NSControlStateValueOff, NSControlStateValueOn, NSFontManager,
    NSPopUpButton, NSTextField,
};
use objc2_foundation::{NSSize, NSString};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Style key (see [`lexer_key`] / [`global_key`]) → override.
pub type StyleOverrides = BTreeMap<String, StyleOverride>;

/// User changes to one theme style. `None` fields keep the theme's value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StyleOverride {
    /// 0xRRGGBB
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fg: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bg: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_name: Option<String>,
    /// Absolute size in points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_size: Option<u32>,
    /// FONT_BOLD | FONT_ITALIC | FONT_UNDERLINE
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_style: Option<u32>,
}

impl StyleOverride {
    pub fn is_empty(&self) -> bool {
        *self == StyleOverride::default()
    }
}

pub fn lexer_key(lexer: &str, style_id: i32) -> String {
    format!("{lexer}/{style_id}")
}

pub fn global_key(name: &str) -> String {
    format!("global/{name}")
}

const DEFAULT_STYLE: &str = "Default Style";

/// Overrides are stored under the theme's menu name ("Default" for
/// stylers.model.xml).
pub fn theme_key(theme_name: &str) -> &str {
    if theme_name == "Default" || theme_name.starts_with("Default (") {
        "Default"
    } else {
        theme_name
    }
}

pub fn overrides_for<'a>(st: &'a Settings, theme: &Theme) -> Option<&'a StyleOverrides> {
    st.style_overrides.get(theme_key(&theme.name)).filter(|m| !m.is_empty())
}

/// `base` with the override's colours and font style applied. Font name and
/// size are applied separately (theme fonts are not used by the editor; only
/// user overrides are).
pub fn merged(base: &Style, ov: Option<&StyleOverride>) -> Style {
    let mut s = base.clone();
    if let Some(o) = ov {
        if o.fg.is_some() {
            s.fg = o.fg;
        }
        if o.bg.is_some() {
            s.bg = o.bg;
        }
        if o.font_style.is_some() {
            s.font_style = o.font_style;
        }
    }
    s
}

/// What the dialog shows for a style when nothing is overridden.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    fg: u32,
    bg: u32,
    font_style: u32,
    /// Absolute point size, if the theme sets one.
    size: Option<u32>,
}

fn shown_base(theme: &Theme, st: &Settings, style: &Style) -> Shown {
    let def = theme.global(DEFAULT_STYLE);
    Shown {
        fg: style.fg.or(def.and_then(|d| d.fg)).unwrap_or(0x000000),
        bg: style.bg.or(def.and_then(|d| d.bg)).unwrap_or(0xFFFFFF),
        font_style: style.font_style.unwrap_or(0),
        // Theme sizes are relative to Notepad++'s 10pt default (see
        // apply_theme_to).
        size: style.font_size.map(|sz| (st.font_size as i64 + sz as i64 - 10).max(6) as u32),
    }
}

/// Values currently in the dialog's controls.
#[derive(Debug, Clone, PartialEq)]
struct Edited {
    fg: Option<u32>,
    bg: Option<u32>,
    font_name: Option<String>,
    size: Option<u32>,
    font_style: u32,
}

/// The override that turns `base` into `edited` (empty = no change).
fn diff_override(base: &Shown, edited: &Edited) -> StyleOverride {
    StyleOverride {
        fg: edited.fg.filter(|c| *c != base.fg),
        bg: edited.bg.filter(|c| *c != base.bg),
        font_name: edited.font_name.clone().filter(|f| !f.is_empty()),
        font_size: edited.size.filter(|s| Some(*s) != base.size && *s > 0),
        font_style: Some(edited.font_style).filter(|f| *f != base.font_style),
    }
}

/// Store `ov` for `key` (removing it when empty).
fn set_override(st: &mut Settings, theme: &str, key: &str, ov: StyleOverride) {
    let map = st.style_overrides.entry(theme_key(theme).to_string()).or_default();
    if ov.is_empty() {
        map.remove(key);
    } else {
        map.insert(key.to_string(), ov);
    }
    if map.is_empty() {
        st.style_overrides.remove(theme_key(theme));
    }
}

fn load_theme(name: &str) -> Theme {
    if name == "Default" {
        Theme::default_theme()
    } else {
        Theme::load(name)
    }
}

/// Language list: "" = Global Styles, then lexers sorted by display name.
fn language_keys(theme: &Theme) -> Vec<String> {
    let mut v: Vec<String> = theme.lexers.iter().filter(|(_, s)| !s.is_empty()).map(|(k, _)| k.clone()).collect();
    v.sort_by_key(|k| language_label(k).to_lowercase());
    v.insert(0, String::new());
    v
}

fn language_label(key: &str) -> String {
    if key.is_empty() {
        return "Global Styles".into();
    }
    match crate::langs::info(key) {
        Some(i) if !i.short.is_empty() => i.short.to_string(),
        _ => key.to_string(),
    }
}

fn styles_of(theme: &Theme, lang: &str) -> Vec<(String, Style)> {
    if lang.is_empty() {
        theme.globals.iter().map(|s| (global_key(&s.name), s.clone())).collect()
    } else {
        theme
            .lexers
            .get(lang)
            .map(|v| v.iter().map(|s| (lexer_key(lang, s.style_id), s.clone())).collect())
            .unwrap_or_default()
    }
}

const FONT_INHERIT: &str = "(theme default)";

struct State {
    theme: Theme,
    /// Working copy of the settings the dialog edits (theme, font,
    /// style_overrides).
    settings: Settings,
    langs: Vec<String>,
    styles: Vec<(String, Style)>,
    /// Editor views to preview in, with their document language.
    views: Vec<(Sci, String)>,
    orig_font: (String, u32),
}

struct Ui {
    theme: Retained<NSPopUpButton>,
    lang: Retained<NSPopUpButton>,
    style: Retained<NSPopUpButton>,
    fg: Retained<NSColorWell>,
    bg: Retained<NSColorWell>,
    font: Retained<NSPopUpButton>,
    size: Retained<NSTextField>,
    bold: Retained<NSButton>,
    italic: Retained<NSButton>,
    underline: Retained<NSButton>,
}

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

fn fill_popup(p: &NSPopUpButton, items: &[String], sel: usize) {
    p.removeAllItems();
    for it in items {
        p.addItemWithTitle(&ns(it));
    }
    if sel < items.len() {
        p.selectItemAtIndex(sel as isize);
    }
}

fn set_check(b: &NSButton, on: bool) {
    b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
}

fn select_font(p: &NSPopUpButton, name: Option<&str>) {
    match name {
        Some(n) if !n.is_empty() => {
            if p.indexOfItemWithTitle(&ns(n)) < 0 {
                p.addItemWithTitle(&ns(n));
            }
            p.selectItemWithTitle(&ns(n));
        }
        _ => p.selectItemAtIndex(0),
    }
}

impl State {
    fn current(&self, ui: &Ui) -> Option<(String, Style)> {
        let i = ui.style.indexOfSelectedItem();
        if i < 0 {
            return None;
        }
        self.styles.get(i as usize).cloned()
    }

    fn current_override(&self, key: &str) -> Option<&StyleOverride> {
        overrides_for(&self.settings, &self.theme).and_then(|m| m.get(key))
    }

    fn refill_langs(&mut self, ui: &Ui, keep: &str) {
        self.langs = language_keys(&self.theme);
        let sel = self.langs.iter().position(|k| k == keep).unwrap_or(0);
        let labels: Vec<String> = self.langs.iter().map(|k| language_label(k)).collect();
        fill_popup(&ui.lang, &labels, sel);
    }

    fn refill_styles(&mut self, ui: &Ui, keep: &str) {
        let i = ui.lang.indexOfSelectedItem().max(0) as usize;
        let lang = self.langs.get(i).cloned().unwrap_or_default();
        self.styles = styles_of(&self.theme, &lang);
        let sel = self.styles.iter().position(|(_, s)| s.name == keep).unwrap_or(0);
        let names: Vec<String> = self.styles.iter().map(|(_, s)| s.name.clone()).collect();
        fill_popup(&ui.style, &names, sel);
    }

    /// Show the selected style's effective values in the controls.
    fn load_controls(&self, ui: &Ui) {
        let Some((key, style)) = self.current(ui) else { return };
        let base = shown_base(&self.theme, &self.settings, &style);
        let ov = self.current_override(&key).cloned().unwrap_or_default();
        ui.fg.setColor(&crate::styles::ns_color(ov.fg.unwrap_or(base.fg)));
        ui.bg.setColor(&crate::styles::ns_color(ov.bg.unwrap_or(base.bg)));
        let fs = ov.font_style.unwrap_or(base.font_style);
        set_check(&ui.bold, fs & FONT_BOLD != 0);
        set_check(&ui.italic, fs & FONT_ITALIC != 0);
        set_check(&ui.underline, fs & FONT_UNDERLINE != 0);
        if style.name == DEFAULT_STYLE {
            // The default style's font is the editor font.
            select_font(&ui.font, Some(&self.settings.font_name));
            ui.size.setStringValue(&ns(&self.settings.font_size.to_string()));
        } else {
            select_font(&ui.font, ov.font_name.as_deref());
            let size = ov.font_size.or(base.size).map(|s| s.to_string()).unwrap_or_default();
            ui.size.setStringValue(&ns(&size));
        }
    }

    /// Record the controls' values as the selected style's override.
    fn store_controls(&mut self, ui: &Ui) {
        let Some((key, style)) = self.current(ui) else { return };
        let base = shown_base(&self.theme, &self.settings, &style);
        let font = if ui.font.indexOfSelectedItem() <= 0 {
            None
        } else {
            ui.font.titleOfSelectedItem().map(|t| t.to_string())
        };
        let size = ui.size.stringValue().to_string().trim().parse::<u32>().ok().filter(|s| (4..=200).contains(s));
        let on = |b: &NSButton| b.state() == NSControlStateValueOn;
        let mut font_style = 0;
        if on(&ui.bold) {
            font_style |= FONT_BOLD;
        }
        if on(&ui.italic) {
            font_style |= FONT_ITALIC;
        }
        if on(&ui.underline) {
            font_style |= FONT_UNDERLINE;
        }
        let edited = Edited {
            fg: crate::styles::color_from_ns(&ui.fg.color()),
            bg: crate::styles::color_from_ns(&ui.bg.color()),
            font_name: font.clone(),
            size,
            font_style,
        };
        let mut ov = diff_override(&base, &edited);
        if style.name == DEFAULT_STYLE {
            if let Some(f) = font {
                self.settings.font_name = f;
            }
            if let Some(s) = size {
                self.settings.font_size = s;
            }
            ov.font_name = None;
            ov.font_size = None;
        }
        let theme = self.theme.name.clone();
        set_override(&mut self.settings, &theme, &key, ov);
    }

    fn reset_current(&mut self, ui: &Ui) {
        let Some((key, style)) = self.current(ui) else { return };
        if style.name == DEFAULT_STYLE {
            self.settings.font_name = self.orig_font.0.clone();
            self.settings.font_size = self.orig_font.1;
        }
        let theme = self.theme.name.clone();
        set_override(&mut self.settings, &theme, &key, StyleOverride::default());
    }

    fn preview(&self) {
        for (sci, lang) in &self.views {
            apply_theme_to(sci, &self.theme, &self.settings, lang);
        }
    }
}

impl App {
    pub(crate) fn show_style_configurator(&mut self) {
        let mtm = self.mtm;
        let mut views = Vec::new();
        if let Some(d) = self.docs.get(self.cur) {
            views.push((self.sci.clone(), d.lang.clone()));
        }
        if self.is_split() {
            if let Some(d) = self.other.docs.get(self.other.cur) {
                views.push((self.other.sci.clone(), d.lang.clone()));
            }
        }
        let cur_lang = self.docs.get(self.cur).map(|d| d.lang.clone()).unwrap_or_default();

        let mut themes: Vec<String> = vec!["Default".into()];
        themes.extend(theme_names().into_iter().map(String::from));
        let theme_sel = themes.iter().position(|t| *t == self.settings.theme).unwrap_or(0);

        let mut fonts: Vec<String> = vec![FONT_INHERIT.into()];
        let fm = NSFontManager::sharedFontManager(mtm);
        let mut fams: Vec<String> = fm.availableFontFamilies().iter().map(|s| s.to_string()).filter(|s| !s.starts_with('.')).collect();
        fams.sort_by_key(|s| s.to_lowercase());
        fonts.extend(fams);

        let mut f = Form::new(
            mtm,
            "Style Configurator",
            "Changes are previewed in the editor. Colours, fonts and styles are saved per theme.",
            440.0,
        );
        let i_theme = f.popup("Select theme:", &themes, theme_sel);
        let i_lang = f.popup("Language:", &[], 0);
        let i_style = f.popup("Style:", &[], 0);
        let i_fg = f.color("Foreground:", None);
        let i_bg = f.color("Background:", None);
        let i_font = f.popup("Font name:", &fonts, 0);
        let i_size = f.field("Font size:", "", 60.0);
        let i_bold = f.check("Bold", false);
        let i_italic = f.check("Italic", false);
        let i_under = f.check("Underline", false);
        let i_reset = f.check("Reset style to theme default", false);
        let i_reset_all = f.check("Reset all styles of this theme", false);
        for i in [i_reset, i_reset_all] {
            let b = f.check_ref(i);
            // Form has no push-button row; turn the checkbox into one.
            b.setButtonType(NSButtonType::MomentaryPushIn);
            b.setImagePosition(NSCellImagePosition::NoImage);
            b.setImage(None);
            b.setAlternateImage(None);
            b.setBordered(true);
            b.setBezelStyle(NSBezelStyle::Push);
            b.setFrameSize(NSSize::new(260.0, 22.0));
        }

        let ui = Rc::new(Ui {
            theme: f.popup_ref(i_theme),
            lang: f.popup_ref(i_lang),
            style: f.popup_ref(i_style),
            fg: f.color_ref(i_fg),
            bg: f.color_ref(i_bg),
            font: f.popup_ref(i_font),
            size: f.field_ref(i_size),
            bold: f.check_ref(i_bold),
            italic: f.check_ref(i_italic),
            underline: f.check_ref(i_under),
        });
        let state = Rc::new(RefCell::new(State {
            theme: load_theme(&themes[theme_sel]),
            settings: self.settings.clone(),
            langs: Vec::new(),
            styles: Vec::new(),
            views,
            orig_font: (self.settings.font_name.clone(), self.settings.font_size),
        }));
        {
            let mut s = state.borrow_mut();
            s.refill_langs(&ui, &cur_lang);
            s.refill_styles(&ui, "");
            s.load_controls(&ui);
        }

        // Theme: reload it, keep the language/style selection when possible.
        {
            let (st, u, themes) = (state.clone(), ui.clone(), themes.clone());
            f.on_change(i_theme, move || {
                let mut s = st.borrow_mut();
                let name = themes.get(u.theme.indexOfSelectedItem().max(0) as usize).cloned().unwrap_or_else(|| "Default".into());
                let lang = s.langs.get(u.lang.indexOfSelectedItem().max(0) as usize).cloned().unwrap_or_default();
                let style = s.current(&u).map(|(_, x)| x.name).unwrap_or_default();
                s.theme = load_theme(&name);
                s.settings.theme = name;
                s.refill_langs(&u, &lang);
                s.refill_styles(&u, &style);
                s.load_controls(&u);
                s.preview();
            });
        }
        {
            let (st, u) = (state.clone(), ui.clone());
            f.on_change(i_lang, move || {
                let mut s = st.borrow_mut();
                s.refill_styles(&u, "");
                s.load_controls(&u);
            });
        }
        {
            let (st, u) = (state.clone(), ui.clone());
            f.on_change(i_style, move || st.borrow().load_controls(&u));
        }
        for i in [i_fg, i_bg, i_font, i_size, i_bold, i_italic, i_under] {
            let (st, u) = (state.clone(), ui.clone());
            f.on_change(i, move || {
                let mut s = st.borrow_mut();
                s.store_controls(&u);
                s.preview();
            });
        }
        {
            let (st, u) = (state.clone(), ui.clone());
            f.on_change(i_reset, move || {
                let mut s = st.borrow_mut();
                s.reset_current(&u);
                s.load_controls(&u);
                s.preview();
            });
        }
        {
            let (st, u) = (state.clone(), ui.clone());
            f.on_change(i_reset_all, move || {
                let mut s = st.borrow_mut();
                let key = theme_key(&s.theme.name).to_string();
                s.settings.style_overrides.remove(&key);
                // The default style's font is the (global) editor font.
                let (fname, fsize) = s.orig_font.clone();
                s.settings.font_name = fname;
                s.settings.font_size = fsize;
                s.load_controls(&u);
                s.preview();
            });
        }

        let r = f.run(&["Save & Close", "Cancel"]);
        let mut s = state.borrow_mut();
        if r == 0 {
            // The size field may have been edited without its action firing.
            s.store_controls(&ui);
            let theme_changed = s.settings.theme != self.settings.theme;
            self.settings.theme = s.settings.theme.clone();
            self.settings.font_name = s.settings.font_name.clone();
            self.settings.font_size = s.settings.font_size;
            self.settings.style_overrides = std::mem::take(&mut s.settings.style_overrides);
            if theme_changed {
                self.theme = load_theme(&self.settings.theme);
            }
            let _ = self.settings.save();
        }
        // Re-apply (Save) or restore (Cancel) through the normal paths.
        self.apply_styles();
        self.apply_theme_chrome();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(name: &str, id: i32, fg: Option<u32>, bg: Option<u32>, fs: Option<u32>, size: Option<u32>) -> Style {
        Style { name: name.into(), style_id: id, fg, bg, font_style: fs, font_size: size, ..Default::default() }
    }

    #[test]
    fn keys() {
        assert_eq!(lexer_key("cpp", 5), "cpp/5");
        assert_eq!(global_key("Caret colour"), "global/Caret colour");
        assert_eq!(theme_key("Default (stylers.xml)"), "Default");
        assert_eq!(theme_key("Default"), "Default");
        assert_eq!(theme_key("DarkModeDefault"), "DarkModeDefault");
        assert_eq!(theme_key("Monokai"), "Monokai");
    }

    #[test]
    fn merge_overrides_only_set_fields() {
        let base = style("KEYWORD", 5, Some(0x0000FF), None, Some(FONT_BOLD), None);
        assert_eq!(merged(&base, None).fg, Some(0x0000FF));
        let ov = StyleOverride { bg: Some(0x112233), font_style: Some(FONT_ITALIC), ..Default::default() };
        let m = merged(&base, Some(&ov));
        assert_eq!(m.fg, Some(0x0000FF));
        assert_eq!(m.bg, Some(0x112233));
        assert_eq!(m.font_style, Some(FONT_ITALIC));
    }

    #[test]
    fn diff_against_shown_values() {
        let theme = Theme::default_theme();
        let st = Settings { font_size: 12, ..Default::default() };
        let base_style = style("X", 1, Some(0x008000), None, None, Some(9));
        let base = shown_base(&theme, &st, &base_style);
        assert_eq!(base.fg, 0x008000);
        assert_eq!(base.bg, theme.default_bg());
        assert_eq!(base.size, Some(11));
        // Unchanged controls → no override.
        let same = Edited { fg: Some(base.fg), bg: Some(base.bg), font_name: None, size: Some(11), font_style: 0 };
        assert!(diff_override(&base, &same).is_empty());
        let edited = Edited { fg: Some(0xFF0000), size: Some(14), font_style: FONT_BOLD | FONT_UNDERLINE, font_name: Some("Monaco".into()), ..same };
        let ov = diff_override(&base, &edited);
        assert_eq!(ov.fg, Some(0xFF0000));
        assert_eq!(ov.bg, None);
        assert_eq!(ov.font_size, Some(14));
        assert_eq!(ov.font_name.as_deref(), Some("Monaco"));
        assert_eq!(ov.font_style, Some(FONT_BOLD | FONT_UNDERLINE));
    }

    #[test]
    fn set_override_inserts_and_prunes() {
        let mut st = Settings::default();
        let ov = StyleOverride { fg: Some(1), ..Default::default() };
        set_override(&mut st, "Default (stylers.xml)", "cpp/5", ov.clone());
        assert_eq!(st.style_overrides["Default"]["cpp/5"], ov);
        let theme = Theme::default_theme();
        assert!(overrides_for(&st, &theme).is_some());
        set_override(&mut st, "Default (stylers.xml)", "cpp/5", StyleOverride::default());
        assert!(st.style_overrides.is_empty());
        assert!(overrides_for(&st, &theme).is_none());
    }

    #[test]
    fn overrides_round_trip_through_settings_json() {
        let mut st = Settings::default();
        set_override(&mut st, "Monokai", "global/Caret colour", StyleOverride { fg: Some(0xABCDEF), ..Default::default() });
        let j = serde_json::to_string(&st).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.style_overrides["Monokai"]["global/Caret colour"].fg, Some(0xABCDEF));
    }

    #[test]
    fn languages_list_starts_with_globals() {
        let t = Theme::default_theme();
        let langs = language_keys(&t);
        assert_eq!(langs[0], "");
        assert!(langs.iter().any(|l| l == "cpp"));
        assert_eq!(language_label(""), "Global Styles");
        assert_eq!(language_label("cpp"), "C++");
        assert!(styles_of(&t, "").iter().any(|(k, s)| s.name == DEFAULT_STYLE && k == "global/Default Style"));
        assert!(styles_of(&t, "cpp").iter().all(|(k, _)| k.starts_with("cpp/")));
    }
}
