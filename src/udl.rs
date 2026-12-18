//! User Defined Languages (UDL): data model, XML reading/writing and lexer
//! setup — the Rust counterpart of Notepad++'s `UserLangContainer`
//! (PowerEditor/src/Parameters.h), `NppParameters::feedUserLang` /
//! `feedUserSettings` / `feedUserKeywordList` / `feedUserStyles` /
//! `insertUserLang2Tree` (Parameters.cpp) and
//! `ScintillaEditView::setUserLexer` (ScintillaEditView.cpp).
//!
//! The lexer itself is Notepad++'s `LexUser.cxx` (lexer name "user"),
//! compiled from vendor/lexilla.

#![allow(dead_code)]

use crate::scintilla_consts::*;
use crate::sci::Sci;
use crate::styles::rgb_to_sci;
use std::path::Path;

// ---- constants (lexilla/include/SciLexer.h) -------------------------------

pub const SCE_UDL_VERSION_MAJOR: u32 = 2;
pub const SCE_UDL_VERSION_MINOR: u32 = 1;

pub const SCE_USER_KWLIST_COMMENTS: usize = 0;
pub const SCE_USER_KWLIST_NUMBER_PREFIX1: usize = 1;
pub const SCE_USER_KWLIST_NUMBER_PREFIX2: usize = 2;
pub const SCE_USER_KWLIST_NUMBER_EXTRAS1: usize = 3;
pub const SCE_USER_KWLIST_NUMBER_EXTRAS2: usize = 4;
pub const SCE_USER_KWLIST_NUMBER_SUFFIX1: usize = 5;
pub const SCE_USER_KWLIST_NUMBER_SUFFIX2: usize = 6;
pub const SCE_USER_KWLIST_NUMBER_RANGE: usize = 7;
pub const SCE_USER_KWLIST_OPERATORS1: usize = 8;
pub const SCE_USER_KWLIST_OPERATORS2: usize = 9;
pub const SCE_USER_KWLIST_FOLDERS_IN_CODE1_OPEN: usize = 10;
pub const SCE_USER_KWLIST_FOLDERS_IN_CODE1_MIDDLE: usize = 11;
pub const SCE_USER_KWLIST_FOLDERS_IN_CODE1_CLOSE: usize = 12;
pub const SCE_USER_KWLIST_FOLDERS_IN_CODE2_OPEN: usize = 13;
pub const SCE_USER_KWLIST_FOLDERS_IN_CODE2_MIDDLE: usize = 14;
pub const SCE_USER_KWLIST_FOLDERS_IN_CODE2_CLOSE: usize = 15;
pub const SCE_USER_KWLIST_FOLDERS_IN_COMMENT_OPEN: usize = 16;
pub const SCE_USER_KWLIST_FOLDERS_IN_COMMENT_MIDDLE: usize = 17;
pub const SCE_USER_KWLIST_FOLDERS_IN_COMMENT_CLOSE: usize = 18;
pub const SCE_USER_KWLIST_KEYWORDS1: usize = 19;
pub const SCE_USER_KWLIST_KEYWORDS8: usize = 26;
pub const SCE_USER_KWLIST_DELIMITERS: usize = 27;
pub const SCE_USER_KWLIST_TOTAL: usize = 28;

pub const SCE_USER_TOTAL_KEYWORD_GROUPS: usize = 8;

pub const SCE_USER_STYLE_DEFAULT: usize = 0;
pub const SCE_USER_STYLE_COMMENT: usize = 1;
pub const SCE_USER_STYLE_COMMENTLINE: usize = 2;
pub const SCE_USER_STYLE_NUMBER: usize = 3;
pub const SCE_USER_STYLE_KEYWORD1: usize = 4;
pub const SCE_USER_STYLE_OPERATOR: usize = 12;
pub const SCE_USER_STYLE_FOLDER_IN_CODE1: usize = 13;
pub const SCE_USER_STYLE_FOLDER_IN_CODE2: usize = 14;
pub const SCE_USER_STYLE_FOLDER_IN_COMMENT: usize = 15;
pub const SCE_USER_STYLE_DELIMITER1: usize = 16;
pub const SCE_USER_STYLE_DELIMITER2: usize = 17;
pub const SCE_USER_STYLE_DELIMITER3: usize = 18;
pub const SCE_USER_STYLE_IDENTIFIER: usize = 24;
/// Number of styles a UDL stores (0..=23; IDENTIFIER is never stored).
pub const SCE_USER_STYLE_TOTAL_STYLES: usize = SCE_USER_STYLE_IDENTIFIER;

/// `forcePureLC` values (Parameters.h).
pub const PURE_LC_NONE: i32 = 0;
pub const PURE_LC_BOL: i32 = 1;
pub const PURE_LC_WSP: i32 = 2;

/// `decimalSeparator` values (NppConstants.h, enum UdlDecSep).
pub const DECSEP_DOT: i32 = 0;
pub const DECSEP_COMMA: i32 = 1;
pub const DECSEP_BOTH: i32 = 2;

/// Style flags (NppConstants.h).
pub const FONTSTYLE_NONE: u32 = 0;
pub const FONTSTYLE_BOLD: u32 = 1;
pub const FONTSTYLE_ITALIC: u32 = 2;
pub const FONTSTYLE_UNDERLINE: u32 = 4;
pub const COLORSTYLE_FOREGROUND: u32 = 0x01;
pub const COLORSTYLE_BACKGROUND: u32 = 0x02;
pub const COLORSTYLE_ALL: u32 = COLORSTYLE_FOREGROUND | COLORSTYLE_BACKGROUND;

/// Notepad++ keeps at most this many UDLs (NppConstants.h).
pub const NB_MAX_USER_LANG: usize = 30;

/// `max_char` (NppConstants.h): keyword lists must be shorter than this.
const MAX_CHAR: usize = 1024 * 30;

/// Canonical XML names of the keyword lists, indexed by SCE_USER_KWLIST_*
/// (`globalMappper().keywordNameMapper` — the names `insertUserLang2Tree`
/// writes).
pub const KEYWORD_LIST_NAMES: [&str; SCE_USER_KWLIST_TOTAL] = [
    "Comments",
    "Numbers, prefix1",
    "Numbers, prefix2",
    "Numbers, extras1",
    "Numbers, extras2",
    "Numbers, suffix1",
    "Numbers, suffix2",
    "Numbers, range",
    "Operators1",
    "Operators2",
    "Folders in code1, open",
    "Folders in code1, middle",
    "Folders in code1, close",
    "Folders in code2, open",
    "Folders in code2, middle",
    "Folders in code2, close",
    "Folders in comment, open",
    "Folders in comment, middle",
    "Folders in comment, close",
    "Keywords1",
    "Keywords2",
    "Keywords3",
    "Keywords4",
    "Keywords5",
    "Keywords6",
    "Keywords7",
    "Keywords8",
    "Delimiters",
];

/// Keyword list names accepted on input that are not canonical
/// (`globalMappper().keywordIdMapper`: pre-2.0 names and 2.0 aliases).
const KEYWORD_LIST_ALIASES: [(&str, usize); 11] = [
    // pre 2.0
    ("Operators", SCE_USER_KWLIST_OPERATORS1),
    ("Folder+", SCE_USER_KWLIST_FOLDERS_IN_CODE1_OPEN),
    ("Folder-", SCE_USER_KWLIST_FOLDERS_IN_CODE1_CLOSE),
    ("Words1", SCE_USER_KWLIST_KEYWORDS1),
    ("Words2", SCE_USER_KWLIST_KEYWORDS1 + 1),
    ("Words3", SCE_USER_KWLIST_KEYWORDS1 + 2),
    ("Words4", SCE_USER_KWLIST_KEYWORDS1 + 3),
    // 2.0
    ("Numbers, additional", SCE_USER_KWLIST_NUMBER_RANGE),
    ("Numbers, prefixes", SCE_USER_KWLIST_NUMBER_PREFIX2),
    ("Numbers, extras with prefixes", SCE_USER_KWLIST_NUMBER_EXTRAS2),
    ("Numbers, suffixes", SCE_USER_KWLIST_NUMBER_SUFFIX2),
];

