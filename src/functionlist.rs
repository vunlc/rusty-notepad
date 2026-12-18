//! Function List parser engine — a port of Notepad++'s
//! `WinControls/FunctionList/functionParser.cpp` (FunctionParsersManager,
//! FunctionUnitParser, FunctionZoneParser, FunctionMixParser) plus the way
//! `functionListPanel.cpp` drives it.
//!
//! The parser rule files (`functionList/*.xml`, incl. `overrideMap.xml`) are
//! embedded in the binary (see `embedded.rs`).
//!
//! Notepad++ runs every expression through Scintilla's Boost regex search with
//! `SCFIND_REGEXP | SCFIND_POSIX | SCFIND_REGEXP_DOTMATCHESNL` and without
//! `SCFIND_MATCHCASE`, i.e. Perl syntax, case-insensitive, `.` matches newline,
//! `^`/`$` match at line boundaries, empty matches rejected, text before the
//! search range visible to look-behind/`^`/`\b` but text after the range end
//! invisible.  The [`rx`] submodule translates Boost syntax into what
//! `fancy-regex` understands (subroutine calls/recursion, `(?(DEFINE)…)`,
//! `\h`, `\R`, `\Z`, `(?'name'…)`, free-spacing comments, POSIX classes, CRLF
//! line ends, …).

#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::OnceLock;

use fancy_regex::Regex;

use crate::embedded;
use crate::lang_table::LANGS;

/// Notepad++ copies found text into a 1024-byte buffer (`getGenericText`),
/// so names are truncated to 1023 bytes.
const MAX_FOUND_TEXT: usize = 1023;

/// Maximum number of User Defined Language associations (nbMaxUserDefined).
const NB_MAX_USER_DEFINED: usize = 25;

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// One Function List entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuncEntry {
    /// Leaf text shown in the tree (function name, possibly with parameters).
    pub name: String,
    /// Class/struct/namespace node the leaf belongs to (Notepad++'s `_data2`).
    pub class_name: Option<String>,
    /// Byte offset in the text Notepad++ navigates to for this entry: the
    /// start of the matched function name (`foundInfo::_pos`), or of the
    /// whole function match when the parser has no name expressions.
    pub pos: usize,
}

/// All embedded Function List parsers, plus the `overrideMap.xml` associations.
pub struct FunctionParsers {
    /// LangType id (index in `LANGS`) -> parser file name.
    lang_files: HashMap<usize, String>,
    /// overrideMap `userDefinedLangName` entries, in file order: (UDL name, parser file).
    udl_files: Vec<(String, String)>,
    /// Parser file name -> loaded parser.
    parsers: HashMap<String, ParserSlot>,
}

impl FunctionParsers {
    /// Load the override map and every embedded parser rule file.
    /// Regexes are compiled lazily on first use.
    pub fn load() -> FunctionParsers {
        let mut parsers = HashMap::new();
        for (file, bytes) in embedded::list("functionList") {
            if file == "overrideMap.xml" || !file.ends_with(".xml") {
                continue;
            }
            let Ok(text) = std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)) else {
                continue;
            };
            if let Some(def) = ParserDef::from_xml(text) {
                parsers.insert(file.to_string(), ParserSlot::new(def));
            }
        }

        let (overrides, udl_files) = embedded::text("functionList/overrideMap.xml")
            .map(parse_override_map)
            .unwrap_or_default();

        let mut lang_files = HashMap::new();
        for (id, info) in LANGS.iter().enumerate() {
            let file = overrides.get(&id).cloned().unwrap_or_else(|| format!("{}.xml", info.name));
            if parsers.contains_key(&file) {
                lang_files.insert(id, file);
            }
        }
        FunctionParsers { lang_files, udl_files, parsers }
    }

    /// True if a parser exists for the Notepad++ internal language name
    /// (e.g. "cpp", "python", "javascript.js"; "javascript" — embedded JS —
    /// is treated as "javascript.js" like the Function List panel does).
    pub fn has_parser(&self, lang: &str) -> bool {
        self.slot_for_lang(lang).is_some_and(|s| s.def.is_usable())
    }

    /// Parse `text` with the parser of `lang`. Results are in document order.
    /// `None` if there is no parser for the language.
    pub fn parse(&self, lang: &str, text: &str) -> Option<Vec<FuncEntry>> {
        let mut v = self.parse_npp_order(lang, text)?;
        v.sort_by_key(|e| e.pos);
        Some(v)
    }

    /// Like [`parse`](Self::parse) but in the order Notepad++ produces them
    /// (class members first, class by class, then free functions).
    pub fn parse_npp_order(&self, lang: &str, text: &str) -> Option<Vec<FuncEntry>> {
        let slot = self.slot_for_lang(lang)?;
        slot.def.is_usable().then(|| slot.run(text))
    }

    /// Parse `text` with the parser associated (in overrideMap.xml) with the
    /// User Defined Language `udl_name`. Results are in document order.
    pub fn parse_udl(&self, udl_name: &str, text: &str) -> Option<Vec<FuncEntry>> {
        let slot = self.slot_for_udl(udl_name)?;
        if !slot.def.is_usable() {
            return None;
        }
        let mut v = slot.run(text);
        v.sort_by_key(|e| e.pos);
        Some(v)
    }

    /// True if overrideMap.xml associates a usable parser with this UDL name.
    pub fn has_udl_parser(&self, udl_name: &str) -> bool {
        self.slot_for_udl(udl_name).is_some_and(|s| s.def.is_usable())
    }

    /// The parser's `displayName` (falls back to its `id`).
    pub fn display_name(&self, lang: &str) -> Option<&str> {
        self.slot_for_lang(lang).map(|s| s.def.display_name.as_str())
    }

    /// Parser rule file used for `lang` (e.g. "cpp.xml").
    pub fn parser_file(&self, lang: &str) -> Option<&str> {
        self.lang_files.get(&lang_id(lang)?).map(String::as_str)
    }

    fn slot_for_lang(&self, lang: &str) -> Option<&ParserSlot> {
        let file = self.lang_files.get(&lang_id(lang)?)?;
        self.parsers.get(file)
    }

    fn slot_for_udl(&self, udl_name: &str) -> Option<&ParserSlot> {
        // FunctionParsersManager::getParser: first association with that exact name.
        let (_, file) = self.udl_files.iter().find(|(n, _)| n == udl_name)?;
        self.parsers.get(file)
    }

    /// Compile every regex of every loaded parser file; returns
    /// `(file, error)` for each expression that failed to compile.
    pub fn compile_errors(&self) -> Vec<(String, String)> {
        let mut errs = Vec::new();
        let mut files: Vec<_> = self.parsers.keys().collect();
        files.sort();
        for f in files {
            let slot = &self.parsers[f];
            for crlf in [false, true] {
                let (_, e) = CompiledParser::compile(&slot.def, crlf);
                errs.extend(e.into_iter().map(|e| (f.clone(), e)));
            }
        }
        errs
    }

    /// Names of all loaded parser files.
    pub fn parser_files(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.parsers.keys().map(String::as_str).collect();
        v.sort();
        v
    }
}

/// LangType id for a Notepad++ internal language name.
fn lang_id(lang: &str) -> Option<usize> {
    // functionListPanel.cpp: L_JS_EMBEDDED is parsed as L_JAVASCRIPT.
    let lang = if lang == "javascript" { "javascript.js" } else { lang };
    LANGS.iter().position(|l| l.name == lang)
}

/// overrideMap.xml -> (langID -> file, [(udl name, file)]).
fn parse_override_map(xml: &str) -> (HashMap<usize, String>, Vec<(String, String)>) {
    let mut langs = HashMap::new();
    let mut udls = Vec::new();
    let xml = normalize_attr_whitespace(xml);
    let Ok(doc) = roxmltree::Document::parse(&xml) else { return (langs, udls) };
    let Some(map) = child(doc.root(), "NotepadPlus")
        .and_then(|n| child(n, "functionList"))
        .and_then(|n| child(n, "associationMap"))
    else {
        return (langs, udls);
    };
    for assoc in map.children().filter(|n| n.has_tag_name("association")) {
        let Some(id) = assoc.attribute("id").filter(|s| !s.is_empty()) else { continue };
        let lang_id = assoc.attribute("langID").and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(-1);
        let udl = assoc.attribute("userDefinedLangName").filter(|s| !s.is_empty());
        if lang_id >= 0 && (lang_id as usize) < LANGS.len() + NB_MAX_USER_DEFINED {
            langs.insert(lang_id as usize, id.to_string());
        } else if let Some(udl) = udl {
            if udls.len() < NB_MAX_USER_DEFINED {
                udls.push((udl.to_string(), id.to_string()));
            }
        }
    }
    (langs, udls)
}

// ---------------------------------------------------------------------------
// Parser rule files
// ---------------------------------------------------------------------------

/// `<function>` element (FunctionUnitParser parameters).
#[derive(Debug, Clone, Default)]
struct FuncDef {
    main_expr: String,
    function_name_exprs: Vec<String>,
    class_name_exprs: Vec<String>,
}

/// `<classRange>` element (FunctionZoneParser parameters).
#[derive(Debug, Clone, Default)]
struct ZoneDef {
    main_expr: String,
    open_symbole: String,
    close_symbole: String,
    class_name_exprs: Vec<String>,
    function_expr: String,
    function_name_exprs: Vec<String>,
}

