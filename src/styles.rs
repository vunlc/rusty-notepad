//! Themes: lexer and global styles from Notepad++'s `stylers.model.xml` and
//! the theme files in `resources/themes/`. Same structure as Notepad++'s
//! Style Configurator data (`LexerStylerArray` / `StyleArray` in
//! Parameters.h).

use std::collections::HashMap;

pub const DEFAULT_THEME_XML: &str = include_str!("../resources/stylers.model.xml");

/// Bundled themes (file stem, XML).
pub const BUNDLED_THEMES: &[(&str, &str)] = &[
    ("Bespin", include_str!("../resources/themes/Bespin.xml")),
    ("Black board", include_str!("../resources/themes/Black board.xml")),
    ("Choco", include_str!("../resources/themes/Choco.xml")),
    ("DansLeRuSH-Dark", include_str!("../resources/themes/DansLeRuSH-Dark.xml")),
    ("DarkModeDefault", include_str!("../resources/themes/DarkModeDefault.xml")),
    ("Deep Black", include_str!("../resources/themes/Deep Black.xml")),
    ("Hello Kitty", include_str!("../resources/themes/Hello Kitty.xml")),
    ("HotFudgeSundae", include_str!("../resources/themes/HotFudgeSundae.xml")),
    ("Mono Industrial", include_str!("../resources/themes/Mono Industrial.xml")),
    ("Monokai", include_str!("../resources/themes/Monokai.xml")),
    ("MossyLawn", include_str!("../resources/themes/MossyLawn.xml")),
    ("Navajo", include_str!("../resources/themes/Navajo.xml")),
    ("Obsidian", include_str!("../resources/themes/Obsidian.xml")),
    ("Plastic Code Wrap", include_str!("../resources/themes/Plastic Code Wrap.xml")),
    ("Ruby Blue", include_str!("../resources/themes/Ruby Blue.xml")),
    ("Solarized", include_str!("../resources/themes/Solarized.xml")),
    ("Solarized-light", include_str!("../resources/themes/Solarized-light.xml")),
    ("Twilight", include_str!("../resources/themes/Twilight.xml")),
    ("Vibrant Ink", include_str!("../resources/themes/Vibrant Ink.xml")),
    ("Zenburn", include_str!("../resources/themes/Zenburn.xml")),
    ("khaki", include_str!("../resources/themes/khaki.xml")),
    ("vim Dark Blue", include_str!("../resources/themes/vim Dark Blue.xml")),
];

pub const FONT_BOLD: u32 = 1;
pub const FONT_ITALIC: u32 = 2;
pub const FONT_UNDERLINE: u32 = 4;

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct Style {
    pub name: String,
    pub style_id: i32,
    /// RGB colours (0xRRGGBB).
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    pub font_name: Option<String>,
    pub font_style: Option<u32>,
    pub font_size: Option<u32>,
    pub keyword_class: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Theme {
    pub name: String,
    /// lexer-type name (as in langs table, e.g. "cpp") → its styles
    pub lexers: HashMap<String, Vec<Style>>,
    pub globals: Vec<Style>,
}

fn parse_color(s: Option<&str>) -> Option<u32> {
    let s = s?.trim();
    if s.len() != 6 {
        return None;
    }
    u32::from_str_radix(s, 16).ok()
}

fn parse_style(n: roxmltree::Node) -> Style {
    let nonempty = |s: Option<&str>| s.map(|v| v.trim()).filter(|v| !v.is_empty()).map(|v| v.to_string());
    Style {
        name: n.attribute("name").unwrap_or_default().to_string(),
        style_id: n.attribute("styleID").and_then(|v| v.parse().ok()).unwrap_or(0),
        fg: parse_color(n.attribute("fgColor")),
        bg: parse_color(n.attribute("bgColor")),
        font_name: nonempty(n.attribute("fontName")),
        font_style: n.attribute("fontStyle").and_then(|v| v.trim().parse().ok()),
        font_size: n.attribute("fontSize").and_then(|v| v.trim().parse().ok()).filter(|&v| v > 0),
        keyword_class: nonempty(n.attribute("keywordClass")),
    }
}

impl Theme {
    pub fn parse(name: &str, xml: &str) -> Option<Theme> {
        let doc = roxmltree::Document::parse(xml).ok()?;
        let mut theme = Theme { name: name.to_string(), ..Default::default() };
        for lt in doc.descendants().filter(|n| n.has_tag_name("LexerType")) {
            let lname = lt.attribute("name").unwrap_or_default().to_string();
            let styles = lt.children().filter(|c| c.has_tag_name("WordsStyle")).map(parse_style).collect();
            theme.lexers.insert(lname, styles);
        }
        if let Some(gs) = doc.descendants().find(|n| n.has_tag_name("GlobalStyles")) {
            theme.globals = gs.children().filter(|c| c.has_tag_name("WidgetStyle")).map(parse_style).collect();
        }
        Some(theme)
    }

    pub fn default_theme() -> Theme {
        Theme::parse("Default (stylers.xml)", DEFAULT_THEME_XML).expect("bundled stylers.model.xml must parse")
    }

    /// Load a bundled theme by name. Themes in Notepad++ only override what
    /// they define, so they are layered over the default model.
    pub fn load(name: &str) -> Theme {
        let base = Theme::default_theme();
        let Some((_, xml)) = BUNDLED_THEMES.iter().find(|(n, _)| *n == name) else {
            return base;
        };
        let Some(over) = Theme::parse(name, xml) else { return base };
        base.overlay(over)
    }

    fn overlay(mut self, over: Theme) -> Theme {
        self.name = over.name;
        // Languages the theme doesn't know keep the model's font styles but
        // inherit the theme's default colours (no white blocks on dark
        // themes for languages added after the theme was written).
        let dark = over
            .globals
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case("Default Style"))
            .and_then(|s| s.bg)
            .map(|c| {
                let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
                (r * 299 + g * 587 + b * 114) / 1000 < 128
            })
            .unwrap_or(false);
        for (k, styles) in self.lexers.iter_mut() {
            if !over.lexers.contains_key(k) {
                for st in styles.iter_mut() {
                    st.bg = None;
                    if dark {
                        st.fg = None;
                    }
                }
            }
        }
        for (k, v) in over.lexers {
            self.lexers.insert(k, v);
        }
        for g in over.globals {
            if let Some(slot) = self.globals.iter_mut().find(|s| s.name == g.name) {
                *slot = g;
            } else {
                self.globals.push(g);
            }
        }
        self
    }

    pub fn global(&self, name: &str) -> Option<&Style> {
        self.globals.iter().find(|s| s.name.eq_ignore_ascii_case(name))
    }

    /// The "Default Style" background, used to decide light vs dark chrome.
    pub fn default_bg(&self) -> u32 {
        self.global("Default Style").and_then(|s| s.bg).unwrap_or(0xFFFFFF)
    }

    #[allow(dead_code)]
    pub fn default_fg(&self) -> u32 {
        self.global("Default Style").and_then(|s| s.fg).unwrap_or(0x000000)
    }

    pub fn is_dark(&self) -> bool {
        let c = self.default_bg();
        let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
        (r * 299 + g * 587 + b * 114) / 1000 < 128
    }
}