/// Keyword lists that `setUserLexer` hands to LexUser as properties rather
/// than through SCI_SETKEYWORDS (`globalMappper().setLexerMapper`).
const KEYWORD_LIST_PROPERTIES: [(usize, &str); 13] = [
    (SCE_USER_KWLIST_COMMENTS, "userDefine.comments"),
    (SCE_USER_KWLIST_NUMBER_PREFIX1, "userDefine.numberPrefix1"),
    (SCE_USER_KWLIST_NUMBER_PREFIX2, "userDefine.numberPrefix2"),
    (SCE_USER_KWLIST_NUMBER_EXTRAS1, "userDefine.numberExtras1"),
    (SCE_USER_KWLIST_NUMBER_EXTRAS2, "userDefine.numberExtras2"),
    (SCE_USER_KWLIST_NUMBER_SUFFIX1, "userDefine.numberSuffix1"),
    (SCE_USER_KWLIST_NUMBER_SUFFIX2, "userDefine.numberSuffix2"),
    (SCE_USER_KWLIST_NUMBER_RANGE, "userDefine.numberRange"),
    (SCE_USER_KWLIST_OPERATORS1, "userDefine.operators1"),
    (SCE_USER_KWLIST_FOLDERS_IN_CODE1_OPEN, "userDefine.foldersInCode1Open"),
    (SCE_USER_KWLIST_FOLDERS_IN_CODE1_MIDDLE, "userDefine.foldersInCode1Middle"),
    (SCE_USER_KWLIST_FOLDERS_IN_CODE1_CLOSE, "userDefine.foldersInCode1Close"),
    (SCE_USER_KWLIST_DELIMITERS, "userDefine.delimiters"),
];

/// Canonical style names, indexed by SCE_USER_STYLE_*
/// (`globalMappper().styleNameMapper`).
pub const STYLE_NAMES: [&str; SCE_USER_STYLE_TOTAL_STYLES] = [
    "DEFAULT",
    "COMMENTS",
    "LINE COMMENTS",
    "NUMBERS",
    "KEYWORDS1",
    "KEYWORDS2",
    "KEYWORDS3",
    "KEYWORDS4",
    "KEYWORDS5",
    "KEYWORDS6",
    "KEYWORDS7",
    "KEYWORDS8",
    "OPERATORS",
    "FOLDER IN CODE1",
    "FOLDER IN CODE2",
    "FOLDER IN COMMENT",
    "DELIMITERS1",
    "DELIMITERS2",
    "DELIMITERS3",
    "DELIMITERS4",
    "DELIMITERS5",
    "DELIMITERS6",
    "DELIMITERS7",
    "DELIMITERS8",
];

/// Pre-2.0 style names (`globalMappper().styleIdMapper`).
const STYLE_ALIASES: [(&str, usize); 13] = [
    ("FOLDEROPEN", SCE_USER_STYLE_FOLDER_IN_CODE1),
    ("FOLDERCLOSE", SCE_USER_STYLE_FOLDER_IN_CODE1),
    ("KEYWORD1", SCE_USER_STYLE_KEYWORD1),
    ("KEYWORD2", SCE_USER_STYLE_KEYWORD1 + 1),
    ("KEYWORD3", SCE_USER_STYLE_KEYWORD1 + 2),
    ("KEYWORD4", SCE_USER_STYLE_KEYWORD1 + 3),
    ("COMMENT", SCE_USER_STYLE_COMMENT),
    ("COMMENT LINE", SCE_USER_STYLE_COMMENTLINE),
    ("NUMBER", SCE_USER_STYLE_NUMBER),
    ("OPERATOR", SCE_USER_STYLE_OPERATOR),
    ("DELIMINER1", SCE_USER_STYLE_DELIMITER1),
    ("DELIMINER2", SCE_USER_STYLE_DELIMITER2),
    ("DELIMINER3", SCE_USER_STYLE_DELIMITER3),
];

/// SCE_USER_KWLIST_* index of a keyword list name (canonical or alias).
pub fn keyword_list_index(name: &str) -> Option<usize> {
    KEYWORD_LIST_NAMES
        .iter()
        .position(|n| *n == name)
        .or_else(|| KEYWORD_LIST_ALIASES.iter().find(|(n, _)| *n == name).map(|(_, i)| *i))
}

/// SCE_USER_STYLE_* id of a style name (canonical or pre-2.0 alias).
pub fn style_id(name: &str) -> Option<usize> {
    STYLE_NAMES
        .iter()
        .position(|n| *n == name)
        .or_else(|| STYLE_ALIASES.iter().find(|(n, _)| *n == name).map(|(_, i)| *i))
}

// ---- data model ------------------------------------------------------------

/// One `<WordsStyle>` of a UDL (Notepad++'s `Style`, as used by UDLs).
/// Colours are 0xRRGGBB, as written in the XML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdlStyle {
    /// Canonical style name (always `STYLE_NAMES[style_id]`).
    pub name: String,
    /// SCE_USER_STYLE_* (0..=23).
    pub style_id: usize,
    /// None = `STYLE_NOT_USED` (attribute missing or invalid).
    pub fg: Option<u32>,
    pub bg: Option<u32>,
    /// COLORSTYLE_* mask: which of fg/bg are applied (default COLORSTYLE_ALL).
    pub color_style: u32,
    /// Empty = not set.
    pub font_name: String,
    /// FONTSTYLE_* mask; None = `STYLE_NOT_USED` (bold/italic/underline untouched).
    pub font_style: Option<u32>,
    /// None = `STYLE_NOT_USED`; Some(0) is written as `fontSize=""`.
    pub font_size: Option<u32>,
    /// SCE_USER_MASK_NESTING_* mask.
    pub nesting: u32,
}

impl UdlStyle {
    /// `StyleArray::addStyler(id, name)`: a style not read from XML —
    /// black on white, everything else unset.
    pub fn new(style_id: usize) -> UdlStyle {
        UdlStyle {
            name: STYLE_NAMES.get(style_id).copied().unwrap_or("").to_string(),
            style_id,
            fg: Some(0x000000),
            bg: Some(0xFFFFFF),
            color_style: COLORSTYLE_ALL,
            font_name: String::new(),
            font_style: None,
            font_size: None,
            nesting: 0,
        }
    }
}

/// A user defined language (`UserLangContainer`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLang {
    pub name: String,
    /// `ext` attribute, split on whitespace (`cutString`).
    pub extensions: Vec<String>,
    /// `udlVersion` attribute as read ("" for pre-2.0 files and new UDLs);
    /// files are always written with "2.1".
    pub udl_version: String,
    /// `darkModeTheme="yes"`.
    pub dark_mode_theme: bool,
    pub case_ignored: bool,
    pub allow_fold_of_comments: bool,
    pub fold_compact: bool,
    /// PURE_LC_NONE / PURE_LC_BOL / PURE_LC_WSP.
    pub force_pure_lc: i32,
    /// DECSEP_DOT / DECSEP_COMMA / DECSEP_BOTH.
    pub decimal_separator: i32,
    /// Raw keyword lists, indexed by SCE_USER_KWLIST_*.
    pub keyword_lists: [String; SCE_USER_KWLIST_TOTAL],
    /// `<Prefix Keywords1..8>`: keywords of the group are prefixes.
    pub is_prefix: [bool; SCE_USER_TOTAL_KEYWORD_GROUPS],
    /// Styles in file order (missing ones appended in id order).
    pub styles: Vec<UdlStyle>,
    /// True until the colours were set from XML or from the theme
    /// (`_isUnset`, see `start_at_theme`).
    pub is_unset: bool,
}

