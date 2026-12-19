//! API auto-completion, word completion and function call tips — port of
//! Notepad++ `AutoCompletion.cpp/.h` and `FunctionCallTip.cpp/.h`.
//!
//! The API files (`autoCompletion/<lang>.xml`) are embedded in the binary.
//! Everything that does not need Scintilla (parsing, keyword filtering,
//! word collection, call-context detection, call-tip formatting, close tag
//! detection) is pure and unit tested; [`AutoCompleter`] is the thin layer
//! that talks to Scintilla.
#![allow(dead_code)]

use crate::sci::Sci;
use crate::scintilla_consts::*;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, CString};
use std::sync::{Arc, Mutex, OnceLock};

// ---------------------------------------------------------------------------
// Constants (AutoCompletion.cpp)
// ---------------------------------------------------------------------------

/// Image id registered for function keywords (`func="yes"`).
pub const FUNC_IMG_ID: i32 = 1000;
/// Image id registered for other keywords.
pub const BOX_IMG_ID: i32 = 1001;
/// Separator between a list entry and its image id (SCI_AUTOCSETTYPESEPARATOR).
pub const TYPE_SEPARATOR: char = '\x1E';
/// Separator between list entries (SCI_AUTOCSETSEPARATOR).
pub const LIST_SEPARATOR: char = ' ';

/// Buffer sizes of the original (words/prefixes this long are ignored).
const WORD_BUF_SIZE: usize = 256;
const TAG_MAX_LEN: usize = 256;
const CALLTIP_LINE_MAX: usize = 256;
const WORD_TO_CARET_MAX: usize = 64;

/// Characters that end a word collected from the document
/// (`[^ \t\n\r.,;:"(){}=<>'+!?\[\]]+` in `getWordArray`).
const WORD_DELIMITERS: &[u8] = b" \t\n\r.,;:\"(){}=<>'+!?[]";

/// HTML void elements: no close tag is generated for them (getCloseTag).
const HTML_VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "keygen", "link", "meta", "param",
    "source", "track", "wbr", "!doctype",
];

// ---------------------------------------------------------------------------
// Options (NppGUI auto-completion preferences)
// ---------------------------------------------------------------------------

/// `NppGUI::AutocStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoMode {
    /// autoc_none
    Off,
    /// autoc_func — function (API) completion only
    Func,
    /// autoc_word — words of the current document only
    Word,
    /// autoc_both — functions and words (Notepad++ default)
    Both,
}

/// Auto-completion preferences, mirroring the NppGUI fields
/// (`_autocStatus`, `_autocFromLen`, `_autocIgnoreNumbers`, `_funcParams`,
/// `_autocBrief`, `_autocInsertSelectedUseENTER/TAB`,
/// `_matchedPairConf._doHtmlXmlTag`).
#[derive(Clone, Debug)]
pub struct AutoCompleteOptions {
    /// Enable auto-completion on each input (default `Both`).
    pub mode: AutoMode,
    /// "From Nth character" (default 1).
    pub from_nth_char: usize,
    /// Ignore numbers: no document-word completion when the typed word is all digits (default true).
    pub ignore_numbers: bool,
    /// Function parameters hint on input (default true).
    pub func_params_hint: bool,
    /// "Make auto-completion list brief" (default false): only matching keywords are listed.
    pub brief: bool,
    /// Insert the selection with ENTER (default true).
    pub insert_with_enter: bool,
    /// Insert the selection with TAB (default true).
    pub insert_with_tab: bool,
    /// Auto-insert html/xml close tag (default false).
    pub auto_close_html_xml_tag: bool,
}

impl Default for AutoCompleteOptions {
    fn default() -> Self {
        AutoCompleteOptions {
            mode: AutoMode::Both,
            from_nth_char: 1,
            ignore_numbers: true,
            func_params_hint: true,
            brief: false,
            insert_with_enter: true,
            insert_with_tab: true,
            auto_close_html_xml_tag: false,
        }
    }
}

// ---------------------------------------------------------------------------
// API file lookup and parsing
// ---------------------------------------------------------------------------

/// Embedded path of the API file for a language name (our `LangInfo.name`,
/// e.g. "cpp", "javascript.js", or a user defined language name).
///
/// Notepad++ (`AutoCompletion::getApiFileName`) uses
/// `autoCompletion\<_langNameInfoArray[lang]._langName>.xml`, except that
/// L_JAVASCRIPT ("javascript.js") is mapped to L_JS_EMBEDDED ("javascript").
/// User defined / external languages use their own name. The Windows file
/// system is case-insensitive (e.g. "baanc" -> "BaanC.xml"), so is the lookup.
pub fn api_file_for_lang(lang: &str) -> Option<&'static str> {
    let name = match lang {
        "javascript.js" => "javascript",
        "" => return None,
        other => other,
    };
    let want = format!("autoCompletion/{name}.xml");
    crate::embedded::FILES
        .iter()
        .find(|(p, _)| p.eq_ignore_ascii_case(&want))
        .map(|(p, _)| *p)
}

/// `<Environment>` of an API file (with Notepad++ defaults).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub ignore_case: bool,
    pub start_func: u8,
    pub stop_func: u8,
    pub param_separator: u8,
    pub terminal: u8,
    pub additional_word_char: String,
}