#[derive(Debug, Clone)]
enum ParserKind {
    None,
    Unit(FuncDef),
    Zone(ZoneDef),
    Mix(ZoneDef, FuncDef),
}

#[derive(Debug, Clone)]
struct ParserDef {
    id: String,
    display_name: String,
    comment_expr: String,
    kind: ParserKind,
}

impl ParserDef {
    /// FunctionParsersManager::loadFuncListFromXmlTree.
    fn from_xml(xml: &str) -> Option<ParserDef> {
        let xml = normalize_attr_whitespace(xml);
        let doc = roxmltree::Document::parse(&xml).ok()?;
        let parser = child(doc.root(), "NotepadPlus")
            .and_then(|n| child(n, "functionList"))
            .and_then(|n| child(n, "parser"))?;
        let id = parser.attribute("id").filter(|s| !s.is_empty())?.to_string();
        let comment_expr = parser.attribute("commentExpr").unwrap_or("").to_string();
        let display_name = parser.attribute("displayName").filter(|s| !s.is_empty()).unwrap_or(&id).to_string();

        let class_range = child(parser, "classRange");
        let function = child(parser, "function");
        let kind = match (class_range, function) {
            (Some(cr), Some(f)) => ParserKind::Mix(zone_params(cr), unit_params(f)),
            (Some(cr), None) => ParserKind::Zone(zone_params(cr)),
            (None, Some(f)) => ParserKind::Unit(unit_params(f)),
            (None, None) => ParserKind::None,
        };
        Some(ParserDef { id, display_name, comment_expr, kind })
    }