impl UserLang {
    /// A blank container, as `UserLangContainer(name, ext, udlVer, dark)`
    /// creates before the XML is fed into it: no styles yet.
    fn blank(name: &str) -> UserLang {
        UserLang {
            name: name.to_string(),
            extensions: Vec::new(),
            udl_version: String::new(),
            dark_mode_theme: false,
            case_ignored: false,
            allow_fold_of_comments: false,
            fold_compact: false,
            force_pure_lc: PURE_LC_NONE,
            decimal_separator: DECSEP_DOT,
            keyword_lists: Default::default(),
            is_prefix: [false; SCE_USER_TOTAL_KEYWORD_GROUPS],
            styles: Vec::new(),
            is_unset: true,
        }
    }

    /// A new language as the "User Defined Language" dialog creates it
    /// (`UserDefineDialog::UserDefineDialog` + `addUserLangToEnd`): no
    /// extensions, empty keyword lists, styles 0..=23 black on white.
    pub fn new_empty(name: &str) -> UserLang {
        let mut l = UserLang::blank(name);
        l.styles = (0..SCE_USER_STYLE_TOTAL_STYLES).map(UdlStyle::new).collect();
        l
    }

    /// `UserLangContainer::startAtTheme`: the first time a UDL is shown in
    /// the dialog, its styles start at the theme's default colours with a
    /// transparent background.
    pub fn start_at_theme(&mut self, default_fg: u32, default_bg: u32) {
        if !self.is_unset {
            return;
        }
        for st in &mut self.styles {
            st.fg = Some(default_fg);
            st.bg = Some(default_bg);
            st.color_style = COLORSTYLE_FOREGROUND;
        }
        self.is_unset = false;
    }

    /// The `ext` attribute (extensions joined by spaces).
    pub fn ext_string(&self) -> String {
        self.extensions.join(" ")
    }

    pub fn set_ext_string(&mut self, ext: &str) {
        self.extensions = ext.split_whitespace().map(str::to_string).collect();
    }

    /// True if `ext` (with or without its leading dot) is one of the
    /// language's extensions, compared case-insensitively.
    pub fn matches_extension(&self, ext: &str) -> bool {
        let ext = ext.strip_prefix('.').unwrap_or(ext);
        if ext.is_empty() {
            return false;
        }
        let ext = ext.to_lowercase();
        self.extensions.iter().any(|e| e.to_lowercase() == ext)
    }

    /// `getUserDefinedLangNameFromExt` for one language: the file's
    /// extension matches, or the whole file name (when it contains a dot)
    /// is listed as an "extension".
    pub fn matches_file_name(&self, file_name: &str) -> bool {
        let Some(dot) = file_name.rfind('.') else {
            return false;
        };
        if self.matches_extension(&file_name[dot + 1..]) {
            return true;
        }
        let full = file_name.to_lowercase();
        self.extensions.iter().any(|e| e.to_lowercase() == full)
    }

    /// Raw keyword list by its XML name ("Keywords1", "Operators1",
    /// "Comments", "Delimiters", "Folders in code1, open", ...). Pre-2.0
    /// names ("Words1", "Operators", "Folder+") are accepted too.
    /// Unknown names give "".
    pub fn keywords(&self, group: &str) -> &str {
        keyword_list_index(group).map(|i| self.keyword_lists[i].as_str()).unwrap_or("")
    }

    /// Set a keyword list by its XML name; unknown names are ignored.
    pub fn set_keywords(&mut self, group: &str, words: &str) {
        if let Some(i) = keyword_list_index(group) {
            self.keyword_lists[i] = words.to_string();
        }
    }

    pub fn style(&self, style_id: usize) -> Option<&UdlStyle> {
        self.styles.iter().find(|s| s.style_id == style_id)
    }

    pub fn style_mut(&mut self, style_id: usize) -> Option<&mut UdlStyle> {
        self.styles.iter_mut().find(|s| s.style_id == style_id)
    }

    // ---- XML writing (insertUserLang2Tree) ---------------------------------

    /// A complete Notepad++ UDL document (`exportUDLToFile`) holding this
    /// language.
    pub fn to_xml(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<NotepadPlus>\n");
        self.write_user_lang(&mut out, "    ");
        out.push_str("</NotepadPlus>\n");
        out
    }

    /// `insertUserLang2Tree`: one `<UserLang>` element, indented by `ind`.
    pub fn write_user_lang(&self, out: &mut String, ind: &str) {
        let i2 = format!("{ind}    ");
        let i3 = format!("{ind}        ");
        let yn = |b: bool| if b { "yes" } else { "no" };

        out.push_str(&format!(
            "{ind}<UserLang name=\"{}\" ext=\"{}\"",
            esc_attr(&self.name),
            esc_attr(&self.ext_string())
        ));
        if self.dark_mode_theme {
            out.push_str(" darkModeTheme=\"yes\"");
        }
        out.push_str(&format!(" udlVersion=\"{SCE_UDL_VERSION_MAJOR}.{SCE_UDL_VERSION_MINOR}\">\n"));

        out.push_str(&format!("{i2}<Settings>\n"));
        out.push_str(&format!(
            "{i3}<Global caseIgnored=\"{}\" allowFoldOfComments=\"{}\" foldCompact=\"{}\" forcePureLC=\"{}\" decimalSeparator=\"{}\" />\n",
            yn(self.case_ignored),
            yn(self.allow_fold_of_comments),
            yn(self.fold_compact),
            self.force_pure_lc,
            self.decimal_separator
        ));
        out.push_str(&format!("{i3}<Prefix"));
        for (i, p) in self.is_prefix.iter().enumerate() {
            out.push_str(&format!(" Keywords{}=\"{}\"", i + 1, yn(*p)));
        }
        out.push_str(" />\n");
        out.push_str(&format!("{i2}</Settings>\n"));

        out.push_str(&format!("{i2}<KeywordLists>\n"));
        for (i, name) in KEYWORD_LIST_NAMES.iter().enumerate() {
            let words = &self.keyword_lists[i];
            if words.is_empty() {
                out.push_str(&format!("{i3}<Keywords name=\"{}\" />\n", esc_attr(name)));
            } else {
                out.push_str(&format!(
                    "{i3}<Keywords name=\"{}\">{}</Keywords>\n",
                    esc_attr(name),
                    esc_text(words)
                ));
            }
        }
        out.push_str(&format!("{i2}</KeywordLists>\n"));

        out.push_str(&format!("{i2}<Styles>\n"));
        for st in &self.styles {
            out.push_str(&format!("{i3}<WordsStyle name=\"{}\"", esc_attr(&st.name)));
            // RGBHEX(STYLE_NOT_USED) prints as FFFFFF.
            out.push_str(&format!(" fgColor=\"{:06X}\"", st.fg.unwrap_or(0xFFFFFF) & 0xFFFFFF));
            out.push_str(&format!(" bgColor=\"{:06X}\"", st.bg.unwrap_or(0xFFFFFF) & 0xFFFFFF));
            if st.color_style != COLORSTYLE_ALL {
                out.push_str(&format!(" colorStyle=\"{}\"", st.color_style));
            }
            if !st.font_name.is_empty() {
                out.push_str(&format!(" fontName=\"{}\"", esc_attr(&st.font_name)));
            }
            out.push_str(&format!(" fontStyle=\"{}\"", st.font_style.unwrap_or(0)));
            match st.font_size {
                None => {}
                Some(0) => out.push_str(" fontSize=\"\""),
                Some(n) => out.push_str(&format!(" fontSize=\"{n}\"")),
            }
            out.push_str(&format!(" nesting=\"{}\" />\n", st.nesting));
        }
        out.push_str(&format!("{i2}</Styles>\n"));
        out.push_str(&format!("{ind}</UserLang>\n"));
    }