impl Default for Environment {
    fn default() -> Self {
        Environment {
            ignore_case: true,
            start_func: b'(',
            stop_func: b')',
            param_separator: b',',
            terminal: b';',
            additional_word_char: String::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Overload {
    pub ret_val: String,
    pub descr: String,
    pub params: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct KeyWord {
    pub name: String,
    /// Raw value of the `func` attribute (None when absent).
    pub func: Option<String>,
    pub overloads: Vec<Overload>,
}

/// A parsed `autoCompletion/*.xml` file.
#[derive(Clone, Debug)]
pub struct ApiLang {
    pub language: String,
    pub env: Environment,
    pub keywords: Vec<KeyWord>,
    /// Sorted list entries "name\x1E<image id>" (`_keyWordArray`).
    entries: Vec<String>,
    entry_set: HashSet<String>,
    /// Length of the longest keyword name (`_keyWordMaxLen`).
    max_len: usize,
}

/// Result of [`ApiLang::find_call_context`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallContext {
    /// Function name as typed in the document.
    pub func: String,
    /// Index of the parameter the caret is in (0 based).
    pub param: usize,
    /// Byte offset of the start-function char (e.g. '(') in the given text.
    pub open_paren: usize,
}

/// Result of [`ApiLang::call_tip`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallTip {
    /// Text for SCI_CALLTIPSHOW ("\x01n of m\x02" arrows when overloaded).
    pub text: String,
    /// Byte range to pass to SCI_CALLTIPSETHLT, if a parameter is highlighted.
    pub highlight: Option<(usize, usize)>,
    /// Overload actually shown (may differ from the requested one when the
    /// current parameter does not exist in it).
    pub overload: usize,
    pub overload_count: usize,
}

fn attr_first_byte(node: roxmltree::Node, name: &str) -> Option<u8> {
    node.attribute(name).and_then(|v| v.as_bytes().first().copied())
}

/// Sort like `sortInsensitive` (toupper comparison).
fn sort_insensitive(v: &mut [String]) {
    v.sort_by(|a, b| {
        a.bytes()
            .map(|c| c.to_ascii_uppercase())
            .cmp(b.bytes().map(|c| c.to_ascii_uppercase()))
    });
}

fn sort_words(v: &mut [String], ignore_case: bool) {
    if ignore_case {
        sort_insensitive(v);
    } else {
        v.sort();
    }
}

fn names_equal(a: &str, b: &str, ignore_case: bool) -> bool {
    if ignore_case {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

fn entry_name(entry: &str) -> &str {
    entry.split(TYPE_SEPARATOR).next().unwrap_or(entry)
}

impl ApiLang {
    /// Parse an API file. Returns None when it is not a valid
    /// `<NotepadPlus><AutoComplete><KeyWord …>` file (as `setLanguage` does).
    pub fn parse(xml: &str) -> Option<ApiLang> {
        let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc = roxmltree::Document::parse_with_options(xml, opts).ok()?;
        let root = doc.root_element();
        if root.tag_name().name() != "NotepadPlus" {
            return None;
        }
        let auto = root.children().find(|n| n.is_element() && n.has_tag_name("AutoComplete"))?;
        let kw_nodes: Vec<_> =
            auto.children().filter(|n| n.is_element() && n.has_tag_name("KeyWord")).collect();
        if kw_nodes.is_empty() {
            return None;
        }

        let mut env = Environment::default();
        if let Some(e) = auto.children().find(|n| n.is_element() && n.has_tag_name("Environment")) {
            if e.attribute("ignoreCase") == Some("no") {
                env.ignore_case = false;
            }
            if let Some(c) = attr_first_byte(e, "startFunc") {
                env.start_func = c;
            }
            if let Some(c) = attr_first_byte(e, "stopFunc") {
                env.stop_func = c;
            }
            if let Some(c) = attr_first_byte(e, "paramSeparator") {
                env.param_separator = c;
            }
            if let Some(c) = attr_first_byte(e, "terminal") {
                env.terminal = c;
            }
            if let Some(v) = e.attribute("additionalWordChar") {
                if !v.is_empty() {
                    env.additional_word_char = v.to_string();
                }
            }
        }

        let mut keywords = Vec::new();
        for kw in kw_nodes {
            let Some(name) = kw.attribute("name") else { continue };
            let mut overloads = Vec::new();
            for ov in kw.children().filter(|n| n.is_element() && n.has_tag_name("Overload")) {
                let Some(ret_val) = ov.attribute("retVal") else { continue };
                let params = ov
                    .children()
                    .filter(|n| n.is_element() && n.has_tag_name("Param"))
                    .filter_map(|p| p.attribute("name").map(str::to_string))
                    .collect();
                overloads.push(Overload {
                    ret_val: ret_val.to_string(),
                    descr: ov.attribute("descr").unwrap_or("").to_string(),
                    params,
                });
            }
            keywords.push(KeyWord {
                name: name.to_string(),
                func: kw.attribute("func").map(str::to_string),
                overloads,
            });
        }

        let mut entries = Vec::new();
        let mut max_len = 0;
        for kw in &keywords {
            if kw.name.is_empty() {
                continue;
            }
            let id = if kw.func.as_deref() == Some("yes") { FUNC_IMG_ID } else { BOX_IMG_ID };
            entries.push(format!("{}{TYPE_SEPARATOR}{id}", kw.name));
            max_len = max_len.max(kw.name.len());
        }
        sort_words(&mut entries, env.ignore_case);
        let entry_set = entries.iter().cloned().collect();

        let language = auto.attribute("language").unwrap_or("").to_string();
        Some(ApiLang { language, env, keywords, entries, entry_set, max_len })
    }

    /// All keyword names, sorted as Notepad++ sorts them.
    pub fn keyword_names(&self) -> Vec<String> {
        self.entries.iter().map(|e| entry_name(e).to_string()).collect()
    }

    /// Keywords starting with `prefix` (honouring `ignoreCase`), sorted.
    pub fn completions(&self, prefix: &str) -> Vec<String> {
        self.completion_entries(prefix).into_iter().map(|e| entry_name(&e).to_string()).collect()
    }

    /// Like [`completions`](Self::completions) but with the "\x1E<image id>" suffix.
    pub fn completion_entries(&self, prefix: &str) -> Vec<String> {
        let p = prefix.as_bytes();
        self.entries
            .iter()
            .filter(|e| {
                let n = entry_name(e).as_bytes();
                n.len() >= p.len()
                    && if self.env.ignore_case {
                        n[..p.len()].eq_ignore_ascii_case(p)
                    } else {
                        &n[..p.len()] == p
                    }
            })
            .cloned()
            .collect()
    }

    /// The whole keyword list as given to SCI_AUTOCSHOW in non-brief
    /// function completion (`_keyWords`).
    pub fn full_list(&self) -> String {
        self.entries.join(" ")
    }

    pub fn max_keyword_len(&self) -> usize {
        self.max_len
    }

    /// The list entry of a document word: "word\x1E1001" / "word\x1E1000"
    /// when it is a keyword, else the word itself (`getWordArray`).
    fn entry_for_word(&self, w: &str) -> String {
        let boxed = format!("{w}{TYPE_SEPARATOR}{BOX_IMG_ID}");
        if self.entry_set.contains(&boxed) {
            return boxed;
        }
        let func = format!("{w}{TYPE_SEPARATOR}{FUNC_IMG_ID}");
        if self.entry_set.contains(&func) {
            return func;
        }
        w.to_string()
    }

    fn is_word_char(&self, c: u8) -> bool {
        c.is_ascii_alphanumeric() || c == b'_' || self.env.additional_word_char.as_bytes().contains(&c)
    }

    /// Find the function whose parameter list the caret is in
    /// (`FunctionCallTip::getCursorFunction`). `text_before_caret` is the
    /// current line up to the caret. String literals are skipped, nested
    /// calls and parenthesised expressions are handled with a stack, the
    /// terminal char resets everything.
    pub fn find_call_context(&self, text_before_caret: &str) -> Option<CallContext> {
        let b = text_before_caret.as_bytes();
        let offset = b.len();
        if offset < 2 {
            return None; // need name and separator
        }

        // Tokenize: (start, len, is_identifier)
        let mut tokens: Vec<(usize, usize, bool)> = Vec::new();
        let mut i = 0;
        while i < offset {
            let ch = b[i];
            if self.is_word_char(ch) {
                let begin = i;
                while i < offset && self.is_word_char(b[i]) {
                    i += 1;
                }
                tokens.push((begin, i - begin, true));
                continue;
            }
            match ch {
                b' ' | b'\t' | b'\n' | b'\r' => {}
                b'"' | b'\'' => {
                    // skipStringLiteral: index of the closing quote (or offset)
                    let quote = ch;
                    i += 1;
                    while i < offset && b[i] != quote {
                        if b[i] == b'\\' && i + 1 < offset {
                            i += 1;
                        }
                        i += 1;
                    }
                }
                _ => tokens.push((i, 1, false)),
            }
            i += 1;
        }

        #[derive(Clone, Copy)]
        struct Values {
            last_ident: isize,
            last_func_ident: isize,
            param: usize,
            paren: usize,
        }
        const NONE: Values = Values { last_ident: -1, last_func_ident: -1, param: 0, paren: 0 };

        let env = &self.env;
        let mut stack: Vec<Values> = Vec::new();
        let mut cur = NONE;
        for (idx, &(start, _len, is_ident)) in tokens.iter().enumerate() {
            let idx = idx as isize;
            if is_ident {
                cur.last_ident = idx;
                continue;
            }
            let c = b[start];
            if c == env.start_func {
                stack.push(cur);
                if idx > 0 && cur.last_ident == idx - 1 {
                    // identifier right before '(' => function call
                    cur.last_func_ident = cur.last_ident;
                    cur.param = 0;
                    cur.paren = start;
                } else {
                    // some expression like "( x + y() )"
                    cur.last_func_ident = -1;
                }
            } else if c == env.param_separator && cur.last_func_ident > -1 {
                cur.param += 1;
            } else if c == env.stop_func {
                cur = stack.pop().unwrap_or(NONE);
            } else if c == env.terminal {
                stack.clear();
                cur = NONE;
            }
        }

        // Not directly in a function: pop until one is found.
        while cur.last_func_ident == -1 {
            cur = stack.pop()?;
        }
        let (start, len, _) = tokens[cur.last_func_ident as usize];
        Some(CallContext {
            func: text_before_caret[start..start + len].to_string(),
            param: cur.param,
            open_paren: cur.paren,
        })
    }

    /// The `func="yes"` keyword named `func` (`FunctionCallTip::loadFunction`):
    /// the first keyword with that name and a `func` attribute; a name match
    /// whose `func` is not "yes" aborts the lookup.
    pub fn find_function(&self, func: &str) -> Option<&KeyWord> {
        for kw in &self.keywords {
            if !names_equal(&kw.name, func, self.env.ignore_case) {
                continue;
            }
            match kw.func.as_deref() {
                Some("yes") => return Some(kw),
                Some(_) => return None,
                None => continue,
            }
        }
        None
    }

    /// Build the call tip of `func` (`FunctionCallTip::showCalltip`).
    /// `func` is written as given (Notepad++ shows the name as typed).
    pub fn call_tip(&self, func: &str, overload: usize, param: usize) -> Option<CallTip> {
        let kw = self.find_function(func)?;
        let n = kw.overloads.len();
        if n == 0 {
            return None;
        }
        let mut cur = if overload < n { overload } else { 0 };
        // If the current param exceeds the overload, pick the first one that fits.
        if param >= kw.overloads[cur].params.len() + 1 {
            if let Some(i) = kw.overloads.iter().position(|o| param < o.params.len() + 1) {
                cur = i;
            }
        }
        let ov = &kw.overloads[cur];
        let env = &self.env;

        let mut text = String::new();
        if n > 1 {
            text.push_str(&format!("\x01{} of {}\x02", cur + 1, n));
        }
        text.push_str(&ov.ret_val);
        text.push(' ');
        text.push_str(func);
        text.push(' ');
        text.push(env.start_func as char);
        let mut highlight = None;
        for (i, p) in ov.params.iter().enumerate() {
            if i == param && !p.is_empty() {
                highlight = Some((text.len(), text.len() + p.len()));
            }
            text.push_str(p);
            if i + 1 < ov.params.len() {
                text.push(env.param_separator as char);
                text.push(' ');
            }
        }
        text.push(env.stop_func as char);
        if !ov.descr.is_empty() {
            text.push('\n');
            text.push_str(&ov.descr);
        }
        Some(CallTip { text, highlight, overload: cur, overload_count: n })
    }
}

/// Load (and cache) the API of a language. None when the language has no
/// API file or the file is not a valid API file.
pub fn load_api(lang: &str) -> Option<Arc<ApiLang>> {
    let path = api_file_for_lang(lang)?;
    static CACHE: OnceLock<Mutex<HashMap<&'static str, Option<Arc<ApiLang>>>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().ok()?;
    cache
        .entry(path)
        .or_insert_with(|| crate::embedded::text(path).and_then(ApiLang::parse).map(Arc::new))
        .clone()
}

// ---------------------------------------------------------------------------
// Pure helpers: document words, close tags
// ---------------------------------------------------------------------------

/// Scintilla's default word characters.
fn is_sci_word_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80
}

/// Words of the document beginning with `prefix` and at least one char
/// longer (`getWordArray`: regex `\<prefix[^ \t\n\r.,;:"(){}=<>'+!?\[\]]+`
/// with SCFIND_WORDSTART), in order of appearance, without duplicates and
/// without `exclude` (the word being typed). Words of 256+ bytes are skipped.
pub fn collect_document_words(doc: &[u8], prefix: &str, exclude: Option<&str>, match_case: bool) -> Vec<String> {
    let p = prefix.as_bytes();
    let n = doc.len();
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    if p.is_empty() {
        return out;
    }
    let mut i = 0;
    while i + p.len() < n {
        let at_word_start = is_sci_word_char(doc[i]) && (i == 0 || !is_sci_word_char(doc[i - 1]));
        let prefix_ok = at_word_start && {
            let s = &doc[i..i + p.len()];
            if match_case {
                s == p
            } else {
                s.eq_ignore_ascii_case(p)
            }
        };
        if prefix_ok {
            let mut e = i + p.len();
            while e < n && !WORD_DELIMITERS.contains(&doc[e]) {
                e += 1;
            }
            if e > i + p.len() {
                if e - i < WORD_BUF_SIZE {
                    let w = String::from_utf8_lossy(&doc[i..e]).into_owned();
                    if exclude != Some(w.as_str()) && seen.insert(w.clone()) {
                        out.push(w);
                    }
                }
                i = e;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The close tag to insert after typing '>' in HTML/XML
/// (`AutoCompletion::getCloseTag`). `text_before_caret` ends with the '>'
/// just typed. Returns e.g. `"</div>"`; None for `<br>`-like void elements
/// (HTML only), self-closing tags `<a/>`, closing tags `</a>`, comments,
/// processing instructions `<?..?>`, `<>` and `-->`.
pub fn close_tag_for(text_before_caret: &str, is_xml: bool) -> Option<String> {
    let b = text_before_caret.as_bytes();
    let n = b.len();
    let prev = if n >= 2 { b[n - 2] } else { 0 };
    let prevprev = if n >= 3 { b[n - 3] } else { 0 };
    if prevprev == b'-' && prev == b'-' {
        return None; // "-->"
    }
    if prev == b'/' {
        return None; // "<toto/>" and "<toto arg="0" />"
    }
    // Backward search of "<[^\s>]*" from the caret.
    let start = b.iter().rposition(|&c| c == b'<')?;
    let mut end = start + 1;
    while end < n && !matches!(b[end], b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C | b'>') {
        end += 1;
    }
    let found_len = end - start;
    if found_len < 2 {
        return None; // "<>"
    }
    if found_len > TAG_MAX_LEN - 2 {
        return None;
    }
    let tag = &b[start..end];
    if tag[1] == b'/' || tag[1] == b'?' || tag.starts_with(b"<!--") {
        return None;
    }
    if !is_xml {
        let head = &tag[1..];
        for void in HTML_VOID_TAGS {
            let v = void.as_bytes();
            // strnicmp(tagHead + 1, tag, strlen(tag)): prefix comparison
            if head.len() >= v.len() && head[..v.len()].eq_ignore_ascii_case(v) {
                return None;
            }
        }
    }
    Some(format!("</{}>", String::from_utf8_lossy(&tag[1..])))
}

// ---------------------------------------------------------------------------
// XPM images of the list (AutoCompletion.cpp)
// ---------------------------------------------------------------------------

static XPM_FN: &[&str] = &[
    "16 16 36 1 ",
    "u c None",
    "  c #131313",
    ". c #252525",
    "X c #161616",
    "o c #202020",
    "O c #393939",
    "+ c #242424",
    "@ c #282828",
    "# c #4E4E4E",
    "$ c #343434",
    "% c #5B5B5B",
    "& c #5F5F5F",
    "* c #626262",
    "= c #404040",
    "- c #686868",
    "; c #434343",
    ": c #464646",
    "> c #484848",
    ", c #494949",
    "< c #515151",
    "1 c #929292",
    "2 c #9B9B9B",
    "3 c #636363",
    "4 c #656565",
    "5 c #AFAFAF",
    "6 c #B7B7B7",
    "7 c #757575",
    "8 c #CDCDCD",
    "9 c #858585",
    "0 c #868686",
    "q c #DDDDDD",
    "w c #E1E1E1",
    "e c #E9E9E9",
    "r c #EEEEEE",
    "t c #959595",
    "y c #F6F6F6",
    "uuuuuuuuuuuuuuuu",
    "uuuuu5o.:uuuuuuu",
    "uuuu8 $:.0uuuuuu",
    "uuuu2 uuuuuuuuuu",
    "uuu6$ 46uuuuuuuu",
    "uuuO   Ouuuuuuuu",
    "uuuu;#uuuuuuuuuu",
    "uuuu##u& 3uu<+uu",
    "uuuu#;0.@X0, >uu",
    "uuuu+>uuuoo >uuu",
    "uuuu >uuu* =uuuu",
    "uuuu 2uu, Xotuuu",
    "uuu# 4u< >9 %ouu",
    "u:,#X0uO>uu1 $ u",
    "u- +7uuuuuuuuuuu",
    "uuuuuuuuuuuuuuuu",
];

static XPM_FN_DARK: &[&str] = &[
    "16 16 36 1 ",
    "u c None",
    "  c #ECECEC",
    ". c #DADADA",
    "X c #E9E9E9",
    "o c #DFDFDF",
    "O c #C6C6C6",
    "+ c #DBDBDB",
    "@ c #D7D7D7",
    "# c #B1B1B1",
    "$ c #CBCBCB",
    "% c #A4A4A4",
    "& c #A0A0A0",
    "* c #9D9D9D",
    "= c #404040",
    "- c #BFBFBF",
    "; c #BCBCBC",
    ": c #B9B9B9",
    "> c #B7B7B7",
    ", c #494949",
    "< c #B6B6B6",
    "1 c #6D6D6D",
    "2 c #646464",
    "3 c #9C9C9C",
    "4 c #9A9A9A",
    "5 c #505050",
    "6 c #484848",
    "7 c #8A8A8A",
    "8 c #323232",
    "9 c #7A7A7A",
    "0 c #797979",
    "q c #222222",
    "w c #1E1E1E",
    "e c #161616",
    "r c #111111",
    "t c #6A6A6A",
    "y c #090909",
    "uuuuuuuuuuuuuuuu",
    "uuuuu5o.:uuuuuuu",
    "uuuu8 $:.0uuuuuu",
    "uuuu2 uuuuuuuuuu",
    "uuu6$ 46uuuuuuuu",
    "uuuO   Ouuuuuuuu",
    "uuuu;#uuuuuuuuuu",
    "uuuu##u& 3uu<+uu",
    "uuuu#;0.@X0, >uu",
    "uuuu+>uuuoo >uuu",
    "uuuu >uuu* =uuuu",
    "uuuu 2uu, Xotuuu",
    "uuu# 4u< >9 %ouu",
    "u:,#X0uO>uu1 $ u",
    "u- +7uuuuuuuuuuu",
    "uuuuuuuuuuuuuuuu",
];

static XPM_BOX: &[&str] = &[
    "16 16 33 1 ",
    "r c None",
    "  c #000000",
    ". c #030303",
    "X c #101010",
    "o c #181818",
    "O c #202020",
    "+ c #282828",
    "@ c #191919",
    "# c #222222",
    "$ c #252525",
    "% c #484848",
    "& c #505050",
    "* c #606060",
    "= c #444444",
    "- c #474747",
    "; c #505050",
    ": c #535353",
    "> c #565656",
    ", c #979797",
    "< c #9A9A9A",
    "1 c #9F9F9F",
    "2 c #A7A7A7",
    "3 c #AFAFAF",
    "4 c #B7B7B7",
    "5 c #757575",
    "6 c #767676",
    "7 c #787878",
    "8 c #818181",
    "9 c #D7D7D7",
    "0 c #DFDFDF",
    "q c #E7E7E7",
    "w c #EFEFEF",
    "e c #979797",
    "rrrrrrrrrrrrrrrr",
    "rrrrrrrrrrrrrrrr",
    "rrre4;$  *rrrrrr",
    "r4@ $-rr6;X rrrr",
    "r1oX>rrrrr5+  rr",
    "r1*r%OrrrXO*&;rr",
    "r1*rrr==%rrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r3o<rrr$rrr8$;rr",
    "rr7#%rr$rr #;rrr",
    "rrrr,o.$.%:rrrrr",
    "rrrrrr7*7rrrrrrr",
    "rrrrrrrrrrrrrrrr",
];

static XPM_BOX_DARK: &[&str] = &[
    "16 16 33 1 ",
    "r c None",
    "  c #FFFFFF",
    ". c #FCFCFC",
    "X c #EFEFEF",
    "o c #E7E7E7",
    "O c #DFDFDF",
    "+ c #D7D7D7",
    "@ c #E6E6E6",
    "# c #DDDDDD",
    "$ c #DADADA",
    "% c #B7B7B7",
    "& c #AFAFAF",
    "* c #9F9F9F",
    "= c #BBBBBB",
    "- c #B8B8B8",
    "; c #AFAFAF",
    ": c #ACACAC",
    "> c #A9A9A9",
    ", c #686868",
    "< c #656565",
    "1 c #606060",
    "2 c #585858",
    "3 c #505050",
    "4 c #484848",
    "5 c #8A8A8A",
    "6 c #898989",
    "7 c #878787",
    "8 c #7E7E7E",
    "9 c #282828",
    "0 c #202020",
    "q c #181818",
    "w c #101010",
    "e c #686868",
    "rrrrrrrrrrrrrrrr",
    "rrrrrrrrrrrrrrrr",
    "rrre4;$  *rrrrrr",
    "r4@ $-rr6;X rrrr",
    "r1oX>rrrrr5+  rr",
    "r1*r%OrrrXO*&;rr",
    "r1*rrr==%rrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r1*rrrr$rrrr1;rr",
    "r3o<rrr$rrr8$;rr",
    "rr7#%rr$rr #;rrr",
    "rrrr,o.$.%:rrrrr",
    "rrrrrr7*7rrrrrrr",
    "rrrrrrrrrrrrrrrr",
];

/// SCI_REGISTERIMAGE with an XPM given as an array of lines (char**);
/// Scintilla copies the image immediately.
fn register_xpm(sci: &Sci, id: i32, xpm: &[&str]) {
    let lines: Vec<CString> = xpm.iter().map(|l| CString::new(*l).unwrap_or_default()).collect();
    let ptrs: Vec<*const c_char> = lines.iter().map(|c| c.as_ptr()).collect();
    sci.send(SCI_REGISTERIMAGE, id as usize, ptrs.as_ptr() as isize);
}

// ---------------------------------------------------------------------------
// Scintilla layer
// ---------------------------------------------------------------------------

/// `AutoCompletion::AutocompleteType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AutocType {
    Func,
    FuncAndWord,
    FuncBrief,
    Word,
}

/// FunctionCallTip state.
#[derive(Default, Debug)]
struct TipState {
    func: Option<String>,
    overload: usize,
    param: usize,
    cur_pos: usize,
    start_pos: usize,
    self_activated: bool,
}

/// Per-view auto-completion state (one per Scintilla view, like
/// `_autoCompleteMain` / `_autoCompleteSub`).
pub struct AutoCompleter {
    lang: String,
    api: Option<Arc<ApiLang>>,
    tip: TipState,
    dark: bool,
}

impl Default for AutoCompleter {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoCompleter {
    pub fn new() -> Self {
        AutoCompleter { lang: "normal".into(), api: None, tip: TipState::default(), dark: false }
    }

    /// Switch language (our `LangInfo.name`); loads its API file if any.
    pub fn set_language(&mut self, lang: &str) {
        if self.lang == lang && self.api.is_some() {
            return;
        }
        self.lang = lang.to_string();
        self.api = load_api(lang);
        // setLanguageXML: forget the cached function
        self.tip.func = None;
        self.tip.overload = 0;
        self.tip.param = 0;
    }

    pub fn language(&self) -> &str {
        &self.lang
    }

    /// The loaded API (None when the language has no API file).
    pub fn api(&self) -> Option<&ApiLang> {
        self.api.as_deref()
    }

    /// Use the dark-theme list images.
    pub fn set_dark_theme(&mut self, dark: bool) {
        self.dark = dark;
    }

    fn ignore_case(&self) -> bool {
        self.api.as_ref().map(|a| a.env.ignore_case).unwrap_or(true)
    }

    /// Called from SCN_CHARADDED (`insertMatchedChars` html/xml part +
    /// `AutoCompletion::update`). Returns true if it showed a list or tip.
    pub fn on_char_added(&mut self, sci: &Sci, ch: char, opts: &AutoCompleteOptions) -> bool {
        if ch == '>' && opts.auto_close_html_xml_tag && (self.lang == "html" || self.lang == "xml") {
            if sci.call(SCI_GETSELECTIONS) <= 1 {
                self.insert_close_tag(sci);
            }
        }
        self.update(sci, ch, opts)
    }

    fn insert_close_tag(&self, sci: &Sci) {
        let caret = sci.current_pos();
        let is_html = self.lang == "html";
        if is_html && sci.send(SCI_GETSTYLEAT, caret, 0) as i64 >= SCE_HJ_START {
            return; // inside a scripting language
        }
        // Find the last '<' before the caret, then hand the text to the pure function.
        sci.send(SCI_SETSEARCHFLAGS, 0, 0);
        sci.send(SCI_SETTARGETRANGE, caret, 0);
        let lt = sci.send_str(SCI_SEARCHINTARGET, 1, "<");
        if lt < 0 {
            return;
        }
        let start = (lt as usize).min(caret.saturating_sub(3));
        let text = sci.text_range(start, caret);
        if let Some(tag) = close_tag_for(&text, !is_html) {
            sci.send_str(SCI_INSERTTEXT, caret, &tag);
        }
    }

    /// `AutoCompletion::update`.
    fn update(&mut self, sci: &Sci, ch: char, opts: &AutoCompleteOptions) -> bool {
        if ch == '\0' {
            return false;
        }
        if self.api.is_none() && opts.mode == AutoMode::Func {
            return false;
        }
        if opts.func_params_hint || self.tip_visible(sci) {
            if self.update_calltip(sci, ch, false) {
                return true; // only return in case of success, else autocomplete
            }
        }
        // If autocomplete already active, let Scintilla handle it
        if !opts.brief && sci.call(SCI_AUTOCACTIVE) != 0 {
            return false;
        }
        let caret = sci.current_pos();
        let start = sci.send(SCI_WORDSTARTPOSITION, caret, 1).max(0) as usize;
        let word_len = caret.saturating_sub(start);
        let word_len = if word_len < WORD_TO_CARET_MAX { word_len } else { 0 };
        if word_len < opts.from_nth_char {
            return false;
        }
        match opts.mode {
            AutoMode::Word => self.show_auto_complete(sci, AutocType::Word, false, opts),
            AutoMode::Func if opts.brief => self.show_auto_complete(sci, AutocType::FuncBrief, false, opts),
            AutoMode::Func => self.show_auto_complete(sci, AutocType::Func, false, opts),
            AutoMode::Both => self.show_auto_complete(sci, AutocType::FuncAndWord, false, opts),
            AutoMode::Off => false,
        }
    }

    /// `AutoCompletion::showAutoComplete`.
    fn show_auto_complete(&mut self, sci: &Sci, kind: AutocType, auto_insert: bool, opts: &AutoCompleteOptions) -> bool {
        if kind == AutocType::Func && self.api.is_none() {
            return false;
        }
        let cur = sci.current_pos();
        let start = sci.send(SCI_WORDSTARTPOSITION, cur, 1).max(0) as usize;
        if cur <= start {
            return false;
        }
        let len = cur - start;
        let ignore_case = self.ignore_case();

        let list = if kind == AutocType::Func {
            let api = self.api.as_ref().unwrap();
            if len >= api.max_keyword_len() {
                return false;
            }
            api.full_list()
        } else {
            if len >= WORD_BUF_SIZE {
                return false;
            }
            let end = (sci.send(SCI_WORDENDPOSITION, cur, 1).max(0) as usize).max(cur);
            if end - start >= WORD_BUF_SIZE {
                return false;
            }
            let begin = sci.text_range(start, cur);
            let mut words: Vec<String> = Vec::new();

            if matches!(kind, AutocType::Word | AutocType::FuncAndWord)
                && !(opts.ignore_numbers && begin.bytes().all(|c| c.is_ascii_digit()))
            {
                let exclude = sci.text_range(start, end);
                let match_case = !ignore_case || (self.api.is_none() && self.lang == "normal");
                let doc = sci.range_bytes(0, sci.length());
                words = collect_document_words(doc, &begin, Some(&exclude), match_case);
                if let Some(api) = &self.api {
                    let mut seen = HashSet::new();
                    words = words
                        .into_iter()
                        .map(|w| api.entry_for_word(&w))
                        .filter(|w| seen.insert(w.clone()))
                        .collect();
                }
            }

            if matches!(kind, AutocType::FuncBrief | AutocType::FuncAndWord) {
                if let Some(api) = &self.api {
                    for e in api.completion_entries(&begin) {
                        if !words.contains(&e) {
                            words.push(e);
                        }
                    }
                }
            }

            if words.is_empty() {
                return false;
            }

            if kind == AutocType::Word && words.len() == 1 && auto_insert {
                let w = entry_name(&words[0]).to_string();
                sci.replace_range(start, cur, &w);
                sci.goto_pos(start + w.len());
                return true;
            }

            if matches!(kind, AutocType::Word | AutocType::FuncAndWord) {
                sort_words(&mut words, ignore_case);
            }
            words.join(" ")
        };

        if self.dark {
            register_xpm(sci, FUNC_IMG_ID, XPM_FN_DARK);
            register_xpm(sci, BOX_IMG_ID, XPM_BOX_DARK);
        } else {
            register_xpm(sci, FUNC_IMG_ID, XPM_FN);
            register_xpm(sci, BOX_IMG_ID, XPM_BOX);
        }
        sci.send(SCI_AUTOCSETTYPESEPARATOR, TYPE_SEPARATOR as usize, 0);
        sci.send(SCI_AUTOCSETSEPARATOR, LIST_SEPARATOR as usize, 0);
        sci.send(SCI_AUTOCSETIGNORECASE, ignore_case as usize, 0);
        sci.send(SCI_AUTOCSETCASEINSENSITIVEBEHAVIOUR, ignore_case as usize, 0);
        sci.send_str(SCI_AUTOCSHOW, len, &list);
        true
    }

    /// Menu "Function Completion" (Ctrl+Space, IDM_EDIT_AUTOCOMPLETE):
    /// `showApiComplete`.
    pub fn show_function_completion(&mut self, sci: &Sci) -> bool {
        self.show_auto_complete(sci, AutocType::Func, false, &AutoCompleteOptions::default())
    }

    /// Menu "Word Completion" (IDM_EDIT_AUTOCOMPLETE_CURRENTFILE):
    /// `showWordComplete(true)` — a single match is inserted directly.
    pub fn show_word_completion(&mut self, sci: &Sci, opts: &AutoCompleteOptions) -> bool {
        self.show_auto_complete(sci, AutocType::Word, true, opts)
    }

    /// Menu "Function Parameters Hint" (IDM_EDIT_FUNCCALLTIP):
    /// `showFunctionComplete`.
    pub fn show_call_tip(&mut self, sci: &Sci) -> bool {
        if self.api.is_none() {
            return false;
        }
        self.update_calltip(sci, '\0', true)
    }

    /// Menu "Function Parameters Previous Hint" (IDM_EDIT_FUNCCALLTIP_PREVIOUS).
    pub fn show_prev_overload(&mut self, sci: &Sci) {
        self.on_calltip_click(sci, 1);
    }

    /// Menu "Function Parameters Next Hint" (IDM_EDIT_FUNCCALLTIP_NEXT).
    pub fn show_next_overload(&mut self, sci: &Sci) {
        self.on_calltip_click(sci, 2);
    }

    /// SCN_CALLTIPCLICK: position 1 = up arrow (previous overload),
    /// 2 = down arrow (next overload).
    pub fn on_calltip_click(&mut self, sci: &Sci, position: i32) {
        let Some(api) = self.api.clone() else { return };
        if !self.tip_visible(sci) {
            return;
        }
        let Some(func) = self.tip.func.clone() else { return };
        let n = api.find_function(&func).map(|k| k.overloads.len()).unwrap_or(0);
        if n == 0 {
            return;
        }
        match position {
            1 => self.tip.overload = if self.tip.overload > 0 { self.tip.overload - 1 } else { n - 1 },
            2 => self.tip.overload = (self.tip.overload + 1) % n,
            _ => return,
        }
        self.show_calltip(sci, &api);
    }

    /// SCN_UPDATEUI: when the caret moved while our call tip is shown,
    /// refresh it (parameter index) or hide it when the caret left the call.
    pub fn on_update_ui(&mut self, sci: &Sci) {
        if !self.tip.self_activated {
            return;
        }
        if !self.tip_visible(sci) {
            self.tip.self_activated = false;
            self.tip.overload = 0;
            return;
        }
        let caret = sci.current_pos();
        if caret == self.tip.cur_pos {
            return;
        }
        let (old_func, old_param) = (self.tip.func.clone(), self.tip.param);
        self.tip.cur_pos = caret;
        let Some(api) = self.api.clone() else {
            self.close_tip(sci);
            return;
        };
        if !self.cursor_function(sci, &api) {
            self.close_tip(sci);
        } else if self.tip.func != old_func || self.tip.param != old_param {
            self.show_calltip(sci, &api);
        }
    }

    /// SCN_AUTOCSELECTION: honour "insert selection with ENTER / TAB".
    pub fn on_autoc_selection(&self, sci: &Sci, list_completion_method: i32, opts: &AutoCompleteOptions) {
        if opts.mode == AutoMode::Off {
            return;
        }
        let method = list_completion_method as i64;
        if method == SC_AC_NEWLINE && !opts.insert_with_enter {
            sci.call(SCI_AUTOCCANCEL);
            sci.call(SCI_NEWLINE);
        }
        if method == SC_AC_TAB && !opts.insert_with_tab {
            sci.call(SCI_AUTOCCANCEL);
            sci.call(SCI_TAB);
        }
    }

    // ---- FunctionCallTip ---------------------------------------------------

    fn tip_visible(&self, sci: &Sci) -> bool {
        sci.call(SCI_CALLTIPACTIVE) != 0
    }

    fn close_tip(&mut self, sci: &Sci) {
        if !self.tip_visible(sci) || !self.tip.self_activated {
            return;
        }
        sci.call(SCI_CALLTIPCANCEL);
        self.tip.self_activated = false;
        self.tip.overload = 0;
    }

    /// `FunctionCallTip::updateCalltip`.
    fn update_calltip(&mut self, sci: &Sci, ch: char, need_shown: bool) -> bool {
        let Some(api) = self.api.clone() else { return false };
        let env = &api.env;
        if !need_shown
            && ch as u32 != env.start_func as u32
            && ch as u32 != env.param_separator as u32
            && !self.tip_visible(sci)
        {
            return false;
        }
        self.tip.cur_pos = sci.current_pos();
        if !self.cursor_function(sci, &api) {
            self.close_tip(sci);
            return false;
        }
        self.show_calltip(sci, &api);
        true
    }

    /// `FunctionCallTip::getCursorFunction` (Scintilla part).
    fn cursor_function(&mut self, sci: &Sci, api: &ApiLang) -> bool {
        let cur = self.tip.cur_pos;
        let line = sci.line_from_pos(cur);
        let ls = sci.line_start(line);
        let le = sci.line_end(line);
        let len = le.saturating_sub(ls) + 3; // also take CRLF in account
        if cur < ls || cur - ls < 2 || len >= CALLTIP_LINE_MAX {
            self.reset_tip();
            return false;
        }
        let text = sci.text_range(ls, cur);
        let Some(ctx) = api.find_call_context(&text) else {
            self.reset_tip();
            return false;
        };
        let same = self
            .tip
            .func
            .as_deref()
            .map(|f| names_equal(f, &ctx.func, api.env.ignore_case))
            .unwrap_or(false);
        if !same {
            self.tip.overload = 0;
            self.tip.start_pos = 0;
            if api.find_function(&ctx.func).map(|k| k.overloads.is_empty()).unwrap_or(true) {
                self.reset_tip();
                return false;
            }
            self.tip.func = Some(ctx.func);
        }
        self.tip.param = ctx.param;
        true
    }

    fn reset_tip(&mut self) {
        self.tip.func = None;
        self.tip.overload = 0;
        self.tip.param = 0;
        self.tip.start_pos = 0;
    }

    /// `FunctionCallTip::showCalltip`.
    fn show_calltip(&mut self, sci: &Sci, api: &ApiLang) {
        let Some(func) = self.tip.func.clone() else { return };
        let Some(tip) = api.call_tip(&func, self.tip.overload, self.tip.param) else { return };
        self.tip.overload = tip.overload;
        if self.tip_visible(sci) {
            sci.call(SCI_CALLTIPCANCEL);
        } else {
            self.tip.start_pos = self.tip.cur_pos;
        }
        sci.send_str(SCI_CALLTIPSHOW, self.tip.start_pos, &tip.text);
        self.tip.self_activated = true;
        if let Some((s, e)) = tip.highlight {
            sci.send(SCI_CALLTIPSETHLT, s, e as isize);
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn api(lang: &str) -> Arc<ApiLang> {
        load_api(lang).unwrap_or_else(|| panic!("no API for {lang}"))
    }

    #[test]
    fn autocomplete_every_embedded_api_file_parses() {
        let mut n = 0;
        for (name, bytes) in crate::embedded::list("autoCompletion") {
            let text = std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes))
                .unwrap_or_else(|_| panic!("{name} is not UTF-8"));
            let a = ApiLang::parse(text).unwrap_or_else(|| panic!("{name} does not parse"));
            assert!(!a.keywords.is_empty(), "{name}");
            assert!(a.max_keyword_len() > 0, "{name}");
            n += 1;
        }
        assert!(n >= 30);
    }

    #[test]
    fn autocomplete_api_file_mapping() {
        assert_eq!(api_file_for_lang("cpp"), Some("autoCompletion/cpp.xml"));
        assert_eq!(api_file_for_lang("javascript.js"), Some("autoCompletion/javascript.xml"));
        assert_eq!(api_file_for_lang("javascript"), Some("autoCompletion/javascript.xml"));
        assert_eq!(api_file_for_lang("baanc"), Some("autoCompletion/BaanC.xml"));
        assert_eq!(api_file_for_lang("normal"), None);
        assert_eq!(api_file_for_lang("yaml"), None);
        // Every language of the table with an API file loads
        for l in crate::lang_table::LANGS {
            if api_file_for_lang(l.name).is_some() {
                assert!(load_api(l.name).is_some(), "{}", l.name);
            }
        }
    }

    #[test]
    fn autocomplete_cpp_completions() {
        let a = api("cpp");
        assert!(!a.env.ignore_case);
        let c = a.completions("fope");
        assert_eq!(c, vec!["fopen".to_string()]);
        let c = a.completions("str");
        assert!(c.contains(&"strcpy".to_string()) && c.contains(&"strlen".to_string()));
        assert!(c.iter().all(|w| w.starts_with("str")));
        let mut sorted = c.clone();
        sorted.sort();
        assert_eq!(c, sorted);
        // case-sensitive
        assert!(a.completions("FOPE").is_empty());
        // entries carry the image id
        assert_eq!(a.completion_entries("fope"), vec![format!("fopen\x1E{FUNC_IMG_ID}")]);
        assert!(a.completion_entries("#defin")[0].ends_with(&format!("\x1E{BOX_IMG_ID}")));
        assert!(a.full_list().contains(&format!("fopen\x1E{FUNC_IMG_ID} ")));
    }

    #[test]
    fn autocomplete_case_insensitive_languages() {
        let sql = api("sql");
        assert!(sql.env.ignore_case);
        let c = sql.completions("sel");
        assert!(c.contains(&"SELECT".to_string()), "{c:?}");
        assert_eq!(c, sql.completions("SEL"));
        let vb = api("vb"); // no <Environment>: defaults, ignoreCase
        assert!(vb.env.ignore_case);
        assert!(vb.completions("ABS").contains(&"Abs".to_string()));
        // sorted with toupper comparison
        let names = vb.keyword_names();
        let mut s = names.clone();
        sort_insensitive(&mut s);
        assert_eq!(names, s);
    }

    #[test]
    fn autocomplete_call_context() {
        let a = api("cpp");
        let ctx = a.find_call_context("x = fopen(").unwrap();
        assert_eq!(ctx, CallContext { func: "fopen".into(), param: 0, open_paren: 9 });
        let ctx = a.find_call_context("fopen(name, ").unwrap();
        assert_eq!((ctx.func.as_str(), ctx.param), ("fopen", 1));
        // nested call: inside inner
        let ctx = a.find_call_context("foo(a, bar(x, y").unwrap();
        assert_eq!((ctx.func.as_str(), ctx.param, ctx.open_paren), ("bar", 1, 10));
        // nested call closed: back to the outer one
        let ctx = a.find_call_context("foo(a, bar(x, y), ").unwrap();
        assert_eq!((ctx.func.as_str(), ctx.param, ctx.open_paren), ("foo", 2, 3));
        // parenthesised expression inside a call
        let ctx = a.find_call_context("foo(a, (b + c").unwrap();
        assert_eq!((ctx.func.as_str(), ctx.param), ("foo", 1));
        // strings are ignored
        let ctx = a.find_call_context("printf(\"a, (b\", 'c', x").unwrap();
        assert_eq!((ctx.func.as_str(), ctx.param), ("printf", 2));
        let ctx = a.find_call_context("printf(\"esc \\\" , (\", ").unwrap();
        assert_eq!((ctx.func.as_str(), ctx.param), ("printf", 1));
        // closed call, terminal, no call
        assert_eq!(a.find_call_context("fopen(a, b)"), None);
        assert_eq!(a.find_call_context("fopen(a; b"), None);
        assert_eq!(a.find_call_context("x = (a, b"), None);
        assert_eq!(a.find_call_context("("), None);
        // space between name and paren is fine (whitespace is not a token)
        assert_eq!(a.find_call_context("fopen (").unwrap().func, "fopen");
        // additionalWordChar (C#: '.')
        let cs = api("cs");
        assert_eq!(cs.find_call_context("Array.BinarySearch(a, ").unwrap().func, "Array.BinarySearch");
        assert_eq!(a.find_call_context("Array.BinarySearch(a, ").unwrap().func, "BinarySearch");
    }

    #[test]
    fn autocomplete_call_tip_text_and_overloads() {
        let a = api("cpp");
        let t = a.call_tip("fopen", 0, 1).unwrap();
        assert_eq!(t.text, "FILE * fopen (const char * file, const char * mode)");
        let (s, e) = t.highlight.unwrap();
        assert_eq!(&t.text[s..e], "const char * mode");
        assert_eq!(t.overload_count, 1);
        assert_eq!(a.call_tip("fopen", 0, 5).unwrap().highlight, None);
        assert!(a.call_tip("for", 0, 0).is_none()); // not a function
        assert!(a.call_tip("nosuchfunction", 0, 0).is_none());

        let cs = api("cs");
        let t = cs.call_tip("Array.BinarySearch", 0, 1).unwrap();
        assert!(t.overload_count > 1);
        assert!(t.text.starts_with(&format!("\x011 of {}\x02int Array.BinarySearch (Array array, object value)", t.overload_count)), "{:?}", t.text);
        let (s, e) = t.highlight.unwrap();
        assert_eq!(&t.text[s..e], "object value");
        let t1 = cs.call_tip("Array.BinarySearch", 1, 2).unwrap();
        assert!(t1.text.starts_with("\x012 of "));
        let (s, e) = t1.highlight.unwrap();
        assert_eq!(&t1.text[s..e], "System.Collections.IComparer comparer");
        // param 3 exceeds overload 0 (2 params) -> first overload with
        // param < nbParams + 1 (Notepad++ rule): overload 1 (3 params), nothing highlighted
        let t2 = cs.call_tip("Array.BinarySearch", 0, 3).unwrap();
        assert_eq!((t2.overload, t2.highlight), (1, None));
        let t2 = cs.call_tip("Array.BinarySearch", 2, 3).unwrap();
        assert_eq!(t2.overload, 2);
        let (s, e) = t2.highlight.unwrap();
        assert_eq!(&t2.text[s..e], "object value");

        // description and case-insensitive lookup (sql)
        let sql = api("sql");
        let t = sql.call_tip("chr", 1, 0).unwrap();
        assert_eq!(
            t.text,
            "\x012 of 2\x02CHAR chr (NUMBER b USING NCHAR_CS)\nreturns the character corresponding to b (using national character set)"
        );
    }

    #[test]
    fn autocomplete_document_words() {
        let doc = b"foo fooBar foo_baz foo-qux (foobar) xfoo1 foo. Foozle fooBar 12 123";
        let w = collect_document_words(doc, "foo", Some("foo"), true);
        assert_eq!(w, vec!["fooBar", "foo_baz", "foo-qux", "foobar"]);
        let w = collect_document_words(doc, "foo", Some("fooBar"), false);
        assert_eq!(w, vec!["foo_baz", "foo-qux", "foobar", "Foozle"]);
        let w = collect_document_words(doc, "12", None, true);
        assert_eq!(w, vec!["123"]);
        let a = api("cpp");
        assert_eq!(a.entry_for_word("fopen"), format!("fopen\x1E{FUNC_IMG_ID}"));
        assert_eq!(a.entry_for_word("myVar"), "myVar");
    }

    #[test]
    fn autocomplete_close_tag() {
        // html
        assert_eq!(close_tag_for("<div>", false).as_deref(), Some("</div>"));
        assert_eq!(close_tag_for("<p>text <a href=\"x/y\" class='c'>", false).as_deref(), Some("</a>"));
        assert_eq!(close_tag_for("<br>", false), None);
        assert_eq!(close_tag_for("<BR>", false), None);
        assert_eq!(close_tag_for("<img src=\"a.png\">", false), None);
        assert_eq!(close_tag_for("<!DOCTYPE html>", false), None);
        assert_eq!(close_tag_for("<div/>", false), None);
        assert_eq!(close_tag_for("<div class=\"a\" />", false), None);
        assert_eq!(close_tag_for("</div>", false), None);
        assert_eq!(close_tag_for("<!-- c -->", false), None);
        assert_eq!(close_tag_for("<>", false), None);
        assert_eq!(close_tag_for("<?php ?>", false), None);
        assert_eq!(close_tag_for("no tag>", false), None);
        assert_eq!(close_tag_for("<table>\n  <tr>", false).as_deref(), Some("</tr>"));
        // xml: void-element list does not apply
        assert_eq!(close_tag_for("<br>", true).as_deref(), Some("</br>"));
        assert_eq!(close_tag_for("<ns:item id=\"1\">", true).as_deref(), Some("</ns:item>"));
        assert_eq!(close_tag_for("<item/>", true), None);
        assert_eq!(close_tag_for("<?xml version=\"1.0\"?>", true), None);
    }
}