    fn is_usable(&self) -> bool {
        !matches!(self.kind, ParserKind::None)
    }
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn exprs(parent: Option<roxmltree::Node>, tag: &str) -> Vec<String> {
    parent
        .map(|p| {
            p.children()
                .filter(|c| c.has_tag_name(tag))
                .filter_map(|c| c.attribute("expr").filter(|e| !e.is_empty()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// FunctionParsersManager::getZonePaserParameters (partial results are kept,
/// exactly like the original which ignores the return value).
fn zone_params(cr: roxmltree::Node) -> ZoneDef {
    let attr = |n: roxmltree::Node, a: &str| n.attribute(a).unwrap_or("").to_string();
    let mut z = ZoneDef {
        main_expr: attr(cr, "mainExpr"),
        open_symbole: attr(cr, "openSymbole"),
        close_symbole: attr(cr, "closeSymbole"),
        class_name_exprs: exprs(child(cr, "className"), "nameExpr"),
        ..Default::default()
    };
    if z.main_expr.is_empty() {
        // Original returns before reading anything else.
        z.open_symbole.clear();
        z.close_symbole.clear();
        z.class_name_exprs.clear();
        return z;
    }
    if let Some(f) = child(cr, "function") {
        z.function_expr = attr(f, "mainExpr");
        if !z.function_expr.is_empty() {
            z.function_name_exprs = exprs(child(f, "functionName"), "funcNameExpr");
        }
    }
    z
}

/// FunctionParsersManager::getUnitPaserParameters.
fn unit_params(f: roxmltree::Node) -> FuncDef {
    let main_expr = f.attribute("mainExpr").unwrap_or("").to_string();
    if main_expr.is_empty() {
        return FuncDef::default();
    }
    FuncDef {
        main_expr,
        function_name_exprs: exprs(child(f, "functionName"), "nameExpr"),
        class_name_exprs: exprs(child(f, "className"), "nameExpr"),
    }
}

/// Notepad++ loads the rule files with pugixml's `parse_eol` but *without*
/// attribute whitespace conversion, so line breaks and tabs inside attribute
/// values survive (they matter for `(?x)` `# comments`). XML-conformant
/// parsers such as roxmltree turn them into spaces, so encode them as
/// character references first.
fn normalize_attr_whitespace(xml: &str) -> String {
    let b = xml.as_bytes();
    let mut out = String::with_capacity(xml.len() + 1024);
    let mut i = 0;
    let mut last = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &xml[i..];
        let skip_to = |pat: &str| rest.find(pat).map(|p| i + p + pat.len()).unwrap_or(b.len());
        if rest.starts_with("<!--") {
            i = skip_to("-->");
        } else if rest.starts_with("<![CDATA[") {
            i = skip_to("]]>");
        } else if rest.starts_with("<?") {
            i = skip_to("?>");
        } else if rest.starts_with("<!") {
            i = skip_to(">");
        } else {
            // A tag: rewrite whitespace inside quoted attribute values.
            i += 1;
            let mut quote: Option<u8> = None;
            while i < b.len() {
                let c = b[i];
                match quote {
                    None => {
                        if c == b'"' || c == b'\'' {
                            quote = Some(c);
                        } else if c == b'>' {
                            i += 1;
                            break;
                        }
                    }
                    Some(q) => {
                        if c == q {
                            quote = None;
                        } else if c == b'\n' || c == b'\r' || c == b'\t' {
                            out.push_str(&xml[last..i]);
                            if c == b'\t' {
                                out.push_str("&#9;");
                            } else {
                                out.push_str("&#10;");
                                if c == b'\r' && b.get(i + 1) == Some(&b'\n') {
                                    i += 1;
                                }
                            }
                            last = i + 1;
                        }
                    }
                }
                i += 1;
            }
        }
    }
    out.push_str(&xml[last..]);
    out
}

// ---------------------------------------------------------------------------
// Compiled parsers
// ---------------------------------------------------------------------------

/// A compiled regex; `None` when the expression failed to compile — Boost
/// would throw and Scintilla report "not found", so it simply never matches.
type Rx = Option<Regex>;

struct CompiledFunc {
    main: Rx,
    function_names: Vec<Rx>,
    class_names: Vec<Rx>,
}

struct CompiledZone {
    range: Rx,
    /// `(open|close)` used by getBodyClosePos; `None` if either symbol is empty.
    body: Option<(Rx, Rx)>,
    class_names: Vec<Rx>,
    /// The `<function>` inside `<classRange>`; its class-name expressions are
    /// the classRange's ones (FunctionZoneParser shares FunctionParser fields).
    func: CompiledFunc,
}

enum CompiledKind {
    None,
    Unit(CompiledFunc),
    Zone(CompiledZone),
    Mix(CompiledZone, CompiledFunc),
}

struct CompiledParser {
    comment: Rx,
    has_comment: bool,
    kind: CompiledKind,
}

impl CompiledParser {
    fn compile(def: &ParserDef, crlf: bool) -> (CompiledParser, Vec<String>) {
        let mut errs = Vec::new();
        let mut c = |e: &str| -> Rx {
            match rx::compile(e, crlf) {
                Ok(r) => Some(r),
                Err(msg) => {
                    errs.push(format!("{msg} in expression {e:?}"));
                    None
                }
            }
        };
        let comment = if def.comment_expr.is_empty() { None } else { c(&def.comment_expr) };
        let func = |f: &FuncDef, c: &mut dyn FnMut(&str) -> Rx| CompiledFunc {
            main: if f.main_expr.is_empty() { None } else { c(&f.main_expr) },
            function_names: f.function_name_exprs.iter().map(|e| c(e)).collect(),
            class_names: f.class_name_exprs.iter().map(|e| c(e)).collect(),
        };
        let zone = |z: &ZoneDef, c: &mut dyn FnMut(&str) -> Rx| {
            let class_names: Vec<Rx> = z.class_name_exprs.iter().map(|e| c(e)).collect();
            CompiledZone {
                range: if z.main_expr.is_empty() { None } else { c(&z.main_expr) },
                body: (!z.open_symbole.is_empty() && !z.close_symbole.is_empty()).then(|| {
                    (c(&format!("({}|{})", z.open_symbole, z.close_symbole)), c(&z.open_symbole))
                }),
                func: CompiledFunc {
                    main: if z.function_expr.is_empty() { None } else { c(&z.function_expr) },
                    function_names: z.function_name_exprs.iter().map(|e| c(e)).collect(),
                    class_names: z.class_name_exprs.iter().map(|e| c(e)).collect(),
                },
                class_names,
            }
        };
        let kind = match &def.kind {
            ParserKind::None => CompiledKind::None,
            ParserKind::Unit(f) => CompiledKind::Unit(func(f, &mut c)),
            ParserKind::Zone(z) => CompiledKind::Zone(zone(z, &mut c)),
            ParserKind::Mix(z, f) => {
                let z = zone(z, &mut c);
                CompiledKind::Mix(z, func(f, &mut c))
            }
        };
        let has_comment = !def.comment_expr.is_empty();
        (CompiledParser { comment, has_comment, kind }, errs)
    }
}

struct ParserSlot {
    def: ParserDef,
    lf: OnceLock<CompiledParser>,
    crlf: OnceLock<CompiledParser>,
}

impl ParserSlot {
    fn new(def: ParserDef) -> ParserSlot {
        ParserSlot { def, lf: OnceLock::new(), crlf: OnceLock::new() }
    }

    fn run(&self, text: &str) -> Vec<FuncEntry> {
        // `$` must also match before a CR in CR/LF documents (Boost line
        // separators); that needs a look-ahead, which is only paid for when
        // the text actually contains a CR.
        let crlf = text.contains('\r');
        let cell = if crlf { &self.crlf } else { &self.lf };
        let compiled = cell.get_or_init(|| CompiledParser::compile(&self.def, crlf).0);
        let mut found = Vec::new();
        Engine { text }.parse(compiled, &mut found);
        found
            .into_iter()
            .map(|fi| FuncEntry {
                pos: fi.pos.or(fi.pos2).unwrap_or(0),
                name: fi.data,
                class_name: (!fi.data2.is_empty()).then_some(fi.data2),
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Parsing engine (FunctionParser & subclasses)
// ---------------------------------------------------------------------------

/// Notepad++'s `foundInfo`.
#[derive(Debug, Default)]
struct FoundInfo {
    data: String,
    data2: String,
    pos: Option<usize>,
    pos2: Option<usize>,
}

type Zones = Vec<(usize, usize)>;

struct Engine<'t> {
    text: &'t str,
}

impl<'t> Engine<'t> {
    fn doc_len(&self) -> usize {
        self.text.len()
    }

    /// Scintilla `MovePositionOutsideChar(pos, 1)`: move forward to a char boundary.
    fn snap(&self, mut pos: usize) -> usize {
        let len = self.text.len();
        if pos >= len {
            return len;
        }
        while !self.text.is_char_boundary(pos) {
            pos += 1;
        }
        pos
    }

    /// `searchInTarget(expr, begin, end)` with Notepad++'s function-list flags:
    /// first non-empty match starting at or after `begin` and ending at or
    /// before `end`.
    fn search(&self, re: &Rx, begin: usize, end: usize) -> Option<(usize, usize)> {
        let re = re.as_ref()?;
        let begin = self.snap(begin);
        let end = self.snap(end);
        if begin > end {
            return None;
        }
        let hay = &self.text[..end];
        let mut from = begin;
        loop {
            if from > end {
                return None;
            }
            // A regex runtime error (backtrack limit) is "not found", like a
            // Boost exception turned into a failed search by Scintilla.
            let m = re.find_from_pos(hay, from).ok()??;
            if m.end() > m.start() {
                return Some((m.start(), m.end()));
            }
            // Empty matches are not allowed: retry from the next character.
            from = next_char(hay, m.start());
        }
    }

    fn found_text(&self, start: usize, end: usize) -> String {
        let s = &self.text[start..end];
        let s = s.split('\0').next().unwrap_or("");
        let mut cut = s.len().min(MAX_FOUND_TEXT);
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s[..cut].to_string()
    }

    fn parse(&self, p: &CompiledParser, found: &mut Vec<FoundInfo>) {
        let (begin, end) = (0, self.doc_len());
        match &p.kind {
            CompiledKind::None => {}
            CompiledKind::Unit(f) => {
                // FunctionUnitParser::parse
                let comments = self.comment_zones(p, begin, end);
                for (b, e) in invert_zones(&comments, begin, end) {
                    self.func_parse(f, found, b, e, "", None);
                }
            }
            CompiledKind::Zone(z) => {
                // FunctionZoneParser::parse
                let comments = self.comment_zones(p, begin, end);
                let mut class_zones = Vec::new();
                for (b, e) in invert_zones(&comments, begin, end) {
                    self.class_parse(z, found, &mut class_zones, &comments, b, e);
                }
            }
            CompiledKind::Mix(z, unit) => {
                // FunctionMixParser::parse
                let comments = self.comment_zones(p, begin, end);
                let mut scanned = Vec::new();
                self.class_parse(z, found, &mut scanned, &comments, begin, end);
                // The second level: in practice this re-matches the class
                // itself at the zone start and stops (de-duplication guard of
                // the original), so nested ranges are not re-reported.
                for &(b, e) in &scanned {
                    let mut tmp = Vec::new();
                    self.class_parse(z, found, &mut tmp, &comments, b, e);
                }
                for (b, e) in invert_zones(&scanned, begin, end) {
                    self.func_parse(unit, found, b, e, "", Some(&comments));
                }
            }
        }
    }

    /// FunctionParser::getCommentZones
    fn comment_zones(&self, p: &CompiledParser, mut begin: usize, end: usize) -> Zones {
        let mut zones = Vec::new();
        if begin >= end || !p.has_comment {
            return zones;
        }
        while let Some((ts, te)) = self.search(&p.comment, begin, end) {
            if te > end {
                break;
            }
            zones.push((ts, te));
            if te == end {
                break;
            }
            begin = te;
        }
        zones
    }

    /// FunctionParser::funcParse
    fn func_parse(
        &self,
        f: &CompiledFunc,
        found: &mut Vec<FoundInfo>,
        mut begin: usize,
        end: usize,
        class_struct_name: &str,
        comment_zones: Option<&Zones>,
    ) {
        if begin >= end || f.main.is_none() {
            return;
        }
        while let Some((ts, te)) = self.search(&f.main, begin, end) {
            // `te == end`: the original drops a match ending exactly at the range end.
            if te >= end {
                break;
            }
            let mut fi = FoundInfo::default();
            if f.function_names.is_empty() && f.class_names.is_empty() {
                fi.data = self.found_text(ts, te);
                fi.pos = Some(ts);
            } else {
                if !f.function_names.is_empty() {
                    let (data, pos) = self.parse_sub_level(ts, te, &f.function_names);
                    fi.data = data;
                    fi.pos = pos;
                }
                if !class_struct_name.is_empty() {
                    fi.data2 = class_struct_name.to_string();
                    fi.pos2 = None; // "validated" data2
                } else if !f.class_names.is_empty() {
                    let (data, pos) = self.parse_sub_level(ts, te, &f.class_names);
                    fi.data2 = data;
                    fi.pos2 = pos;
                }
            }

            if fi.pos.is_some() || fi.pos2.is_some() {
                let keep = match comment_zones {
                    Some(z) => !in_zones(fi.pos, z) && !in_zones(fi.pos2, z),
                    None => true,
                };
                if keep {
                    found.push(fi);
                }
            }
            begin = te;
        }
    }

    /// FunctionParser::parseSubLevel: apply the expressions in turn, each one
    /// searching inside the previous one's match.
    fn parse_sub_level(&self, begin: usize, end: usize, exprs: &[Rx]) -> (String, Option<usize>) {
        if begin >= end || exprs.is_empty() {
            return (String::new(), None);
        }
        let Some((ts, te)) = self.search(&exprs[0], begin, end) else {
            return (String::new(), None);
        };
        if exprs.len() >= 2 {
            return self.parse_sub_level(ts, te, &exprs[1..]);
        }
        (self.found_text(ts, te), Some(ts))
    }

    /// FunctionZoneParser::getBodyClosePos
    fn body_close_pos(&self, begin: usize, both: &Rx, open: &Rx, comments: &Zones) -> usize {
        let doc_len = self.doc_len();
        if begin >= doc_len {
            return doc_len;
        }
        let mut cnt_open: usize = 1;
        let mut target = self.search(both, begin, doc_len);
        let mut target_end;
        loop {
            if let Some((ts, te)) = target {
                target_end = te;
                if !in_zones(Some(ts), comments) {
                    if self.search(open, ts, te).is_some() {
                        cnt_open += 1;
                    } else {
                        cnt_open -= 1;
                    }
                }
            } else {
                cnt_open = 0;
                target_end = begin;
            }
            target = self.search(both, target_end, doc_len);
            if cnt_open == 0 {
                break;
            }
        }
        target_end
    }

    /// FunctionZoneParser::classParse
    fn class_parse(
        &self,
        z: &CompiledZone,
        found: &mut Vec<FoundInfo>,
        scanned: &mut Zones,
        comments: &Zones,
        mut begin: usize,
        end: usize,
    ) {
        if begin >= end {
            return;
        }
        while let Some((ts, te)) = self.search(&z.range, begin, end) {
            let (class_name, _) = self.parse_sub_level(ts, te, &z.class_names);
            let te = match &z.body {
                Some((both, open)) => self.body_close_pos(te, both, open, comments),
                None => te,
            };
            if te > end {
                break;
            }
            scanned.push((ts, te));
            if te == end {
                break;
            }
            if !in_zones(Some(ts), comments) {
                self.func_parse(&z.func, found, ts, te, &class_name, Some(comments));
            }
            begin = te;
        }
    }
}

fn next_char(s: &str, pos: usize) -> usize {
    s[pos..].chars().next().map_or(pos + 1, |c| pos + c.len_utf8())
}

/// FunctionParser::isInZones
fn in_zones(pos: Option<usize>, zones: &Zones) -> bool {
    pos.is_some_and(|p| zones.iter().any(|&(a, b)| p >= a && p < b))
}

/// FunctionParser::getInvertZones (including its off-by-one quirks: the
/// character before and the character after each source zone are skipped).
fn invert_zones(src: &Zones, begin: usize, end: usize) -> Zones {
    let mut dest = Vec::new();
    if src.is_empty() {
        dest.push((begin, end));
        return dest;
    }
    if begin < src[0].0 {
        dest.push((begin, src[0].0 - 1));
    }
    let mut i = 0;
    while i + 1 < src.len() {
        let nb = src[i].1 + 1;
        let ne = src[i + 1].0.saturating_sub(1);
        if nb < ne {
            dest.push((nb, ne));
        }
        i += 1;
    }
    let last = src[i].1 + 1;
    if last < end {
        dest.push((last, end));
    }
    dest
}

// ---------------------------------------------------------------------------
// Boost (Perl) regex -> fancy-regex translation
// ---------------------------------------------------------------------------

pub mod rx {
    //! Translation of Notepad++'s Boost/Perl regex dialect to `fancy-regex`.
    //!
    //! * Notepad++ defaults: case-insensitive, `.` matches newline, `^`/`$`
    //!   multi-line → emitted as a leading `(?ims)`.
    //! * `(?x)` free-spacing (whitespace and `# comments`) is resolved here and
    //!   never passed on, so character classes keep their literal spaces.
    //! * `(?'name'…)`, `(?P<name>…)` → `(?<name>…)`; `\k'n'`, `\k{n}`, `\g{n}`
    //!   → `\k<n>`; `(?('name')…)` → `(?(<name>)…)`; `(?(?=…)…)` →
    //!   `(?((?=…))…)`.
    //! * Subroutine calls / recursion — `(?&name)`, `(?P>name)`, `(?R)`,
    //!   `(?N)`, `(?±N)` — are inlined up to [`RECURSION_LIMIT`] levels per
    //!   group (deeper levels never match). `(?(DEFINE)…)` blocks are dropped
    //!   after their groups are registered.
    //! * `\h \H \v \V \R \Z`, `\Q…\E`, `\l \u`, `\cX`, octal `\0nn` and POSIX
    //!   classes get explicit equivalents; inside classes a bare `[` is
    //!   escaped and `& ~ -` are escaped (Rust set-operation syntax).
    //! * Non-dot-all `.` → `[^\n\r\f\x85\u2028\u2029]` and multi-line `$` →
    //!   `(?:$|(?=\r))` (CR/LF texts only) to follow Boost's line separators.
    //! * Character classes and `\w \s \d` (and their negations) are emitted
    //!   under `(?-i:…)`, with explicit case variants added to classes when
    //!   the pattern is case-insensitive: same matches, but avoids
    //!   regex-syntax's very slow case folding of huge classes.
    //! * Groups still open at the end of the pattern are closed (lenient).

    use std::collections::HashMap;

    use fancy_regex::{Regex, RegexBuilder};

    /// Inlining depth for recursive subroutine calls.
    pub const RECURSION_LIMIT: usize = 4;
    /// Expansion budget: the recursion limit is lowered until the translated
    /// pattern fits (mutually recursive groups such as java.xml's
    /// DECLARATOR/GENERIC grow exponentially with the depth).
    const MAX_PATTERN_LEN: usize = 128_000;
    const BACKTRACK_LIMIT: usize = 5_000_000;

    // Case-invariant sets are emitted under `(?-i:…)`: under `(?i)`
    // regex-syntax case-folds every class, which for negated/huge classes
    // (`\S`, `[^\n]`, …) walks the whole Unicode range and makes compiling
    // the big parser expressions take seconds.
    const H_SET: &str = r"(?-i:[\t\x20\xA0\x{1680}\x{180E}\x{2000}-\x{200A}\x{202F}\x{205F}\x{3000}])";
    const NOT_H_SET: &str = r"(?-i:[^\t\x20\xA0\x{1680}\x{180E}\x{2000}-\x{200A}\x{202F}\x{205F}\x{3000}])";
    const H_CLASS_ITEMS: &str = r"\t\x20\xA0\x{1680}\x{180E}\x{2000}-\x{200A}\x{202F}\x{205F}\x{3000}";
    const V_SET: &str = r"(?-i:[\n\x0B\x0C\r\x{85}\x{2028}\x{2029}])";
    const NOT_V_SET: &str = r"(?-i:[^\n\x0B\x0C\r\x{85}\x{2028}\x{2029}])";
    const V_CLASS_ITEMS: &str = r"\n\x0B\x0C\r\x{85}\x{2028}\x{2029}";
    const R_SEQ: &str = r"(?-i:\r\n|[\n\x0B\x0C\r\x{85}\x{2028}\x{2029}])";
    const BIG_Z: &str = r"(?=(?-i:[\n\x0B\x0C\r\x{85}\x{2028}\x{2029}])*\z)";
    const DOT_NO_NL: &str = r"(?-i:[^\n\r\x0C\x{85}\x{2028}\x{2029}])";
    const DOLLAR_CRLF: &str = r"(?:$|(?=\r))";
    /// Never matches, and (unlike an empty look-ahead) may be quantified.
    const NEVER: &str = r"(?-i:[^\s\S])";

    /// Translate and compile a Notepad++ (Boost) function-list expression.
    pub fn compile(pattern: &str, crlf: bool) -> Result<Regex, String> {
        let mut last_err = String::new();
        for limit in (1..=RECURSION_LIMIT).rev() {
            let translated = match translate_with(pattern, crlf, limit) {
                Ok(t) => t,
                Err(e) => {
                    last_err = e;
                    continue;
                }
            };
            match RegexBuilder::new(&translated).backtrack_limit(BACKTRACK_LIMIT).build() {
                Ok(r) => return Ok(r),
                Err(e) => last_err = format!("fancy-regex: {e}"),
            }
        }
        Err(last_err)
    }

    /// Translate a Boost pattern to fancy-regex syntax.
    pub fn translate(pattern: &str, crlf: bool) -> Result<String, String> {
        translate_with(pattern, crlf, RECURSION_LIMIT)
    }

    pub fn translate_with(pattern: &str, crlf: bool, limit: usize) -> Result<String, String> {
        let init = Flags { i: true, m: true, s: true, x: false };
        let mut p = Parser { c: pattern.chars().collect(), i: 0, ncap: 0, defs: Vec::new(), crlf };
        let mut f = init;
        let top = p.parse_seq(&mut f, 0)?;
        if p.i < p.c.len() {
            return Err(format!("unmatched ')' at {}", p.i));
        }
        let mut e = Emitter {
            defs: &p.defs,
            top: &top,
            top_flags: init,
            limit,
            stack: Vec::new(),
            renames: Vec::new(),
            uniq: 0,
            caps: 0,
            cap_map: HashMap::new(),
            out: String::from("(?ims)"),
        };
        e.emit(&top, false)?;
        Ok(e.out)
    }

    #[derive(Clone, Copy, Debug)]
    struct Flags {
        i: bool,
        m: bool,
        s: bool,
        x: bool,
    }

    impl Flags {
        /// Full flag spec without `x`, e.g. "im-s".
        fn spec(&self) -> String {
            let mut on = String::new();
            let mut off = String::new();
            for (c, v) in [('i', self.i), ('m', self.m), ('s', self.s)] {
                if v { on.push(c) } else { off.push(c) }
            }
            if off.is_empty() { on } else { format!("{on}-{off}") }
        }
    }

    #[derive(Clone, Debug)]
    enum Ref {
        Name(String),
        Index(usize),
    }

    #[derive(Clone, Debug)]
    enum Node {
        Raw(String),
        Capture { index: usize, name: Option<String>, body: Vec<Node> },
        /// `(` + prefix + body + `)`, prefix like "?:", "?=", "?<!", "?i-s:".
        Group { prefix: String, body: Vec<Node> },
        Define,
        Call(Ref),
        Backref(Ref),
        CondRef { cond: Ref, body: Vec<Node> },
        CondLook { look: Box<Node>, body: Vec<Node> },
    }

    struct Def {
        index: usize,
        name: Option<String>,
        flags: Flags,
        body: Vec<Node>,
    }

    struct Parser {
        c: Vec<char>,
        i: usize,
        ncap: usize,
        defs: Vec<Def>,
        crlf: bool,
    }

    fn is_name_char(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }

    impl Parser {
        fn peek(&self) -> Option<char> {
            self.c.get(self.i).copied()
        }
        fn peek_at(&self, k: usize) -> Option<char> {
            self.c.get(self.i + k).copied()
        }
        fn starts(&self, s: &str) -> bool {
            s.chars().enumerate().all(|(k, ch)| self.peek_at(k) == Some(ch))
        }
        fn next(&mut self) -> Result<char, String> {
            let c = self.peek().ok_or("unexpected end of pattern")?;
            self.i += 1;
            Ok(c)
        }
        fn expect(&mut self, ch: char) -> Result<(), String> {
            if self.peek() == Some(ch) {
                self.i += 1;
                Ok(())
            } else {
                Err(format!("expected '{ch}' at {}", self.i))
            }
        }
        fn read_name(&mut self) -> String {
            let mut s = String::new();
            while let Some(c) = self.peek().filter(|&c| is_name_char(c)) {
                s.push(c);
                self.i += 1;
            }
            s
        }
        fn read_digits(&mut self) -> Option<usize> {
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
            }
            (self.i > start).then(|| self.c[start..self.i].iter().collect::<String>().parse().ok()).flatten()
        }
        /// `name` followed by `close`.
        fn read_name_until(&mut self, close: char) -> Result<String, String> {
            let n = self.read_name();
            self.expect(close)?;
            if n.is_empty() {
                return Err("empty group name".into());
            }
            Ok(n)
        }

        fn parse_seq(&mut self, f: &mut Flags, depth: usize) -> Result<Vec<Node>, String> {
            if depth > 200 {
                return Err("pattern nested too deeply".into());
            }
            let mut out = Vec::new();
            while let Some(ch) = self.peek() {
                if f.x {
                    if ch.is_whitespace() {
                        self.i += 1;
                        continue;
                    }
                    if ch == '#' {
                        while self.peek().is_some_and(|c| c != '\n') {
                            self.i += 1;
                        }
                        continue;
                    }
                }
                match ch {
                    ')' => break,
                    '|' => {
                        self.i += 1;
                        out.push(Node::Raw("|".into()));
                    }
                    '(' => {
                        if let Some(n) = self.parse_group(f, depth)? {
                            out.push(n);
                        }
                    }
                    '[' => {
                        let s = self.parse_class(f.i)?;
                        out.push(Node::Raw(s));
                    }
                    '\\' => {
                        let n = self.parse_escape()?;
                        out.push(n);
                    }
                    '.' => {
                        self.i += 1;
                        out.push(Node::Raw(if f.s { ".".into() } else { DOT_NO_NL.into() }));
                    }
                    '^' => {
                        self.i += 1;
                        out.push(Node::Raw("^".into()));
                    }
                    '$' => {
                        self.i += 1;
                        out.push(Node::Raw(if f.m && self.crlf { DOLLAR_CRLF.into() } else { "$".into() }));
                    }
                    '*' | '+' | '?' => {
                        self.i += 1;
                        let mut q = ch.to_string();
                        self.quant_suffix(&mut q);
                        out.push(Node::Raw(q));
                    }
                    '{' => {
                        if let Some(mut q) = self.try_repeat() {
                            self.quant_suffix(&mut q);
                            out.push(Node::Raw(q));
                        } else {
                            self.i += 1;
                            out.push(Node::Raw(r"\{".into()));
                        }
                    }
                    '}' | ']' => {
                        self.i += 1;
                        out.push(Node::Raw(format!("\\{ch}")));
                    }
                    _ => {
                        self.i += 1;
                        out.push(Node::Raw(lit(ch)));
                    }
                }
            }
            Ok(out)
        }

        fn quant_suffix(&mut self, q: &mut String) {
            if let Some(c @ ('?' | '+')) = self.peek() {
                q.push(c);
                self.i += 1;
            }
        }

        /// `{n}`, `{n,}`, `{n,m}` at the current `{`.
        fn try_repeat(&mut self) -> Option<String> {
            let save = self.i;
            self.i += 1;
            let lo = self.read_digits();
            let mut s = String::from("{");
            match lo {
                Some(n) => s.push_str(&n.to_string()),
                None => {
                    self.i = save;
                    return None;
                }
            }
            if self.peek() == Some(',') {
                self.i += 1;
                s.push(',');
                if let Some(m) = self.read_digits() {
                    s.push_str(&m.to_string());
                }
            }
            if self.peek() == Some('}') {
                self.i += 1;
                s.push('}');
                Some(s)
            } else {
                self.i = save;
                None
            }
        }

        fn group_body(&mut self, f: Flags, depth: usize) -> Result<Vec<Node>, String> {
            let mut inner = f;
            let body = self.parse_seq(&mut inner, depth + 1)?;
            // Lenient: groups left open at the end of the pattern are closed
            // (fortran77.xml's commentExpr lacks a final ')'; Boost would
            // reject the whole expression).
            if self.peek().is_some() {
                self.expect(')')?;
            }
            Ok(body)
        }

        fn capture(&mut self, name: Option<String>, f: &Flags, depth: usize) -> Result<Node, String> {
            self.ncap += 1;
            let index = self.ncap;
            let body = self.group_body(*f, depth)?;
            self.defs.push(Def { index, name: name.clone(), flags: *f, body: body.clone() });
            Ok(Node::Capture { index, name, body })
        }

        /// At `(`.
        fn parse_group(&mut self, f: &mut Flags, depth: usize) -> Result<Option<Node>, String> {
            self.i += 1;
            if self.peek() != Some('?') {
                return self.capture(None, f, depth).map(Some);
            }
            self.i += 1; // '?'
            let g = |prefix: &str, p: &mut Parser, f: &Flags| -> Result<Option<Node>, String> {
                p.i += prefix.len() - 1;
                let body = p.group_body(*f, depth)?;
                Ok(Some(Node::Group { prefix: prefix.to_string(), body }))
            };
            let Some(c) = self.peek() else { return Err("unterminated group".into()) };
            match c {
                '#' => {
                    while self.peek().is_some_and(|c| c != ')') {
                        self.i += 1;
                    }
                    self.expect(')')?;
                    Ok(None)
                }
                ':' => g("?:", self, f),
                '=' => g("?=", self, f),
                '!' => g("?!", self, f),
                '>' => g("?>", self, f),
                '<' if self.peek_at(1) == Some('=') => g("?<=", self, f),
                '<' if self.peek_at(1) == Some('!') => g("?<!", self, f),
                '<' => {
                    self.i += 1;
                    let n = self.read_name_until('>')?;
                    self.capture(Some(n), f, depth).map(Some)
                }
                '\'' => {
                    self.i += 1;
                    let n = self.read_name_until('\'')?;
                    self.capture(Some(n), f, depth).map(Some)
                }
                'P' if self.peek_at(1) == Some('<') => {
                    self.i += 2;
                    let n = self.read_name_until('>')?;
                    self.capture(Some(n), f, depth).map(Some)
                }
                'P' if self.peek_at(1) == Some('=') => {
                    self.i += 2;
                    let n = self.read_name_until(')')?;
                    Ok(Some(Node::Backref(Ref::Name(n))))
                }
                'P' if self.peek_at(1) == Some('>') => {
                    self.i += 2;
                    let n = self.read_name_until(')')?;
                    Ok(Some(Node::Call(Ref::Name(n))))
                }
                '&' => {
                    self.i += 1;
                    let n = self.read_name_until(')')?;
                    Ok(Some(Node::Call(Ref::Name(n))))
                }
                'R' => {
                    self.i += 1;
                    self.expect(')')?;
                    Ok(Some(Node::Call(Ref::Index(0))))
                }
                '0'..='9' => {
                    let n = self.read_digits().unwrap_or(0);
                    self.expect(')')?;
                    Ok(Some(Node::Call(Ref::Index(n))))
                }
                '+' | '-' if self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) => {
                    self.i += 1;
                    let n = self.read_digits().unwrap_or(0);
                    self.expect(')')?;
                    let idx = if c == '+' { self.ncap + n } else { (self.ncap + 1).saturating_sub(n) };
                    Ok(Some(Node::Call(Ref::Index(idx))))
                }
                '(' => {
                    self.i += 1;
                    self.parse_conditional(f, depth).map(Some)
                }
                _ => self.parse_flags(f, depth),
            }
        }

        /// After `(?(`.
        fn parse_conditional(&mut self, f: &Flags, depth: usize) -> Result<Node, String> {
            if self.starts("DEFINE)") {
                self.i += "DEFINE)".len();
                self.group_body(*f, depth)?;
                return Ok(Node::Define);
            }
            if self.peek() == Some('?') {
                // Look-around condition: back up to its '('.
                self.i -= 1;
                let mut ff = *f;
                let look = self.parse_group(&mut ff, depth)?.ok_or("bad conditional")?;
                let body = self.group_body(*f, depth)?;
                return Ok(Node::CondLook { look: Box::new(look), body });
            }
            let cond = if let Some(n) = self.read_digits() {
                self.expect(')')?;
                Ref::Index(n)
            } else if self.peek() == Some('\'') {
                self.i += 1;
                let n = self.read_name_until('\'')?;
                self.expect(')')?;
                Ref::Name(n)
            } else if self.peek() == Some('<') {
                self.i += 1;
                let n = self.read_name_until('>')?;
                self.expect(')')?;
                Ref::Name(n)
            } else {
                let n = self.read_name_until(')')?;
                if n == "R" || n.starts_with('R') && n[1..].chars().all(|c| c.is_ascii_digit() || c == '&') {
                    return Err(format!("unsupported recursion condition (?({n})"));
                }
                Ref::Name(n)
            };
            let body = self.group_body(*f, depth)?;
            Ok(Node::CondRef { cond, body })
        }

        /// After `(?`, at a flag letter or '-'.
        fn parse_flags(&mut self, f: &mut Flags, depth: usize) -> Result<Option<Node>, String> {
            let mut nf = *f;
            let mut neg = false;
            let mut on = String::new();
            let mut off = String::new();
            loop {
                let c = self.next()?;
                match c {
                    '-' => neg = true,
                    'i' | 'm' | 's' | 'x' => {
                        let v = !neg;
                        match c {
                            'i' => nf.i = v,
                            'm' => nf.m = v,
                            's' => nf.s = v,
                            _ => nf.x = v,
                        }
                        if c != 'x' {
                            if neg { off.push(c) } else { on.push(c) }
                        }
                    }
                    ')' | ':' => {
                        let spec = if off.is_empty() { on } else { format!("{on}-{off}") };
                        if c == ')' {
                            *f = nf;
                            return Ok(Some(Node::Raw(if spec.is_empty() { String::new() } else { format!("(?{spec})") })));
                        }
                        let body = self.group_body(nf, depth)?;
                        return Ok(Some(Node::Group { prefix: format!("?{spec}:"), body }));
                    }
                    _ => return Err(format!("unsupported group syntax (?{c}")),
                }
            }
        }

        /// After `\`, outside a class.
        fn parse_escape(&mut self) -> Result<Node, String> {
            self.i += 1;
            let c = self.next().map_err(|_| "trailing backslash".to_string())?;
            let raw = |s: &str| Ok(Node::Raw(s.to_string()));
            match c {
                '1'..='9' => {
                    self.i -= 1;
                    let n = self.read_digits().unwrap_or(0);
                    Ok(Node::Backref(Ref::Index(n)))
                }
                '0' => {
                    let ch = self.octal();
                    Ok(Node::Raw(lit(ch)))
                }
                'k' => {
                    let close = match self.next()? {
                        '\'' => '\'',
                        '<' => '>',
                        '{' => '}',
                        _ => return Err("bad \\k reference".into()),
                    };
                    let n = self.read_name_until(close)?;
                    Ok(Node::Backref(Ref::Name(n)))
                }
                'g' => {
                    let braced = self.peek() == Some('{');
                    if braced {
                        self.i += 1;
                    }
                    let neg = self.peek() == Some('-');
                    if neg {
                        self.i += 1;
                    }
                    let r = if let Some(n) = self.read_digits() {
                        Ref::Index(if neg { (self.ncap + 1).saturating_sub(n) } else { n })
                    } else {
                        let n = self.read_name();
                        if n.is_empty() {
                            return Err("bad \\g reference".into());
                        }
                        Ref::Name(n)
                    };
                    if braced {
                        self.expect('}')?;
                    }
                    Ok(Node::Backref(r))
                }
                'h' => raw(H_SET),
                'H' => raw(NOT_H_SET),
                'v' => raw(V_SET),
                'V' => raw(NOT_V_SET),
                'R' => raw(R_SEQ),
                'Z' => raw(BIG_Z),
                'E' => raw(""),
                'Q' => {
                    let mut s = String::new();
                    while self.peek().is_some() && !self.starts("\\E") {
                        s.push_str(&lit(self.c[self.i]));
                        self.i += 1;
                    }
                    if self.starts("\\E") {
                        self.i += 2;
                    }
                    Ok(Node::Raw(format!("(?:{s})")))
                }
                'x' => {
                    let ch = self.hex()?;
                    Ok(Node::Raw(lit(ch)))
                }
                'c' => {
                    let ch = self.control()?;
                    Ok(Node::Raw(lit(ch)))
                }
                'l' => raw(r"\p{Ll}"),
                'u' => raw(r"\p{Lu}"),
                'p' | 'P' => Ok(Node::Raw(self.unicode_prop(c)?)),
                'd' | 'D' | 's' | 'S' | 'w' | 'W' => Ok(Node::Raw(format!("(?-i:\\{c})"))),
                'b' | 'B' | 'A' | 'z' | 'G' | 'K' | '<' | '>' | 'n' | 'r' | 't'
                | 'f' | 'e' | 'a' => Ok(Node::Raw(format!("\\{c}"))),
                c if c.is_ascii_alphanumeric() => Err(format!("unsupported escape \\{c}")),
                c => Ok(Node::Raw(lit(c))),
            }
        }

        /// After `\x`: `HH` or `{H…}`.
        fn hex(&mut self) -> Result<char, String> {
            let digits: String = if self.peek() == Some('{') {
                self.i += 1;
                let mut s = String::new();
                while let Some(c) = self.peek().filter(|c| *c != '}') {
                    s.push(c);
                    self.i += 1;
                }
                self.expect('}')?;
                s
            } else {
                let mut s = String::new();
                while s.len() < 2 && self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                    s.push(self.c[self.i]);
                    self.i += 1;
                }
                s
            };
            let v = if digits.is_empty() { 0 } else { u32::from_str_radix(&digits, 16).map_err(|e| e.to_string())? };
            char::from_u32(v).ok_or_else(|| "invalid \\x code point".to_string())
        }

        /// After `\0`: up to two more octal digits.
        fn octal(&mut self) -> char {
            let mut v = 0u32;
            let mut k = 0;
            while k < 2 && self.peek().is_some_and(|c| ('0'..='7').contains(&c)) {
                v = v * 8 + self.c[self.i].to_digit(8).unwrap_or(0);
                self.i += 1;
                k += 1;
            }
            char::from_u32(v).unwrap_or('\0')
        }

        /// After `\c`.
        fn control(&mut self) -> Result<char, String> {
            let c = self.next()?;
            char::from_u32((c.to_ascii_uppercase() as u32) ^ 0x40).ok_or_else(|| "bad \\c escape".to_string())
        }

        /// After `\p` / `\P`.
        fn unicode_prop(&mut self, c: char) -> Result<String, String> {
            let mut s = format!("\\{c}");
            if self.peek() == Some('{') {
                while let Some(ch) = self.peek() {
                    s.push(ch);
                    self.i += 1;
                    if ch == '}' {
                        return Ok(s);
                    }
                }
                Err("unterminated \\p{".into())
            } else {
                s.push(self.next()?);
                Ok(s)
            }
        }

        /// At `[`: a bracket expression, emitted as a Rust/fancy class.
        /// Under case-insensitivity the case variants of literal characters
        /// (and of ASCII letter ranges) are added explicitly and the class is
        /// emitted case-sensitively (see H_SET for why).
        fn parse_class(&mut self, ci: bool) -> Result<String, String> {
            enum Item {
                Lit(char),
                Set(String),
            }
            self.i += 1;
            let mut s = String::from("[");
            if self.peek() == Some('^') {
                self.i += 1;
                s.push('^');
            }
            let mut first = true;
            let read_item = |p: &mut Parser, first: bool| -> Result<Option<Item>, String> {
                let ch = p.next().map_err(|_| "unterminated character class".to_string())?;
                Ok(Some(match ch {
                    ']' if !first => return Ok(None),
                    '[' if p.peek() == Some(':') => {
                        let start = p.i + 1;
                        let mut k = start;
                        while k + 1 < p.c.len() && !(p.c[k] == ':' && p.c[k + 1] == ']') {
                            k += 1;
                        }
                        if k + 1 >= p.c.len() {
                            return Err("unterminated POSIX class".into());
                        }
                        let name: String = p.c[start..k].iter().collect();
                        p.i = k + 2;
                        Item::Set(posix_class(&name))
                    }
                    '[' if matches!(p.peek(), Some('=') | Some('.')) => {
                        let d = p.next()?;
                        let c = p.next()?;
                        p.expect(d)?;
                        p.expect(']')?;
                        Item::Lit(c)
                    }
                    '\\' => {
                        let e = p.next().map_err(|_| "trailing backslash".to_string())?;
                        match e {
                            'd' | 'D' | 's' | 'S' | 'w' | 'W' => Item::Set(format!("\\{e}")),
                            'h' => Item::Set(H_CLASS_ITEMS.into()),
                            'H' => Item::Set(format!("[^{H_CLASS_ITEMS}]")),
                            'v' => Item::Set(V_CLASS_ITEMS.into()),
                            'V' => Item::Set(format!("[^{V_CLASS_ITEMS}]")),
                            'l' => Item::Set(r"\p{Ll}".into()),
                            'u' => Item::Set(r"\p{Lu}".into()),
                            'p' | 'P' => Item::Set(p.unicode_prop(e)?),
                            'x' => Item::Lit(p.hex()?),
                            'c' => Item::Lit(p.control()?),
                            '0' => Item::Lit(p.octal()),
                            'n' => Item::Lit('\n'),
                            'r' => Item::Lit('\r'),
                            't' => Item::Lit('\t'),
                            'f' => Item::Lit('\x0C'),
                            'e' => Item::Lit('\x1B'),
                            'a' => Item::Lit('\x07'),
                            'b' => Item::Lit('\x08'),
                            c if c.is_ascii_alphanumeric() => return Err(format!("unsupported escape \\{c} in class")),
                            c => Item::Lit(c),
                        }
                    }
                    c => Item::Lit(c),
                }))
            };
            while let Some(item) = read_item(self, first)? {
                first = false;
                match item {
                    Item::Set(set) => s.push_str(&set),
                    Item::Lit(lo) => {
                        if self.peek() == Some('-') && self.peek_at(1).is_some_and(|c| c != ']') {
                            self.i += 1;
                            match read_item(self, false)? {
                                Some(Item::Lit(hi)) => {
                                    s.push_str(&class_lit(lo));
                                    s.push('-');
                                    s.push_str(&class_lit(hi));
                                    if ci {
                                        push_ascii_range_case_variants(&mut s, lo, hi);
                                    }
                                }
                                Some(Item::Set(set)) => {
                                    push_class_char(&mut s, lo, ci);
                                    s.push_str(r"\-");
                                    s.push_str(&set);
                                }
                                None => unreachable!(),
                            }
                        } else {
                            push_class_char(&mut s, lo, ci);
                        }
                    }
                }
            }
            s.push(']');
            Ok(format!("(?-i:{s})"))
        }
    }

    fn posix_class(name: &str) -> String {
        match name {
            "alpha" => r"\p{Alphabetic}".into(),
            "alnum" => r"\p{Alphabetic}\p{Nd}".into(),
            "digit" | "d" => r"\d".into(),
            "space" | "s" => r"\s".into(),
            "upper" | "u" => r"\p{Uppercase}".into(),
            "lower" | "l" => r"\p{Lowercase}".into(),
            "word" | "w" => r"\w".into(),
            "punct" => r"\p{P}".into(),
            "blank" | "h" => r"\t\x20\xA0\x{1680}\x{180E}\x{2000}-\x{200A}\x{202F}\x{205F}\x{3000}".into(),
            "xdigit" => "0-9A-Fa-f".into(),
            "cntrl" => r"\p{Cc}".into(),
            other => format!("[:{other}:]"),
        }
    }

    /// A literal outside a class.
    fn lit(c: char) -> String {
        if r"\.+*?()|[]{}^$#&-~".contains(c) {
            format!("\\{c}")
        } else if c.is_control() || c.is_whitespace() {
            format!("\\x{{{:X}}}", c as u32)
        } else {
            c.to_string()
        }
    }

    /// A class character plus, when case-insensitive, its case variants.
    fn push_class_char(s: &mut String, c: char, ci: bool) {
        s.push_str(&class_lit(c));
        if ci {
            for m in [c.to_lowercase().collect::<Vec<char>>(), c.to_uppercase().collect()] {
                if let [v] = m[..] {
                    if v != c {
                        s.push_str(&class_lit(v));
                    }
                }
            }
        }
    }

    /// Case variants of the ASCII-letter parts of the range `lo-hi`.
    fn push_ascii_range_case_variants(s: &mut String, lo: char, hi: char) {
        for (a, z, delta) in [('a', 'z', -32i32), ('A', 'Z', 32)] {
            let (from, to) = (lo.max(a), hi.min(z));
            if from <= to {
                let f = char::from_u32((from as i32 + delta) as u32).unwrap_or(from);
                let t = char::from_u32((to as i32 + delta) as u32).unwrap_or(to);
                s.push_str(&format!("{f}-{t}"));
            }
        }
    }

    /// A literal inside a class (`& ~ -` would start Rust set operations).
    fn class_lit(c: char) -> String {
        if r"\[]^-&~".contains(c) {
            format!("\\{c}")
        } else if c.is_control() || c.is_whitespace() {
            format!("\\x{{{:X}}}", c as u32)
        } else {
            c.to_string()
        }
    }

    struct Emitter<'a> {
        defs: &'a [Def],
        top: &'a [Node],
        top_flags: Flags,
        limit: usize,
        /// Subroutine keys (group index, 0 = whole pattern) being expanded.
        stack: Vec<usize>,
        /// Per-copy renames of named captures.
        renames: Vec<HashMap<String, String>>,
        uniq: usize,
        /// Capture groups emitted so far.
        caps: usize,
        /// Original group index -> emitted group number.
        cap_map: HashMap<usize, usize>,
        out: String,
    }

    impl Emitter<'_> {
        fn rename(&self, n: &str) -> String {
            self.renames.iter().rev().find_map(|m| m.get(n).cloned()).unwrap_or_else(|| n.to_string())
        }

        fn index_ref(&self, n: usize) -> usize {
            self.cap_map.get(&n).copied().unwrap_or(n)
        }

        fn emit(&mut self, nodes: &[Node], in_copy: bool) -> Result<(), String> {
            for n in nodes {
                if self.limit > 1 && self.out.len() > MAX_PATTERN_LEN {
                    return Err("pattern too large after subroutine expansion".into());
                }
                match n {
                    Node::Raw(s) => self.out.push_str(s),
                    Node::Define => {}
                    Node::Group { prefix, body } => {
                        self.out.push('(');
                        self.out.push_str(prefix);
                        self.emit(body, in_copy)?;
                        self.out.push(')');
                    }
                    Node::Capture { index, name, body } => {
                        if in_copy {
                            match name {
                                Some(name) => {
                                    self.uniq += 1;
                                    let new = format!("{name}__c{}", self.uniq);
                                    if let Some(m) = self.renames.last_mut() {
                                        m.insert(name.clone(), new.clone());
                                    }
                                    self.caps += 1;
                                    self.out.push_str(&format!("(?<{new}>"));
                                }
                                None => self.out.push_str("(?:"),
                            }
                        } else {
                            self.caps += 1;
                            self.cap_map.insert(*index, self.caps);
                            match name {
                                Some(name) => self.out.push_str(&format!("(?<{name}>")),
                                None => self.out.push('('),
                            }
                        }
                        self.emit(body, in_copy)?;
                        self.out.push(')');
                    }
                    Node::Call(r) => {
                        let (key, flags, body): (usize, Flags, &[Node]) = match r {
                            Ref::Index(0) => (0, self.top_flags, self.top),
                            Ref::Index(k) => {
                                let d = self.defs.iter().find(|d| d.index == *k).ok_or(format!("no group {k}"))?;
                                (d.index, d.flags, &d.body)
                            }
                            Ref::Name(nm) => {
                                let d = self
                                    .defs
                                    .iter()
                                    .find(|d| d.name.as_deref() == Some(nm.as_str()))
                                    .ok_or(format!("no group named {nm}"))?;
                                (d.index, d.flags, &d.body)
                            }
                        };
                        if self.stack.iter().filter(|&&k| k == key).count() >= self.limit {
                            self.out.push_str(NEVER);
                            continue;
                        }
                        self.stack.push(key);
                        self.renames.push(HashMap::new());
                        self.out.push_str(&format!("(?{}:", flags.spec()));
                        self.emit(body, true)?;
                        self.out.push(')');
                        self.renames.pop();
                        self.stack.pop();
                    }
                    Node::Backref(r) => match r {
                        Ref::Name(nm) => {
                            let nm = self.rename(nm);
                            self.out.push_str(&format!("\\k<{nm}>"));
                        }
                        Ref::Index(k) => {
                            let k = self.index_ref(*k);
                            self.out.push_str(&format!("\\{k}"));
                        }
                    },
                    Node::CondRef { cond, body } => {
                        match cond {
                            Ref::Name(nm) => {
                                let nm = self.rename(nm);
                                self.out.push_str(&format!("(?(<{nm}>)"));
                            }
                            Ref::Index(k) => {
                                let k = self.index_ref(*k);
                                self.out.push_str(&format!("(?({k})"));
                            }
                        }
                        self.emit(body, in_copy)?;
                        self.out.push(')');
                    }
                    Node::CondLook { look, body } => {
                        self.out.push_str("(?(");
                        self.emit(std::slice::from_ref(look.as_ref()), in_copy)?;
                        self.out.push(')');
                        self.emit(body, in_copy)?;
                        self.out.push(')');
                    }
                }
            }
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: &[FuncEntry]) -> Vec<(Option<&str>, &str)> {
        v.iter().map(|e| (e.class_name.as_deref(), e.name.as_str())).collect()
    }

    #[test]
    fn functionlist_every_parser_file_loads_and_compiles() {
        let fp = FunctionParsers::load();
        let files: Vec<&str> = embedded::list("functionList")
            .map(|(f, _)| f)
            .filter(|f| *f != "overrideMap.xml")
            .collect();
        assert!(files.len() > 40, "embedded parser files missing");
        for f in &files {
            assert!(fp.parsers.contains_key(*f), "{f} did not load");
            assert!(fp.parsers[*f].def.is_usable(), "{f} has neither <function> nor <classRange>");
        }
        let errs = fp.compile_errors();
        assert!(errs.is_empty(), "regex compile errors:\n{}", errs.iter().map(|(f, e)| format!("{f}: {e}")).collect::<Vec<_>>().join("\n"));
        // Every parser must run on some text without panicking.
        let sample = "int main(void) {\n  return 0;\n}\r\nclass A {\n def f(x):\n  pass\n}\n";
        for f in &files {
            let _ = fp.parsers[*f].run(sample);
        }
    }

    #[test]
    fn functionlist_override_map_and_langs() {
        let fp = FunctionParsers::load();
        for l in ["c", "cpp", "python", "javascript.js", "javascript", "php", "java", "cs", "rust"] {
            assert!(fp.has_parser(l), "no parser for {l}");
        }
        assert!(!fp.has_parser("normal"));
        assert!(!fp.has_parser("no-such-lang"));
        assert_eq!(fp.parser_file("javascript"), Some("javascript.js.xml"));
        assert_eq!(fp.display_name("cpp"), Some("C++"));
        assert!(fp.parse("normal", "x").is_none());
        // UDL associations from overrideMap.xml
        for u in ["KRL", "NppExec", "Sinumerik", "UniVerse BASIC"] {
            assert!(fp.has_udl_parser(u), "no UDL parser for {u}");
        }
        assert!(fp.parse_udl("Unknown UDL", "x").is_none());
        let nppexec = "::first\necho hi\n::second\necho bye\n";
        let r = fp.parse_udl("NppExec", nppexec).unwrap();
        // NppExec scripts are class nodes; the script line itself is listed
        // with its colons (as documented in nppexec.xml).
        assert_eq!(names(&r), [(Some("first"), "::first"), (Some("second"), "::second")]);
    }

    #[test]
    fn functionlist_c_functions_and_comments() {
        let fp = FunctionParsers::load();
        let src = "#include <stdio.h>\n\
/* int commented(void) { return 0; } */\n\
// void alsoCommented(int x) { }\n\
static int add(int a, int b)\n\
{\n\
    return a + b;\n\
}\n\
\n\
int main(void) {\n\
    if (add(1, 2)) { return 1; }\n\
    return 0;\n\
}\n";
        let r = fp.parse("c", src).unwrap();
        assert_eq!(names(&r), [(None, "add(int a, int b)"), (None, "main(void)")]);
        assert_eq!(r[0].pos, src.find("add(int").unwrap());
        assert_eq!(r[1].pos, src.find("main").unwrap());
        // Same result for CR/LF line ends.
        let crlf = src.replace('\n', "\r\n");
        let r2 = fp.parse("c", &crlf).unwrap();
        assert_eq!(names(&r2), names(&r));
    }

    #[test]
    fn functionlist_cpp_class_and_free_functions() {
        let fp = FunctionParsers::load();
        let src = "\
#include <string>\n\
\n\
class Foo : public Base\n\
{\n\
public:\n\
    void bar(int x)\n\
    {\n\
        x++;\n\
    }\n\
    int baz() const {\n\
        return 1;\n\
    }\n\
};\n\
\n\
/*\n\
void commentedOut() {\n\
}\n\
*/\n\
int Foo::qux(int y)\n\
{\n\
    return y;\n\
}\n\
\n\
void freeFunc()\n\
{\n\
}\n";
        let r = fp.parse("cpp", src).unwrap();
        let n = names(&r);
        assert!(n.contains(&(Some("Foo"), "bar")), "{n:?}");
        assert!(n.contains(&(Some("Foo"), "baz")), "{n:?}");
        assert!(n.iter().any(|(_, f)| *f == "freeFunc"), "{n:?}");
        assert!(n.iter().any(|(c, f)| *f == "qux" && *c == Some("Foo")), "{n:?}");
        assert!(!n.iter().any(|(_, f)| f.contains("commentedOut")), "{n:?}");
        // document order
        assert!(r.windows(2).all(|w| w[0].pos <= w[1].pos));
        let bar = r.iter().find(|e| e.name == "bar").unwrap();
        assert_eq!(&src[bar.pos..bar.pos + 3], "bar");
        // Notepad++ order: class members first, then free functions.
        let raw = fp.parse_npp_order("cpp", src).unwrap();
        assert_eq!(raw.first().unwrap().class_name.as_deref(), Some("Foo"));
        assert_eq!(raw.last().unwrap().name, "freeFunc");
    }

    #[test]
    fn functionlist_python_def_and_class() {
        let fp = FunctionParsers::load();
        // (no `\` line continuations: they would strip the indentation)
        let src = "import os

def top(a, b):
    return a + b

# def commented(x):

class Klass(Base):
    def method(self):
        pass

    async def amethod(self, x):
        pass

async def after():
    pass
";
        let r = fp.parse("python", src).unwrap();
        assert_eq!(
            names(&r),
            [
                (None, "top(a, b)"),
                (Some("Klass"), "method(self)"),
                (Some("Klass"), "amethod(self, x)"),
                (None, "after()"),
            ]
        );
        assert_eq!(r[0].pos, src.find("top(").unwrap());
    }

    #[test]
    fn functionlist_javascript() {
        let fp = FunctionParsers::load();
        let src = "\
function foo(a, b) {\n\
  return a + b;\n\
}\n\
var bar = function (x) { return x; };\n\
// function commented() {}\n\
/* function alsoCommented() { } */\n\
obj.method = function () {\n\
};\n\
class Animal {\n\
  constructor(name) { this.name = name; }\n\
  speak() {\n\
    if (this.name) { console.log(this.name); }\n\
  }\n\
}\n";
        let r = fp.parse("javascript.js", src).unwrap();
        let n = names(&r);
        assert!(n.contains(&(None, "foo")), "{n:?}");
        assert!(n.contains(&(None, "bar")), "{n:?}");
        assert!(n.contains(&(Some("obj"), "method")), "{n:?}");
        assert!(n.contains(&(Some("Animal"), "constructor")), "{n:?}");
        assert!(n.contains(&(Some("Animal"), "speak")), "{n:?}");
        assert!(!n.iter().any(|(_, f)| f.contains("ommented")), "{n:?}");
        assert!(!n.iter().any(|(_, f)| *f == "if"), "{n:?}");
        // "javascript" (embedded JS) uses the same parser.
        assert_eq!(fp.parse("javascript", src).unwrap(), r);
    }

    #[test]
    fn functionlist_commented_function_ignored() {
        let fp = FunctionParsers::load();
        let src = "/*\nint hidden(void)\n{\n}\n*/\nint shown(void)\n{\n}\n";
        let r = fp.parse("c", src).unwrap();
        assert_eq!(names(&r), [(None, "shown(void)")]);
        let py = "'''\ndef hidden():\n    pass\n'''\ndef shown():\n    pass\n";
        let r = fp.parse("python", py).unwrap();
        assert_eq!(names(&r), [(None, "shown()")]);
    }

    #[test]
    fn functionlist_more_languages() {
        let fp = FunctionParsers::load();
        let java = "public class Hello {\n    public static void main(String[] args) {\n        System.out.println(\"hi\");\n    }\n    private int add(int a, int b) {\n        return a + b;\n    }\n    public Map<String, List<Integer>> build(int n) {\n        return null;\n    }\n}\n";
        let r = fp.parse("java", java).unwrap();
        // nested generics need two levels of (?&DECLARATOR)/(?&GENERIC) recursion
        assert_eq!(names(&r), [(Some("Hello"), "main"), (Some("Hello"), "add"), (Some("Hello"), "build")]);

        // rust.xml does not know `pub` (same in Notepad++).
        let rust = "fn alpha() {}\n\nimpl Foo {\n    fn beta(&self) -> u32 { 1 }\n}\n\nasync fn gamma(x: i32) {}\n// fn hidden() {}\n";
        let n: Vec<String> = fp.parse("rust", rust).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(n, ["alpha", "beta", "gamma"]);

        let php = "<?php\nfunction hello($a) {\n  return $a;\n}\nclass Greeter {\n  public function greet($n) {\n    return 'hi';\n  }\n}\n";
        let r = fp.parse("php", php).unwrap();
        let n = names(&r);
        assert!(n.iter().any(|(_, f)| f.contains("hello")), "{n:?}");
        assert!(n.iter().any(|(c, f)| f.contains("greet") && *c == Some("Greeter")), "{n:?}");

        let bash = "#!/bin/bash\nfoo() {\n  echo hi\n}\nfunction bar {\n  echo bye\n}\n";
        let n: Vec<String> = fp.parse("bash", bash).unwrap().into_iter().map(|e| e.name).collect();
        assert!(n.iter().any(|s| s.contains("foo")) && n.iter().any(|s| s.contains("bar")), "{n:?}");
    }

    #[test]
    fn functionlist_regex_translation() {
        let t = |p: &str| rx::translate(p, false).unwrap();
        // free-spacing comments and whitespace are removed, x is never emitted
        assert_eq!(t("(?x) a b # comment (with paren\n c"), "(?ims)abc");
        // named groups / backrefs / subroutines
        assert_eq!(t("(?'N'a)\\k'N'"), "(?ims)(?<N>a)\\k<N>");
        assert_eq!(t("(?&ID)(?'ID'\\w+)"), "(?ims)(?ims:(?-i:\\w)+)(?<ID>(?-i:\\w)+)");
        // \h inside and outside classes, literal [ inside a class
        let r = rx::compile("[^[\\];{]+\\h*$", false).unwrap();
        assert!(r.is_match("ab  ").unwrap());
        assert!(!r.is_match("[").unwrap());
        // case-insensitive by default, (?-i:) honoured
        assert!(rx::compile("abc", false).unwrap().is_match("ABC").unwrap());
        assert!(!rx::compile("(?-i:abc)", false).unwrap().is_match("ABC").unwrap());
        // recursion
        let r = rx::compile(r"\((?:[^()]|(?R))*\)", false).unwrap();
        assert_eq!(r.find("x(a(b)c)y").unwrap().unwrap().as_str(), "(a(b)c)");
        // \K
        let r = rx::compile(r"def\x20\K\w+", false).unwrap();
        assert_eq!(r.find("def foo").unwrap().unwrap().as_str(), "foo");
        // \Z and CR/LF-aware $
        let r = rx::compile(r"(?m-s:#.*?$)", true).unwrap();
        assert_eq!(r.find("# hi\r\nx").unwrap().unwrap().as_str(), "# hi");
        let r = rx::compile(r"a\Z", false).unwrap();
        assert!(r.is_match("a\n").unwrap());
    }

    #[test]
    fn functionlist_invert_zones_matches_original() {
        assert_eq!(invert_zones(&vec![], 0, 10), vec![(0, 10)]);
        assert_eq!(invert_zones(&vec![(3, 5)], 0, 10), vec![(0, 2), (6, 10)]);
        assert_eq!(invert_zones(&vec![(0, 2), (4, 9)], 0, 10), vec![]);
        assert_eq!(invert_zones(&vec![(0, 2), (6, 7)], 0, 10), vec![(3, 5), (8, 10)]);
    }
}