    // ---- lexer setup (setUserLexer) ----------------------------------------

    /// Numeric id LexUser uses to cache this language's parsed keyword
    /// vectors (`userDefine.udlName`; Notepad++ passes the address of the
    /// name string). A stable 31-bit hash of the name.
    pub fn lexer_udl_id(&self) -> u32 {
        let mut h: u32 = 0x811C_9DC5;
        for b in self.name.bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        (h & 0x7FFF_FFFF).max(1)
    }

    /// The `userDefine.*` (and "fold") properties `setUserLexer` sets, in
    /// the order it sets them — except `userDefine.currentBufferID`, which
    /// depends on the document (see `apply_with_buffer_id`).
    pub fn lexer_properties(&self) -> Vec<(String, String)> {
        let b = |v: bool| if v { "1" } else { "0" }.to_string();
        let mut props: Vec<(String, String)> = vec![
            ("fold".into(), "1".into()),
            ("userDefine.isCaseIgnored".into(), b(self.case_ignored)),
            ("userDefine.allowFoldOfComments".into(), b(self.allow_fold_of_comments)),
            ("userDefine.foldCompact".into(), b(self.fold_compact)),
        ];
        for (i, p) in self.is_prefix.iter().enumerate() {
            props.push((format!("userDefine.prefixKeywords{}", i + 1), b(*p)));
        }
        for i in 0..SCE_USER_KWLIST_TOTAL {
            if let Some((_, key)) = KEYWORD_LIST_PROPERTIES.iter().find(|(k, _)| *k == i) {
                props.push((key.to_string(), self.keyword_lists[i].clone()));
            }
        }
        props.push(("userDefine.forcePureLC".into(), self.force_pure_lc.to_string()));
        props.push(("userDefine.decimalSeparator".into(), self.decimal_separator.to_string()));
        props.push(("userDefine.udlName".into(), self.lexer_udl_id().to_string()));
        for st in &self.styles {
            props.push((format!("userDefine.nesting.{:02}", st.style_id), st.nesting.to_string()));
        }
        props
    }

    /// The SCI_SETKEYWORDS calls `setUserLexer` makes: (keyword set index,
    /// encoded list). The lists not handed over as properties —
    /// Operators2, Folders in code2 open/middle/close, Folders in comment
    /// open/middle/close, Keywords1..8 — become sets 0..=14 (LexUser's
    /// `kwLists`), with quoted multi-part keywords encoded by
    /// `encode_keyword_list`.
    pub fn lexer_keyword_lists(&self) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        for i in 0..SCE_USER_KWLIST_TOTAL {
            if KEYWORD_LIST_PROPERTIES.iter().any(|(k, _)| *k == i) {
                continue;
            }
            out.push((out.len(), encode_keyword_list(&self.keyword_lists[i])));
        }
        out
    }

    /// `setUserLexer`: select LexUser and hand it the settings and keyword
    /// lists of this language (styles: see `apply_styles`). The document
    /// pointer stands in for Notepad++'s buffer id.
    pub fn apply(&self, sci: &Sci) {
        let doc = sci.call(SCI_GETDOCPOINTER) as usize;
        self.apply_with_buffer_id(sci, doc);
    }

    /// `apply` with an explicit buffer id (`userDefine.currentBufferID`,
    /// the key of LexUser's per-document nesting state).
    pub fn apply_with_buffer_id(&self, sci: &Sci, buffer_id: usize) {
        sci.set_lexer("user");
        for (k, v) in self.lexer_properties() {
            sci.set_property(&k, &v);
        }
        for (i, words) in self.lexer_keyword_lists() {
            sci.set_keywords(i, &words);
        }
        // LexUser reads it with atoi(): keep it a positive int.
        sci.set_property("userDefine.currentBufferID", &(buffer_id & 0x7FFF_FFFF).to_string());
    }

    /// The style part of `setUserLexer` (`setStyle` → `setSpecialStyle`
    /// for each UDL style). Colours are 0xRRGGBB. Where a style's
    /// colorStyle leaves fg or bg "transparent" (or the colour is unset),
    /// the theme default is used — what Notepad++ gets from
    /// SCI_STYLECLEARALL before calling setUserLexer.
    pub fn apply_styles(&self, sci: &Sci, default_fg: u32, default_bg: u32) {
        // Styles LexUser emits but the UDL does not define (IDENTIFIER)
        // keep the default colours.
        sci.style_fore(SCE_USER_STYLE_IDENTIFIER, rgb_to_sci(default_fg));
        sci.style_back(SCE_USER_STYLE_IDENTIFIER, rgb_to_sci(default_bg));
        for st in &self.styles {
            let id = st.style_id;
            let fg = if st.color_style & COLORSTYLE_FOREGROUND != 0 { st.fg.unwrap_or(default_fg) } else { default_fg };
            let bg = if st.color_style & COLORSTYLE_BACKGROUND != 0 { st.bg.unwrap_or(default_bg) } else { default_bg };
            sci.style_fore(id, rgb_to_sci(fg));
            sci.style_back(id, rgb_to_sci(bg));
            if !st.font_name.is_empty() {
                sci.style_set_font(id, &st.font_name);
            }
            if let Some(fs) = st.font_style {
                sci.send(SCI_STYLESETBOLD, id, (fs & FONTSTYLE_BOLD != 0) as isize);
                sci.send(SCI_STYLESETITALIC, id, (fs & FONTSTYLE_ITALIC != 0) as isize);
                sci.send(SCI_STYLESETUNDERLINE, id, (fs & FONTSTYLE_UNDERLINE != 0) as isize);
            }
            if let Some(size) = st.font_size {
                if size > 0 {
                    sci.send(SCI_STYLESETSIZE, id, size as isize);
                }
            }
        }
    }
}