/// Convert 0xRRGGBB to Scintilla's 0x00BBGGRR colour.
pub fn rgb_to_sci(c: u32) -> isize {
    let (r, g, b) = ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
    (r | (g << 8) | (b << 16)) as isize
}

/// 0xRRGGBB → NSColor (sRGB).
pub fn ns_color(c: u32) -> objc2::rc::Retained<objc2_app_kit::NSColor> {
    let f = |v: u32| ((v & 0xFF) as f64) / 255.0;
    objc2_app_kit::NSColor::colorWithSRGBRed_green_blue_alpha(f(c >> 16), f(c >> 8), f(c), 1.0)
}

/// NSColor → 0xRRGGBB (converted to sRGB).
pub fn color_from_ns(c: &objc2_app_kit::NSColor) -> Option<u32> {
    let c = c.colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace())?;
    let v = |x: f64| ((x.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    Some((v(c.redComponent()) << 16) | (v(c.greenComponent()) << 8) | v(c.blueComponent()))
}

pub fn theme_names() -> Vec<&'static str> {
    BUNDLED_THEMES.iter().map(|(n, _)| *n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_parses() {
        let t = Theme::default_theme();
        assert!(t.lexers.contains_key("cpp"));
        assert!(t.lexers.contains_key("python"));
        let ds = t.global("Default Style").unwrap();
        assert_eq!(ds.style_id, 32);
        assert_eq!(ds.fg, Some(0));
        assert!(!t.is_dark());
        let kw = t.lexers["cpp"].iter().find(|s| s.name == "INSTRUCTION WORD").unwrap();
        assert_eq!(kw.keyword_class.as_deref(), Some("instre1"));
        assert_eq!(kw.font_style, Some(1));
    }

    #[test]
    fn all_bundled_themes_parse() {
        for (n, x) in BUNDLED_THEMES {
            assert!(Theme::parse(n, x).is_some(), "theme {n} failed");
        }
        assert!(Theme::load("Monokai").is_dark());
        // A language missing from a theme must not keep white backgrounds.
        let t = Theme::load("Monokai");
        let raw = Theme::parse("Monokai", BUNDLED_THEMES.iter().find(|(n, _)| *n == "Monokai").unwrap().1).unwrap();
        for (lexer, styles) in &t.lexers {
            if raw.lexers.contains_key(lexer) {
                continue;
            }
            for s in styles {
                assert_ne!(s.bg, Some(0xFFFFFF), "{} keeps a white background", s.name);
            }
        }
        assert!(Theme::load("DarkModeDefault").is_dark());
    }

    #[test]
    fn colors() {
        assert_eq!(rgb_to_sci(0x112233), 0x332211);
    }
}