/// The transformation `setUserLexer` applies to keyword lists sent with
/// SCI_SETKEYWORDS: double/single quotes group a multi-part keyword whose
/// inner whitespace runs become one '\v' (double quotes) or '\b' (single
/// quotes); quotes are removed; `\"`, `\'` and `\\` are unescaped.
///
/// Bytes >= 0x80 are treated as non-whitespace (Notepad++ compares a signed
/// `char`, which drops UTF-8 bytes inside quotes).
pub fn encode_keyword_list(words: &str) -> String {
    let s = words.as_bytes();
    let at = |j: usize| -> u8 { s.get(j).copied().unwrap_or(0) };
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut in_double = false;
    let mut in_single = false;
    let mut non_ws_found = false;
    let mut j = 0;
    while j < s.len() && out.len() < MAX_CHAR - 1 {
        let c = s[j];
        if !in_single && c == b'"' {
            in_double = !in_double;
            j += 1;
            continue;
        }
        if !in_double && c == b'\'' {
            in_single = !in_single;
            j += 1;
            continue;
        }
        if c == b'\\' && matches!(at(j + 1), b'"' | b'\'' | b'\\') {
            j += 1;
            out.push(s[j]);
            j += 1;
            continue;
        }
        if in_double || in_single {
            if c > b' ' {
                out.push(c);
                non_ws_found = true;
            } else if non_ws_found && j > 0 && at(j - 1) != b'"' && at(j + 1) != b'"' && at(j + 1) > b' ' {
                out.push(if in_double { 0x0B } else { 0x08 });
            }
        } else {
            out.push(c);
        }
        j += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---- XML reading (feedUserLang & co) ----------------------------------------

/// Parse a Notepad++ UDL document (`<NotepadPlus><UserLang .../>...`).
/// Entries without a name, or missing their Settings, KeywordLists or Styles
/// node, are skipped, as Notepad++ does.
pub fn parse(xml: &str) -> Result<Vec<UserLang>, String> {
    let xml = xml.strip_prefix('\u{FEFF}').unwrap_or(xml);
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(xml, opts).map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if root.tag_name().name() != "NotepadPlus" {
        return Err(format!("root element is <{}>, not <NotepadPlus>", root.tag_name().name()));
    }
    Ok(root
        .children()
        .filter(|n| n.has_tag_name("UserLang"))
        .filter_map(feed_user_lang)
        .collect())
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

/// `getBoolAttribute`: "yes" / "no", anything else is false.
fn bool_attr(n: roxmltree::Node, name: &str) -> bool {
    n.attribute(name) == Some("yes")
}

/// pugixml's `as_int(default)`: leading whitespace, sign, "0x" hex or
/// decimal digits; trailing garbage ignored; saturating.
fn int_attr(n: roxmltree::Node, name: &str, default: i64) -> i64 {
    match n.attribute(name) {
        None => default,
        Some(v) => pugi_as_int(v),
    }
}

fn pugi_as_int(v: &str) -> i64 {
    let s = v.trim_start();
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let (radix, digits) = if s.len() > 1 && (s.starts_with("0x") || s.starts_with("0X")) {
        (16, &s[2..])
    } else {
        (10, s)
    };
    let mut val: i64 = 0;
    for c in digits.chars() {
        match c.to_digit(radix) {
            Some(d) => val = (val * radix as i64 + d as i64).min(1 << 40),
            None => break,
        }
    }
    let val = if neg { -val } else { val };
    val.clamp(i32::MIN as i64, i32::MAX as i64)
}

/// `hexStrVal` + the RGB swap of `StyleArray::addStyler`: None for
/// STYLE_NOT_USED (-1, i.e. unparsable).
fn color_attr(n: roxmltree::Node, name: &str) -> Option<u32> {
    let v = n.attribute(name)?;
    if v.is_empty() {
        return Some(0);
    }
    // strtol(str, &end, 16) with *end required to be '\0'.
    let s = v.trim_start();
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let s = if s.len() > 2 && (s.starts_with("0x") || s.starts_with("0X")) { &s[2..] } else { s };
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut val: i64 = 0;
    for b in s.bytes() {
        val = (val * 16 + (b as char).to_digit(16).unwrap() as i64).min(i64::MAX / 32);
    }
    let val = if neg { -val } else { val };
    let as_int = val as i32; // strtol's long narrowed to int
    if as_int == -1 {
        return None;
    }
    Some(as_int as u32 & 0xFFFFFF)
}

/// Text of the first child node, as pugixml (without parse_ws_pcdata) sees
/// it: whitespace-only text is no node at all.
fn first_child_value(n: roxmltree::Node) -> Option<String> {
    let c = n.first_child()?;
    if !c.is_text() {
        return None;
    }
    let t = c.text().unwrap_or("");
    if t.chars().all(|ch| matches!(ch, ' ' | '\t' | '\r' | '\n')) {
        return None;
    }
    Some(t.to_string())
}

fn feed_user_lang(node: roxmltree::Node) -> Option<UserLang> {
    let name = node.attribute("name").unwrap_or("");
    if name.is_empty() {
        return None;
    }
    let mut lang = UserLang::blank(name);
    lang.set_ext_string(node.attribute("ext").unwrap_or(""));
    lang.udl_version = node.attribute("udlVersion").unwrap_or("").to_string();
    lang.dark_mode_theme = bool_attr(node, "darkModeTheme");

    feed_user_settings(&mut lang, child(node, "Settings")?);
    feed_user_keyword_list(&mut lang, child(node, "KeywordLists")?);
    feed_user_styles(&mut lang, child(node, "Styles")?);

    // Styles that were not read from the file get default values.
    for id in 0..SCE_USER_STYLE_TOTAL_STYLES {
        if lang.style(id).is_none() {
            lang.styles.push(UdlStyle::new(id));
        }
    }
    lang.is_unset = false;
    Some(lang)
}

fn feed_user_settings(lang: &mut UserLang, settings: roxmltree::Node) {
    if let Some(g) = child(settings, "Global") {
        lang.case_ignored = bool_attr(g, "caseIgnored");
        lang.allow_fold_of_comments = bool_attr(g, "allowFoldOfComments");
        lang.force_pure_lc = int_attr(g, "forcePureLC", 0) as i32;
        lang.decimal_separator = int_attr(g, "decimalSeparator", 0) as i32;
        lang.fold_compact = bool_attr(g, "foldCompact");
    }
    if let Some(p) = child(settings, "Prefix") {
        if lang.udl_version == "2.1" || lang.udl_version == "2.0" {
            for i in 0..SCE_USER_TOTAL_KEYWORD_GROUPS {
                lang.is_prefix[i] = bool_attr(p, KEYWORD_LIST_NAMES[SCE_USER_KWLIST_KEYWORDS1 + i]);
            }
        } else {
            // pre 2.0
            for i in 0..4 {
                lang.is_prefix[i] = bool_attr(p, &format!("words{}", i + 1));
            }
        }
    }
}

fn feed_user_keyword_list(lang: &mut UserLang, lists: roxmltree::Node) {
    for kw in lists.children().filter(|n| n.has_tag_name("Keywords")) {
        let name = kw.attribute("name").unwrap_or("");
        let Some(kwl) = first_child_value(kw) else { continue };
        if lang.udl_version.is_empty() && name == "Delimiters" {
            // pre 2.0: six single characters (open/close of 3 delimiters)
            lang.keyword_lists[SCE_USER_KWLIST_DELIMITERS] = convert_pre20_delimiters(&kwl);
        } else if name == "Comment" {
            lang.keyword_lists[SCE_USER_KWLIST_COMMENTS] = convert_pre20_comment(&kwl);
        } else if let Some(id) = keyword_list_index(name) {
            lang.keyword_lists[id] = if kwl.len() < MAX_CHAR {
                kwl
            } else {
                "imported string too long, needs to be < max_char(30720)".to_string()
            };
        }
    }
}

/// Pre-2.0 `<Keywords name="Delimiters">` ("abcdef": open1 open2 open3
/// close1 close2 close3, '0' = none) to the 2.0 encoding.
fn convert_pre20_delimiters(kwl: &str) -> String {
    let c: Vec<char> = kwl.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('0');
    let mut t = String::new();
    let put = |t: &mut String, ch: char| {
        if ch != '0' {
            t.push(ch);
        }
    };
    t.push_str("00");
    put(&mut t, at(0));
    t.push_str(" 01");
    t.push_str(" 02");
    put(&mut t, at(3));
    t.push_str(" 03");
    put(&mut t, at(1));
    t.push_str(" 04");
    t.push_str(" 05");
    put(&mut t, at(4));
    t.push_str(" 06");
    put(&mut t, at(2));
    t.push_str(" 07");
    t.push_str(" 08");
    put(&mut t, at(5));
    t.push_str(" 09 10 11 12 13 14 15 16 17 18 19 20 21 22 23");
    t
}

/// Pre-2.0 `<Keywords name="Comment">` ("0" line comment, "1"/"2"
/// block open/close prefixes) to the 2.0 encoding.
fn convert_pre20_comment(kwl: &str) -> String {
    let mut t = format!(" {kwl}");
    let mut pos = t.find(" 0");
    while let Some(p) = pos {
        t.replace_range(p..p + 2, " 00");
        pos = t[p + 1..].find(" 0").map(|q| q + p + 1);
    }
    while let Some(p) = t.find(" 1") {
        t.replace_range(p..p + 2, " 03");
    }
    while let Some(p) = t.find(" 2") {
        t.replace_range(p..p + 2, " 04");
    }
    t.push_str(" 01 02");
    if t.starts_with(' ') {
        t.remove(0);
    }
    t
}

fn feed_user_styles(lang: &mut UserLang, styles: roxmltree::Node) {
    for n in styles.children().filter(|n| n.has_tag_name("WordsStyle")) {
        let name = n.attribute("name").unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let Some(id) = style_id(name) else { continue };
        if id >= SCE_USER_STYLE_TOTAL_STYLES || lang.style(id).is_some() {
            continue;
        }
        let opt_u32 = |v: i64| if v < 0 { None } else { Some(v as u32) };
        lang.styles.push(UdlStyle {
            name: STYLE_NAMES[id].to_string(),
            style_id: id,
            fg: color_attr(n, "fgColor"),
            bg: color_attr(n, "bgColor"),
            color_style: int_attr(n, "colorStyle", COLORSTYLE_ALL as i64) as u32,
            font_name: n.attribute("fontName").unwrap_or("").to_string(),
            font_style: opt_u32(int_attr(n, "fontStyle", -1)),
            font_size: opt_u32(int_attr(n, "fontSize", -1)),
            nesting: int_attr(n, "nesting", 0) as u32,
        });
    }
}

// ---- loading ----------------------------------------------------------------

/// All UDLs: the preinstalled ones embedded in the binary, then every
/// `*.xml` of `user_dir` (in file name order). A language whose name was
/// already loaded replaces the earlier one in place.
pub fn load_all(user_dir: Option<&Path>) -> Vec<UserLang> {
    let mut langs: Vec<UserLang> = Vec::new();
    let add = |found: Vec<UserLang>, langs: &mut Vec<UserLang>| {
        for l in found {
            match langs.iter_mut().find(|x| x.name == l.name) {
                Some(slot) => *slot = l,
                None => langs.push(l),
            }
        }
    };

    let mut embedded: Vec<(&str, &[u8])> = crate::embedded::list("userDefineLangs")
        .filter(|(n, _)| n.to_ascii_lowercase().ends_with(".xml"))
        .collect();
    embedded.sort_by(|a, b| a.0.cmp(b.0));
    for (_, bytes) in embedded {
        if let Ok(found) = parse(&String::from_utf8_lossy(bytes)) {
            add(found, &mut langs);
        }
    }

    if let Some(dir) = user_dir {
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.is_file()
                            && p.extension().map(|e| e.eq_ignore_ascii_case("xml")).unwrap_or(false)
                    })
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        for f in files {
            if let Ok(bytes) = std::fs::read(&f) {
                if let Ok(found) = parse(&String::from_utf8_lossy(&bytes)) {
                    add(found, &mut langs);
                }
            }
        }
    }
    langs
}

/// `getUserDefinedLangNameFromExt`: the UDL for a file name, preferring one
/// whose dark-mode flag matches `dark_mode`; otherwise the last match.
pub fn find_for_file<'a>(langs: &'a [UserLang], file_name: &str, dark_mode: bool) -> Option<&'a UserLang> {
    let mut matched = None;
    for l in langs {
        if l.matches_file_name(file_name) {
            matched = Some(l);
            if l.dark_mode_theme == dark_mode {
                return Some(l);
            }
        }
    }
    matched
}

pub fn find_by_name<'a>(langs: &'a [UserLang], name: &str) -> Option<&'a UserLang> {
    langs.iter().find(|l| l.name == name)
}

// ---- XML escaping -------------------------------------------------------------

/// Characters XML 1.0 cannot carry at all (not even as references).
fn xml_forbidden(c: char) -> bool {
    (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r')
}

fn esc_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '\r' => o.push_str("&#13;"),
            c if xml_forbidden(c) => {}
            c => o.push(c),
        }
    }
    o
}

fn esc_attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\t' => o.push_str("&#9;"),
            '\n' => o.push_str("&#10;"),
            '\r' => o.push_str("&#13;"),
            c if xml_forbidden(c) => {}
            c => o.push(c),
        }
    }
    o
}

// ---- tests ------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn embedded_langs() -> Vec<UserLang> {
        let mut v = Vec::new();
        for (name, bytes) in crate::embedded::list("userDefineLangs") {
            let langs = parse(std::str::from_utf8(bytes).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
            v.extend(langs);
        }
        v
    }

    #[test]
    fn udl_parse_embedded_markdown() {
        let langs = embedded_langs();
        assert_eq!(langs.len(), 2);
        let light = find_by_name(&langs, "Markdown (preinstalled)").unwrap();
        let dark = find_by_name(&langs, "Markdown (preinstalled dark mode)").unwrap();
        assert!(!light.dark_mode_theme);
        assert!(dark.dark_mode_theme);
        for l in [light, dark] {
            assert_eq!(l.extensions, vec!["md", "markdown"]);
            assert_eq!(l.udl_version, "2.1");
            assert!(l.case_ignored);
            assert!(!l.allow_fold_of_comments);
            assert!(!l.fold_compact);
            assert_eq!(l.force_pure_lc, 2);
            assert_eq!(l.decimal_separator, 0);
            assert_eq!(l.is_prefix, [true, true, true, true, true, true, true, false]);
            assert_eq!(l.keywords("Comments"), "00# 01 02((EOL)) 03<!-- 04-->");
            assert_eq!(l.keywords("Numbers, suffix1"), ".");
            assert_eq!(l.keywords("Operators2"), "- + :- :-- :--- :");
            assert_eq!(l.keywords("Keywords2"), "==== ----");
            assert_eq!(l.keywords("Keywords8"), "");
            assert!(l.keywords("Operators1").starts_with("< > \\< \\> \\\\ \\`"));
            assert!(l.keywords("Delimiters").starts_with("00![ 00[ 01\\ 02] 02] 03``` 03`"));
            assert_eq!(l.styles.len(), 24);
            for (i, st) in l.styles.iter().enumerate() {
                assert_eq!(st.style_id, i);
                assert_eq!(st.name, STYLE_NAMES[i]);
            }
            assert!(l.matches_extension("MD"));
            assert!(l.matches_extension(".markdown"));
            assert!(!l.matches_extension("txt"));
            assert!(!l.is_unset);
        }
        let d = light.style(SCE_USER_STYLE_DEFAULT).unwrap();
        assert_eq!((d.fg, d.bg, d.color_style, d.font_style, d.font_size), (Some(0x333333), Some(0xFFFFFF), 0, Some(0), None));
        let c = light.style(SCE_USER_STYLE_COMMENT).unwrap();
        assert_eq!((c.fg, c.color_style, c.font_style), (Some(0x808080), 1, Some(2)));
        assert_eq!(light.style(SCE_USER_STYLE_DELIMITER1 + 3).unwrap().nesting, 65600);
        assert_eq!(light.style(SCE_USER_STYLE_DELIMITER1 + 4).unwrap().nesting, 32800);

        assert_eq!(find_for_file(&langs, "README.md", false).unwrap().name, light.name);
        assert_eq!(find_for_file(&langs, "README.md", true).unwrap().name, dark.name);
        assert!(find_for_file(&langs, "README.txt", true).is_none());
    }

    #[test]
    fn udl_round_trip_embedded() {
        for l in embedded_langs() {
            let xml = l.to_xml();
            let back = parse(&xml).unwrap();
            assert_eq!(back.len(), 1);
            assert_eq!(back[0], l, "round trip of {}\n{xml}", l.name);
            assert_eq!(back[0].to_xml(), xml);
        }
    }

    const HAND_WRITTEN: &str = r#"<?xml version="1.0" encoding="UTF-8" ?>
<NotepadPlus>
    <UserLang name="Test &amp; &quot;Lang&quot;" ext="tst TEST2  foo.cfg" udlVersion="2.1">
        <Settings>
            <Global caseIgnored="no" allowFoldOfComments="yes" foldCompact="yes" forcePureLC="1" decimalSeparator="2" />
            <Prefix Keywords1="no" Keywords2="yes" Keywords3="no" Keywords4="no" Keywords5="no" Keywords6="no" Keywords7="no" Keywords8="yes" />
        </Settings>
        <KeywordLists>
            <Keywords name="Comments">00// 01\ 02((EOL)) 03/* 04*/</Keywords>
            <Keywords name="Numbers, prefix1">0x</Keywords>
            <Keywords name="Numbers, prefix2">0b</Keywords>
            <Keywords name="Numbers, extras1">A B C D E F</Keywords>
            <Keywords name="Numbers, extras2">_</Keywords>
            <Keywords name="Numbers, suffix1">L</Keywords>
            <Keywords name="Numbers, suffix2">u</Keywords>
            <Keywords name="Numbers, range">..</Keywords>
            <Keywords name="Operators1">+ - * / &lt; &gt; &amp;</Keywords>
            <Keywords name="Operators2">:: -&gt;</Keywords>
            <Keywords name="Folders in code1, open">{</Keywords>
            <Keywords name="Folders in code1, middle">else</Keywords>
            <Keywords name="Folders in code1, close">}</Keywords>
            <Keywords name="Folders in code2, open">begin "if then"</Keywords>
            <Keywords name="Folders in code2, middle">elif</Keywords>
            <Keywords name="Folders in code2, close">end</Keywords>
            <Keywords name="Folders in comment, open">region</Keywords>
            <Keywords name="Folders in comment, middle">mid</Keywords>
            <Keywords name="Folders in comment, close">endregion</Keywords>
            <Keywords name="Keywords1">if else "else if" while</Keywords>
            <Keywords name="Keywords2">'end   of' \"q\" a\\b</Keywords>
            <Keywords name="Keywords3">k3</Keywords>
            <Keywords name="Keywords4">k4</Keywords>
            <Keywords name="Keywords5">k5</Keywords>
            <Keywords name="Keywords6">k6</Keywords>
            <Keywords name="Keywords7">k7</Keywords>
            <Keywords name="Keywords8">k8 ünïcödé "ä ö"</Keywords>
            <Keywords name="Delimiters">00&quot; 01\ 02&quot; 03' 04 05' 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20 21 22 23</Keywords>
        </KeywordLists>
        <Styles>
            <WordsStyle name="DEFAULT" fgColor="000000" bgColor="FFFFFF" fontName="Menlo" fontStyle="0" fontSize="12" nesting="0" />
            <WordsStyle name="COMMENTS" fgColor="008000" bgColor="FFFFFF" colorStyle="1" fontStyle="2" nesting="0" />
            <WordsStyle name="KEYWORDS1" fgColor="0000FF" bgColor="FFFFFF" fontStyle="1" fontSize="" nesting="0" />
            <WordsStyle name="DELIMITERS1" fgColor="808080" bgColor="FFFF00" colorStyle="2" fontStyle="4" nesting="1027" />
        </Styles>
    </UserLang>
</NotepadPlus>
"#;

    #[test]
    fn udl_hand_written_all_groups() {
        let langs = parse(HAND_WRITTEN).unwrap();
        assert_eq!(langs.len(), 1);
        let l = &langs[0];
        assert_eq!(l.name, "Test & \"Lang\"");
        assert_eq!(l.extensions, vec!["tst", "TEST2", "foo.cfg"]);
        assert!(l.matches_extension("test2"));
        assert!(l.matches_file_name("x.TST"));
        assert!(l.matches_file_name("foo.cfg"));
        assert!(!l.matches_file_name("bar.cfg"));
        assert!(!l.case_ignored && l.allow_fold_of_comments && l.fold_compact);
        assert_eq!((l.force_pure_lc, l.decimal_separator), (PURE_LC_BOL, DECSEP_BOTH));
        assert_eq!(l.is_prefix, [false, true, false, false, false, false, false, true]);
        let expect: [&str; SCE_USER_KWLIST_TOTAL] = [
            "00// 01\\ 02((EOL)) 03/* 04*/",
            "0x",
            "0b",
            "A B C D E F",
            "_",
            "L",
            "u",
            "..",
            "+ - * / < > &",
            ":: ->",
            "{",
            "else",
            "}",
            "begin \"if then\"",
            "elif",
            "end",
            "region",
            "mid",
            "endregion",
            "if else \"else if\" while",
            "'end   of' \\\"q\\\" a\\\\b",
            "k3",
            "k4",
            "k5",
            "k6",
            "k7",
            "k8 ünïcödé \"ä ö\"",
            "00\" 01\\ 02\" 03' 04 05' 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20 21 22 23",
        ];
        for (i, name) in KEYWORD_LIST_NAMES.iter().enumerate() {
            assert_eq!(l.keywords(name), expect[i], "{name}");
        }
        // Pre-2.0 aliases resolve to the same lists.
        assert_eq!(l.keywords("Words1"), l.keywords("Keywords1"));
        assert_eq!(l.keywords("Operators"), l.keywords("Operators1"));
        assert_eq!(l.keywords("Folder+"), "{");
        assert_eq!(l.keywords("nope"), "");

        // Styles: file order, then missing ones in id order.
        assert_eq!(l.styles.len(), 24);
        let ids: Vec<usize> = l.styles.iter().map(|s| s.style_id).collect();
        assert_eq!(&ids[..4], &[0, 1, 4, 16]);
        let d = l.style(0).unwrap();
        assert_eq!((d.font_name.as_str(), d.font_size, d.color_style), ("Menlo", Some(12), COLORSTYLE_ALL));
        assert_eq!(l.style(4).unwrap().font_size, Some(0));
        let d1 = l.style(16).unwrap();
        assert_eq!((d1.fg, d1.bg, d1.color_style, d1.font_style, d1.nesting), (Some(0x808080), Some(0xFFFF00), 2, Some(4), 1027));
        let missing = l.style(SCE_USER_STYLE_NUMBER).unwrap();
        assert_eq!(*missing, UdlStyle::new(SCE_USER_STYLE_NUMBER));

        // Round trip.
        let xml = l.to_xml();
        let back = parse(&xml).unwrap();
        // Unset fontStyle is written as "0", so compare after one normalisation.
        let again = parse(&back[0].to_xml()).unwrap();
        assert_eq!(back, again);
        assert_eq!(back[0].keyword_lists, l.keyword_lists);
        assert_eq!(back[0].name, l.name);
        assert_eq!(back[0].is_prefix, l.is_prefix);
        assert_eq!(&back[0].styles[..4], &l.styles[..4]);
    }

    #[test]
    fn udl_lexer_keyword_lists() {
        let l = &parse(HAND_WRITTEN).unwrap()[0];
        let lists = l.lexer_keyword_lists();
        let expect: Vec<(usize, &str)> = vec![
            (0, ":: ->"),                       // Operators2
            (1, "begin if\x0Bthen"),           // Folders in code2, open
            (2, "elif"),
            (3, "end"),
            (4, "region"),                      // Folders in comment, open
            (5, "mid"),
            (6, "endregion"),
            (7, "if else else\x0Bif while"),   // Keywords1
            (8, "end\x08of \"q\" a\\b"),        // Keywords2
            (9, "k3"),
            (10, "k4"),
            (11, "k5"),
            (12, "k6"),
            (13, "k7"),
            (14, "k8 ünïcödé ä\x0Bö"),         // Keywords8
        ];
        let got: Vec<(usize, &str)> = lists.iter().map(|(i, s)| (*i, s.as_str())).collect();
        assert_eq!(got, expect);

        // Markdown: the 15 lists with their exact strings.
        let md = parse(crate::embedded::text("userDefineLangs/markdown._preinstalled.udl.xml").unwrap()).unwrap();
        let lists = md[0].lexer_keyword_lists();
        assert_eq!(lists.len(), 15);
        assert_eq!(lists[0], (0, "- + :- :-- :--- :".to_string()));
        assert_eq!(lists[7].1, md[0].keywords("Keywords1"));
        assert_eq!(lists[14], (14, String::new()));
    }

    #[test]
    fn udl_lexer_properties() {
        let l = &parse(HAND_WRITTEN).unwrap()[0];
        let props = l.lexer_properties();
        let get = |k: &str| props.iter().find(|(p, _)| p == k).map(|(_, v)| v.as_str());
        assert_eq!(&props[0], &("fold".to_string(), "1".to_string()));
        assert_eq!(get("userDefine.isCaseIgnored"), Some("0"));
        assert_eq!(get("userDefine.allowFoldOfComments"), Some("1"));
        assert_eq!(get("userDefine.foldCompact"), Some("1"));
        assert_eq!(get("userDefine.prefixKeywords1"), Some("0"));
        assert_eq!(get("userDefine.prefixKeywords2"), Some("1"));
        assert_eq!(get("userDefine.prefixKeywords8"), Some("1"));
        assert_eq!(get("userDefine.comments"), Some("00// 01\\ 02((EOL)) 03/* 04*/"));
        assert_eq!(get("userDefine.numberPrefix1"), Some("0x"));
        assert_eq!(get("userDefine.numberPrefix2"), Some("0b"));
        assert_eq!(get("userDefine.numberExtras1"), Some("A B C D E F"));
        assert_eq!(get("userDefine.numberExtras2"), Some("_"));
        assert_eq!(get("userDefine.numberSuffix1"), Some("L"));
        assert_eq!(get("userDefine.numberSuffix2"), Some("u"));
        assert_eq!(get("userDefine.numberRange"), Some(".."));
        assert_eq!(get("userDefine.operators1"), Some("+ - * / < > &"));
        assert_eq!(get("userDefine.foldersInCode1Open"), Some("{"));
        assert_eq!(get("userDefine.foldersInCode1Middle"), Some("else"));
        assert_eq!(get("userDefine.foldersInCode1Close"), Some("}"));
        assert_eq!(
            get("userDefine.delimiters"),
            Some("00\" 01\\ 02\" 03' 04 05' 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20 21 22 23")
        );
        assert_eq!(get("userDefine.forcePureLC"), Some("1"));
        assert_eq!(get("userDefine.decimalSeparator"), Some("2"));
        assert_eq!(get("userDefine.udlName"), Some(l.lexer_udl_id().to_string().as_str()));
        assert_eq!(get("userDefine.nesting.16"), Some("1027"));
        assert_eq!(get("userDefine.nesting.00"), Some("0"));
        assert_eq!(props.iter().filter(|(k, _)| k.starts_with("userDefine.nesting.")).count(), 24);
        // 4 + 8 prefixes + 13 lists + pureLC + decSep + udlName + 24 nesting
        assert_eq!(props.len(), 4 + 8 + 13 + 3 + 24);
    }

    #[test]
    fn udl_encode_keyword_list_quirks() {
        assert_eq!(encode_keyword_list("a b"), "a b");
        assert_eq!(encode_keyword_list("\"a  b\" c"), "a\x0Bb c");
        assert_eq!(encode_keyword_list("'a b'"), "a\x08b");
        assert_eq!(encode_keyword_list("\"a\" \" b\""), "a b");
        assert_eq!(encode_keyword_list("\\' \\\" \\\\ \\x"), "' \" \\ \\x");
        assert_eq!(encode_keyword_list("\"it's\""), "it's");
        assert_eq!(encode_keyword_list(""), "");
    }

    #[test]
    fn udl_new_empty_and_theme() {
        let mut l = UserLang::new_empty("My Lang");
        assert_eq!(l.name, "My Lang");
        assert!(l.extensions.is_empty());
        assert_eq!(l.styles.len(), 24);
        assert!(l.keyword_lists.iter().all(String::is_empty));
        assert!(l.is_unset);
        l.set_keywords("Keywords3", "foo bar");
        l.set_ext_string("ml  mli");
        assert_eq!(l.keywords("Keywords3"), "foo bar");
        assert_eq!(l.ext_string(), "ml mli");
        l.start_at_theme(0x112233, 0x445566);
        assert!(!l.is_unset);
        assert!(l.styles.iter().all(|s| s.fg == Some(0x112233) && s.bg == Some(0x445566) && s.color_style == COLORSTYLE_FOREGROUND));
        let back = parse(&l.to_xml()).unwrap();
        assert_eq!(back[0].keywords("Keywords3"), "foo bar");
        assert_eq!(back[0].styles[5].fg, Some(0x112233));
        assert_eq!(back[0].styles[5].color_style, COLORSTYLE_FOREGROUND);
    }

    #[test]
    fn udl_pre20_format() {
        let xml = r#"<NotepadPlus>
  <UserLang name="Old" ext="old">
    <Settings>
      <Global caseIgnored="yes" />
      <TreatAsSymbol comment="no" commentLine="no" />
      <Prefix words1="yes" words2="no" words3="yes" words4="no" />
    </Settings>
    <KeywordLists>
      <Keywords name="Delimiters">"'0"'0</Keywords>
      <Keywords name="Folder+">{</Keywords>
      <Keywords name="Folder-">}</Keywords>
      <Keywords name="Operators">+ -</Keywords>
      <Keywords name="Comment">1/* 2*/ 0//</Keywords>
      <Keywords name="Words1">if then</Keywords>
      <Keywords name="Words4">w4</Keywords>
    </KeywordLists>
    <Styles>
      <WordsStyle name="FOLDEROPEN" fgColor="FF0000" bgColor="FFFFFF" fontStyle="1" />
      <WordsStyle name="FOLDERCLOSE" fgColor="00FF00" bgColor="FFFFFF" fontStyle="1" />
      <WordsStyle name="KEYWORD1" fgColor="0000ff" bgColor="zz" />
    </Styles>
  </UserLang>
  <UserLang ext="nameless"><Settings/><KeywordLists/><Styles/></UserLang>
  <UserLang name="NoStyles"><Settings/><KeywordLists/></UserLang>
</NotepadPlus>"#;
        let langs = parse(xml).unwrap();
        assert_eq!(langs.len(), 1);
        let l = &langs[0];
        assert_eq!(l.is_prefix[..4], [true, false, true, false]);
        assert_eq!(l.keywords("Delimiters"), "00\" 01 02\" 03' 04 05' 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20 21 22 23");
        assert_eq!(l.keywords("Comments"), "03/* 04*/ 00// 01 02");
        assert_eq!(l.keywords("Folders in code1, open"), "{");
        assert_eq!(l.keywords("Folders in code1, close"), "}");
        assert_eq!(l.keywords("Operators1"), "+ -");
        assert_eq!(l.keywords("Keywords1"), "if then");
        assert_eq!(l.keywords("Keywords4"), "w4");
        // FOLDERCLOSE maps to the same style as FOLDEROPEN: first one wins.
        assert_eq!(l.style(SCE_USER_STYLE_FOLDER_IN_CODE1).unwrap().fg, Some(0xFF0000));
        let k1 = l.style(SCE_USER_STYLE_KEYWORD1).unwrap();
        assert_eq!((k1.fg, k1.bg, k1.font_style), (Some(0x0000FF), None, None));
        assert_eq!(l.styles.len(), 24);
    }

    #[test]
    fn udl_load_all_user_dir_overrides() {
        let dir = std::env::temp_dir().join(format!("udl_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut over = UserLang::new_empty("Markdown (preinstalled)");
        over.set_ext_string("mdx");
        std::fs::write(dir.join("a.xml"), over.to_xml()).unwrap();
        std::fs::write(dir.join("b.xml"), UserLang::new_empty("Extra").to_xml()).unwrap();
        std::fs::write(dir.join("c.txt"), UserLang::new_empty("Ignored").to_xml()).unwrap();
        std::fs::write(dir.join("d.xml"), "not xml").unwrap();
        let langs = load_all(Some(&dir));
        std::fs::remove_dir_all(&dir).ok();
        let names: Vec<&str> = langs.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["Markdown (preinstalled)", "Markdown (preinstalled dark mode)", "Extra"]);
        assert_eq!(langs[0].extensions, vec!["mdx"]);
        assert_eq!(load_all(None).len(), 2);
    }
}
