//! JSON and YAML tools (Tools ▸ JSON, Tools ▸ YAML): format, compress, sort
//! keys, validate with line/column errors, JSON Schema generation and
//! validation, JSON ↔ YAML conversion, string escaping and paths.
//!
//! JSON is read with a small strict (RFC 8259) parser that remembers where
//! every value and key is, so formatting keeps numbers, escapes and key
//! order exactly as written, and errors or schema violations can be mapped
//! back to lines. YAML uses yaml-rust2 (YAML 1.2); its event parser gives
//! the positions. Schemas are checked with boon (drafts 4 to 2020-12);
//! `$ref`s may load local files only, never URLs.

use serde_json::{Map, Number, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use yaml_rust2::parser::{Event, MarkedEventReceiver, Parser};
use yaml_rust2::scanner::Marker;
use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

/// A syntax error with its position (line and column are 1-based; the
/// column counts characters).
#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (line {}, column {})", self.msg, self.line, self.col)
    }
}

pub fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let before = &text.as_bytes()[..offset];
    let line = before.iter().filter(|b| **b == b'\n').count() + 1;
    let line_start = before.iter().rposition(|b| *b == b'\n').map(|i| i + 1).unwrap_or(0);
    let col = text.get(line_start..offset).map(|s| s.chars().count()).unwrap_or(offset - line_start) + 1;
    (line, col)
}

fn error_at(text: &str, offset: usize, msg: impl Into<String>) -> ParseError {
    let (line, col) = line_col(text, offset);
    ParseError { offset, line, col, msg: msg.into() }
}

// ---------------------------------------------------------------------------
// JSON parser with positions
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum JKind {
    Null,
    Bool(bool),
    /// The number's text is `text[start..end]`.
    Num,
    /// Decoded string; the literal is `text[start..end]`.
    Str(String),
    Arr(Vec<JNode>),
    Obj(Vec<JMember>),
}

#[derive(Debug, Clone)]
pub struct JNode {
    pub kind: JKind,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct JMember {
    pub key: String,
    pub key_start: usize,
    pub key_end: usize,
    pub value: JNode,
}

#[derive(Debug)]
pub struct JsonDoc<'a> {
    pub text: &'a str,
    pub root: JNode,
    /// Keys that appear more than once in an object: (key, offset).
    pub duplicates: Vec<(String, usize)>,
}

const MAX_DEPTH: usize = 512;

struct JParser<'a> {
    text: &'a str,
    s: &'a [u8],
    i: usize,
    depth: usize,
    duplicates: Vec<(String, usize)>,
}

fn describe_at(text: &str, i: usize) -> String {
    match text.get(i..).and_then(|r| r.chars().next()) {
        None => "end of input".into(),
        Some(c) if c.is_control() => format!("character U+{:04X}", c as u32),
        Some(c) => format!("'{c}'"),
    }
}

impl<'a> JParser<'a> {
    fn err(&self, at: usize, msg: impl Into<String>) -> ParseError {
        error_at(self.text, at, msg)
    }

    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn value(&mut self) -> Result<JNode, ParseError> {
        self.ws();
        let start = self.i;
        match self.s.get(self.i) {
            None => Err(self.err(start, "unexpected end of input, expected a value")),
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => {
                let s = self.string()?;
                Ok(JNode { kind: JKind::Str(s), start, end: self.i })
            }
            Some(b't') => self.literal("true", JKind::Bool(true)),
            Some(b'f') => self.literal("false", JKind::Bool(false)),
            Some(b'n') => self.literal("null", JKind::Null),
            Some(c) if *c == b'-' || c.is_ascii_digit() => self.number(),
            Some(b'\'') => Err(self.err(start, "strings must use double quotes")),
            Some(_) => Err(self.err(start, format!("unexpected {}, expected a value", describe_at(self.text, start)))),
        }
    }

    fn literal(&mut self, word: &str, kind: JKind) -> Result<JNode, ParseError> {
        let start = self.i;
        if self.s[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(JNode { kind, start, end: self.i })
        } else {
            Err(self.err(start, format!("invalid literal, expected '{word}'")))
        }
    }

    fn digits(&mut self) -> usize {
        let from = self.i;
        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
            self.i += 1;
        }
        self.i - from
    }

    fn number(&mut self) -> Result<JNode, ParseError> {
        let start = self.i;
        if self.s[self.i] == b'-' {
            self.i += 1;
        }
        match self.s.get(self.i) {
            Some(b'0') => {
                self.i += 1;
                if self.s.get(self.i).is_some_and(|c| c.is_ascii_digit()) {
                    return Err(self.err(self.i - 1, "numbers cannot have leading zeros"));
                }
            }
            Some(c) if c.is_ascii_digit() => {
                self.digits();
            }
            _ => return Err(self.err(self.i, "invalid number: expected a digit")),
        }
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            if self.digits() == 0 {
                return Err(self.err(self.i, "invalid number: expected a digit after the decimal point"));
            }
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if self.digits() == 0 {
                return Err(self.err(self.i, "invalid number: expected a digit in the exponent"));
            }
        }
        Ok(JNode { kind: JKind::Num, start, end: self.i })
    }

    fn hex4(&self, at: usize) -> Option<u32> {
        let h = self.s.get(at..at + 4)?;
        let mut v = 0u32;
        for c in h {
            v = v * 16 + (*c as char).to_digit(16)?;
        }
        Some(v)
    }

    /// A string literal starting at `self.i` (a '"'); returns the decoded text.
    fn string(&mut self) -> Result<String, ParseError> {
        let start = self.i;
        self.i += 1;
        let mut out = String::new();
        loop {
            let run = self.i;
            while self.i < self.s.len() && self.s[self.i] != b'"' && self.s[self.i] != b'\\' && self.s[self.i] >= 0x20 {
                self.i += 1;
            }
            out.push_str(&self.text[run..self.i]);
            match self.s.get(self.i) {
                None => return Err(self.err(start, "unterminated string")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    let esc = self.i;
                    self.i += 1;
                    match self.s.get(self.i) {
                        Some(b'"') => out.push('"'),
                        Some(b'\\') => out.push('\\'),
                        Some(b'/') => out.push('/'),
                        Some(b'b') => out.push('\u{8}'),
                        Some(b'f') => out.push('\u{c}'),
                        Some(b'n') => out.push('\n'),
                        Some(b'r') => out.push('\r'),
                        Some(b't') => out.push('\t'),
                        Some(b'u') => {
                            let Some(hi) = self.hex4(self.i + 1) else {
                                return Err(self.err(esc, "invalid \\u escape: expected 4 hex digits"));
                            };
                            self.i += 4;
                            let c = if (0xD800..0xDC00).contains(&hi) {
                                let lo = if self.s.get(self.i + 1..self.i + 3) == Some(b"\\u") { self.hex4(self.i + 3) } else { None };
                                match lo {
                                    Some(lo) if (0xDC00..0xE000).contains(&lo) => {
                                        self.i += 6;
                                        char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00))
                                    }
                                    _ => return Err(self.err(esc, "unpaired surrogate in \\u escape")),
                                }
                            } else if (0xDC00..0xE000).contains(&hi) {
                                return Err(self.err(esc, "unpaired surrogate in \\u escape"));
                            } else {
                                char::from_u32(hi)
                            };
                            out.push(c.unwrap_or('\u{FFFD}'));
                        }
                        _ => return Err(self.err(esc, "invalid escape sequence")),
                    }
                    self.i += 1;
                }
                Some(_) => return Err(self.err(self.i, "control character in string (it must be escaped)")),
            }
        }
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.err(self.i, format!("nesting deeper than {MAX_DEPTH} levels")));
        }
        Ok(())
    }

    fn object(&mut self) -> Result<JNode, ParseError> {
        let start = self.i;
        self.enter()?;
        self.i += 1;
        let mut members = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        self.ws();
        if self.s.get(self.i) == Some(&b'}') {
            self.i += 1;
            self.depth -= 1;
            return Ok(JNode { kind: JKind::Obj(members), start, end: self.i });
        }
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b'"') => {}
                Some(b'}') => return Err(self.err(self.i, "trailing comma before '}'")),
                None => return Err(self.err(self.i, "unexpected end of input, expected a key")),
                Some(_) => return Err(self.err(self.i, format!("expected a double-quoted key, found {}", describe_at(self.text, self.i)))),
            }
            let key_start = self.i;
            let key = self.string()?;
            let key_end = self.i;
            self.ws();
            if self.s.get(self.i) != Some(&b':') {
                return Err(self.err(self.i, format!("expected ':' after the key, found {}", describe_at(self.text, self.i))));
            }
            self.i += 1;
            let value = self.value()?;
            if !seen.insert(key.clone()) {
                self.duplicates.push((key.clone(), key_start));
            }
            members.push(JMember { key, key_start, key_end, value });
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    break;
                }
                None => return Err(self.err(self.i, "unexpected end of input, expected ',' or '}'")),
                Some(_) => return Err(self.err(self.i, format!("expected ',' or '}}', found {}", describe_at(self.text, self.i)))),
            }
        }
        self.depth -= 1;
        Ok(JNode { kind: JKind::Obj(members), start, end: self.i })
    }

    fn array(&mut self) -> Result<JNode, ParseError> {
        let start = self.i;
        self.enter()?;
        self.i += 1;
        let mut items = Vec::new();
        self.ws();
        if self.s.get(self.i) == Some(&b']') {
            self.i += 1;
            self.depth -= 1;
            return Ok(JNode { kind: JKind::Arr(items), start, end: self.i });
        }
        loop {
            self.ws();
            if self.s.get(self.i) == Some(&b']') {
                return Err(self.err(self.i, "trailing comma before ']'"));
            }
            items.push(self.value()?);
            self.ws();
            match self.s.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    break;
                }
                None => return Err(self.err(self.i, "unexpected end of input, expected ',' or ']'")),
                Some(_) => return Err(self.err(self.i, format!("expected ',' or ']', found {}", describe_at(self.text, self.i)))),
            }
        }
        self.depth -= 1;
        Ok(JNode { kind: JKind::Arr(items), start, end: self.i })
    }
}

/// Parse a complete JSON text (a leading byte order mark is allowed).
pub fn parse_json(text: &str) -> Result<JsonDoc<'_>, ParseError> {
    let mut p = JParser { text, s: text.as_bytes(), i: 0, depth: 0, duplicates: Vec::new() };
    if text.starts_with('\u{FEFF}') {
        p.i = 3;
    }
    p.ws();
    if p.i >= p.s.len() {
        return Err(p.err(p.i, "the text is empty"));
    }
    let root = p.value()?;
    p.ws();
    if p.i < p.s.len() {
        return Err(p.err(p.i, format!("unexpected {} after the JSON value", describe_at(text, p.i))));
    }
    Ok(JsonDoc { text, root, duplicates: p.duplicates })
}

// ---------------------------------------------------------------------------
// JSON output
// ---------------------------------------------------------------------------

struct Emit<'a> {
    text: &'a str,
    out: String,
    /// None = compact.
    indent: Option<&'a str>,
    sort: bool,
}

impl Emit<'_> {
    fn newline(&mut self, level: usize) {
        if let Some(ind) = self.indent {
            self.out.push('\n');
            for _ in 0..level {
                self.out.push_str(ind);
            }
        }
    }

    fn node(&mut self, n: &JNode, level: usize) {
        match &n.kind {
            JKind::Arr(items) if items.is_empty() => self.out.push_str("[]"),
            JKind::Obj(ms) if ms.is_empty() => self.out.push_str("{}"),
            JKind::Arr(items) => {
                self.out.push('[');
                for (i, it) in items.iter().enumerate() {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.newline(level + 1);
                    self.node(it, level + 1);
                }
                self.newline(level);
                self.out.push(']');
            }
            JKind::Obj(ms) => {
                let mut order: Vec<&JMember> = ms.iter().collect();
                if self.sort {
                    order.sort_by(|a, b| a.key.cmp(&b.key));
                }
                self.out.push('{');
                for (i, m) in order.into_iter().enumerate() {
                    if i > 0 {
                        self.out.push(',');
                    }
                    self.newline(level + 1);
                    self.out.push_str(&self.text[m.key_start..m.key_end]);
                    self.out.push_str(if self.indent.is_some() { ": " } else { ":" });
                    self.node(&m.value, level + 1);
                }
                self.newline(level);
                self.out.push('}');
            }
            _ => self.out.push_str(&self.text[n.start..n.end]),
        }
    }
}

fn emit_json(doc: &JsonDoc, indent: Option<&str>, sort: bool) -> String {
    let mut e = Emit { text: doc.text, out: String::with_capacity(doc.text.len()), indent, sort };
    e.node(&doc.root, 0);
    e.out
}

/// Pretty-print with `indent` per level ("\t" or spaces).
pub fn format_json(text: &str, indent: &str) -> Result<String, ParseError> {
    Ok(emit_json(&parse_json(text)?, Some(indent), false))
}

/// Remove all insignificant whitespace.
pub fn compress_json(text: &str) -> Result<String, ParseError> {
    Ok(emit_json(&parse_json(text)?, None, false))
}

/// Sort object keys (recursively) and pretty-print.
pub fn sort_json(text: &str, indent: &str) -> Result<String, ParseError> {
    Ok(emit_json(&parse_json(text)?, Some(indent), true))
}

/// Re-format `value` (from serde) with the same style as `format_json`.
pub fn pretty_value(v: &Value, indent: &str) -> String {
    let compact = serde_json::to_string(v).unwrap_or_default();
    format_json(&compact, indent).unwrap_or(compact)
}

/// The parsed node as a serde value (numbers that don't fit f64/i64/u64
/// become strings).
pub fn to_value(text: &str, n: &JNode) -> Value {
    match &n.kind {
        JKind::Null => Value::Null,
        JKind::Bool(b) => Value::Bool(*b),
        JKind::Num => {
            let raw = &text[n.start..n.end];
            serde_json::from_str::<Number>(raw).map(Value::Number).unwrap_or_else(|_| Value::String(raw.to_string()))
        }
        JKind::Str(s) => Value::String(s.clone()),
        JKind::Arr(items) => Value::Array(items.iter().map(|i| to_value(text, i)).collect()),
        JKind::Obj(ms) => {
            let mut m = Map::new();
            for mem in ms {
                m.insert(mem.key.clone(), to_value(text, &mem.value));
            }
            Value::Object(m)
        }
    }
}

pub fn json_value(text: &str) -> Result<Value, ParseError> {
    let d = parse_json(text)?;
    Ok(to_value(text, &d.root))
}

/// One-line description of a valid document, for the "valid" message.
pub fn describe_json(doc: &JsonDoc) -> String {
    fn walk(n: &JNode, depth: usize, count: &mut usize, max: &mut usize) {
        *count += 1;
        *max = (*max).max(depth);
        match &n.kind {
            JKind::Arr(items) => items.iter().for_each(|i| walk(i, depth + 1, count, max)),
            JKind::Obj(ms) => ms.iter().for_each(|m| walk(&m.value, depth + 1, count, max)),
            _ => {}
        }
    }
    let (mut count, mut max) = (0, 0);
    walk(&doc.root, 1, &mut count, &mut max);
    let root = match &doc.root.kind {
        JKind::Obj(ms) => format!("an object with {} key{}", ms.len(), plural(ms.len())),
        JKind::Arr(items) => format!("an array of {} item{}", items.len(), plural(items.len())),
        JKind::Str(_) => "a string".into(),
        JKind::Num => "a number".into(),
        JKind::Bool(_) => "a boolean".into(),
        JKind::Null => "null".into(),
    };
    format!("The root is {root}; {count} value{} in total, nested {max} level{} deep.", plural(count), plural(max))
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

// ---------------------------------------------------------------------------
// JSON strings
// ---------------------------------------------------------------------------

/// Text → JSON string literal (with quotes).
pub fn escape_json_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// JSON string literal (quotes optional) → text.
pub fn unescape_json_string(s: &str) -> Result<String, ParseError> {
    let t = s.trim();
    let quoted = if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') { t.to_string() } else { format!("\"{t}\"") };
    let mut p = JParser { text: &quoted, s: quoted.as_bytes(), i: 0, depth: 0, duplicates: Vec::new() };
    let out = p.string()?;
    if p.i != quoted.len() {
        return Err(p.err(p.i, "unescaped '\"' inside the string"));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Paths
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seg {
    Key(String),
    Index(usize),
}

/// `$.store.book[0]['first name']`
pub fn jsonpath_string(segs: &[Seg]) -> String {
    let mut s = String::from("$");
    for seg in segs {
        match seg {
            Seg::Index(i) => s.push_str(&format!("[{i}]")),
            Seg::Key(k) => {
                let ident = !k.is_empty()
                    && k.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$')
                    && k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$');
                if ident {
                    s.push('.');
                    s.push_str(k);
                } else {
                    s.push_str("['");
                    s.push_str(&k.replace('\\', "\\\\").replace('\'', "\\'"));
                    s.push_str("']");
                }
            }
        }
    }
    s
}

/// RFC 6901 JSON Pointer: `/store/book/0`.
pub fn pointer_string(segs: &[Seg]) -> String {
    let mut s = String::new();
    for seg in segs {
        s.push('/');
        match seg {
            Seg::Index(i) => s.push_str(&i.to_string()),
            Seg::Key(k) => s.push_str(&k.replace('~', "~0").replace('/', "~1")),
        }
    }
    s
}

/// Parse a JSON Pointer (`/a/0`) or a simple JSONPath (`$.a[0]['b c']`,
/// `a.b[2]`). Pointer segments are keys; they match array items by number.
pub fn parse_path(input: &str) -> Result<Vec<Seg>, String> {
    let s = input.trim();
    if s.is_empty() {
        return Ok(vec![]);
    }
    if s.starts_with('/') {
        return Ok(s[1..].split('/').map(|p| Seg::Key(p.replace("~1", "/").replace("~0", "~"))).collect());
    }
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    if chars[0] == '$' {
        i = 1;
    }
    let mut segs = Vec::new();
    let mut first = true;
    while i < chars.len() {
        match chars[i] {
            '.' => {
                i += 1;
                let st = i;
                while i < chars.len() && chars[i] != '.' && chars[i] != '[' {
                    i += 1;
                }
                if i == st {
                    return Err(format!("empty name at position {}", st + 1));
                }
                segs.push(Seg::Key(chars[st..i].iter().collect()));
            }
            '[' => {
                i += 1;
                if i < chars.len() && (chars[i] == '\'' || chars[i] == '"') {
                    let q = chars[i];
                    i += 1;
                    let mut k = String::new();
                    while i < chars.len() && chars[i] != q {
                        if chars[i] == '\\' && i + 1 < chars.len() {
                            i += 1;
                        }
                        k.push(chars[i]);
                        i += 1;
                    }
                    if i + 1 >= chars.len() || chars[i + 1] != ']' {
                        return Err("unterminated ['…'] in the path".into());
                    }
                    i += 2;
                    segs.push(Seg::Key(k));
                } else {
                    let st = i;
                    while i < chars.len() && chars[i] != ']' {
                        i += 1;
                    }
                    if i >= chars.len() {
                        return Err("missing ']' in the path".into());
                    }
                    let n: String = chars[st..i].iter().collect();
                    let idx = n.trim().parse::<usize>().map_err(|_| format!("'{n}' is not an array index"))?;
                    i += 1;
                    segs.push(Seg::Index(idx));
                }
            }
            _ if first && chars[0] != '$' => {
                // "a.b": a bare first name.
                let st = i;
                while i < chars.len() && chars[i] != '.' && chars[i] != '[' {
                    i += 1;
                }
                segs.push(Seg::Key(chars[st..i].iter().collect()));
            }
            c => return Err(format!("unexpected '{c}' in the path")),
        }
        first = false;
    }
    Ok(segs)
}

/// The path of the value at byte `pos`.
pub fn json_path_at(root: &JNode, pos: usize) -> Vec<Seg> {
    let mut path = Vec::new();
    let mut n = root;
    loop {
        let next = match &n.kind {
            JKind::Arr(items) => items.iter().enumerate().find(|(_, it)| it.start <= pos && pos <= it.end).map(|(i, it)| (Seg::Index(i), it)),
            JKind::Obj(ms) => ms
                .iter()
                .find(|m| m.key_start <= pos && pos <= m.value.end)
                .map(|m| (Seg::Key(m.key.clone()), &m.value)),
            _ => None,
        };
        match next {
            Some((seg, child)) => {
                path.push(seg);
                n = child;
            }
            None => return path,
        }
    }
}

/// Where the value at `segs` is: (start, end) of its key and value for an
/// object member, of the value otherwise.
pub fn json_locate(root: &JNode, segs: &[Seg]) -> Option<(usize, usize)> {
    let mut n = root;
    let mut span = (root.start, root.end);
    for seg in segs {
        match (&n.kind, seg) {
            (JKind::Arr(items), Seg::Index(i)) => n = items.get(*i)?,
            (JKind::Arr(items), Seg::Key(k)) => n = items.get(k.parse::<usize>().ok()?)?,
            (JKind::Obj(ms), Seg::Key(k)) => {
                let m = ms.iter().rev().find(|m| &m.key == k)?;
                span = (m.key_start, m.value.end);
                n = &m.value;
                continue;
            }
            (JKind::Obj(ms), Seg::Index(i)) => {
                let k = i.to_string();
                let m = ms.iter().rev().find(|m| m.key == k)?;
                span = (m.key_start, m.value.end);
                n = &m.value;
                continue;
            }
            _ => return None,
        }
        span = (n.start, n.end);
    }
    Some(span)
}

// ---------------------------------------------------------------------------
// YAML
// ---------------------------------------------------------------------------

/// Byte offset of char index `idx`.
fn char_to_byte(text: &str, idx: usize) -> usize {
    text.char_indices().nth(idx).map(|(b, _)| b).unwrap_or(text.len())
}

fn yaml_error(text: &str, e: &yaml_rust2::ScanError) -> ParseError {
    let m = e.marker();
    // The marker index counts characters in yaml-rust2.
    let off = char_to_byte(text, m.index());
    error_at(text, off, e.info().to_string())
}

/// Most values a YAML text may expand to through aliases.
const MAX_YAML_NODES: u64 = 1_000_000;

/// Before loading (which expands every alias into a copy), refuse input
/// that would expand to too many values ("billion laughs") or nest deeper
/// than the converters' recursion can handle.
fn yaml_guard(text: &str) -> Result<(), ParseError> {
    struct Guard {
        /// (anchor id, node count when the container started, height of its tallest child)
        stack: Vec<(usize, u64, usize)>,
        /// anchor id -> (expanded node count, expanded height)
        sizes: HashMap<usize, (u64, usize)>,
        count: u64,
        too_deep_at: Option<usize>,
    }
    impl Guard {
        /// A child of the given height finished inside the current container.
        fn child(&mut self, height: usize, at: usize) {
            if let Some(top) = self.stack.last_mut() {
                top.2 = top.2.max(height);
            }
            // An alias expands in place, so its whole height counts here.
            if self.stack.len() + height > MAX_DEPTH + 1 && self.too_deep_at.is_none() {
                self.too_deep_at = Some(at);
            }
        }
    }
    impl MarkedEventReceiver for Guard {
        fn on_event(&mut self, ev: Event, mark: Marker) {
            match ev {
                Event::Scalar(_, _, anchor, _) => {
                    self.count = self.count.saturating_add(1);
                    if anchor > 0 {
                        self.sizes.insert(anchor, (1, 1));
                    }
                    self.child(1, mark.index());
                }
                Event::Alias(id) => {
                    let (n, h) = *self.sizes.get(&id).unwrap_or(&(1, 1));
                    self.count = self.count.saturating_add(n);
                    self.child(h, mark.index());
                }
                Event::SequenceStart(anchor, _) | Event::MappingStart(anchor, _) => {
                    self.count = self.count.saturating_add(1);
                    self.stack.push((anchor, self.count, 0));
                    if self.stack.len() > MAX_DEPTH && self.too_deep_at.is_none() {
                        self.too_deep_at = Some(mark.index());
                    }
                }
                Event::SequenceEnd | Event::MappingEnd => {
                    if let Some((anchor, start, tallest)) = self.stack.pop() {
                        let height = tallest + 1;
                        if anchor > 0 {
                            self.sizes.insert(anchor, (self.count - start + 1, height));
                        }
                        self.child(height, mark.index());
                    }
                }
                _ => {}
            }
        }
    }
    let mut g = Guard { stack: Vec::new(), sizes: HashMap::new(), count: 0, too_deep_at: None };
    Parser::new_from_str(text).load(&mut g, true).map_err(|e| yaml_error(text, &e))?;
    if let Some(at) = g.too_deep_at {
        return Err(error_at(text, char_to_byte(text, at), format!("nesting deeper than {MAX_DEPTH} levels")));
    }
    if g.count > MAX_YAML_NODES {
        return Err(error_at(text, 0, format!("the aliases expand to more than {MAX_YAML_NODES} values; refusing to load")));
    }
    Ok(())
}

pub fn load_yaml(text: &str) -> Result<Vec<Yaml>, ParseError> {
    yaml_guard(text)?;
    YamlLoader::load_from_str(text).map_err(|e| yaml_error(text, &e))
}

fn yaml_key_string(k: &Yaml) -> String {
    match k {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        Yaml::Null => "null".into(),
        other => serde_json::to_string(&yaml_to_value(other)).unwrap_or_default(),
    }
}

pub fn yaml_to_value(y: &Yaml) -> Value {
    match y {
        Yaml::Null | Yaml::BadValue | Yaml::Alias(_) => Value::Null,
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Integer(i) => Value::Number((*i).into()),
        Yaml::Real(s) => match y.as_f64().and_then(Number::from_f64) {
            Some(n) => Value::Number(n),
            None => Value::String(s.clone()), // .inf / .nan have no JSON form
        },
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Array(a) => Value::Array(a.iter().map(yaml_to_value).collect()),
        Yaml::Hash(h) => {
            let mut m = Map::new();
            for (k, v) in h {
                m.insert(yaml_key_string(k), yaml_to_value(v));
            }
            Value::Object(m)
        }
    }
}

pub fn value_to_yaml(v: &Value) -> Yaml {
    match v {
        Value::Null => Yaml::Null,
        Value::Bool(b) => Yaml::Boolean(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Yaml::Integer(i),
            None => Yaml::Real(n.to_string()),
        },
        Value::String(s) => Yaml::String(s.clone()),
        Value::Array(a) => Yaml::Array(a.iter().map(value_to_yaml).collect()),
        Value::Object(m) => Yaml::Hash(m.iter().map(|(k, v)| (Yaml::String(k.clone()), value_to_yaml(v))).collect()),
    }
}

fn sort_yaml(y: &Yaml) -> Yaml {
    match y {
        Yaml::Array(a) => Yaml::Array(a.iter().map(sort_yaml).collect()),
        Yaml::Hash(h) => {
            let mut entries: Vec<(&Yaml, &Yaml)> = h.iter().collect();
            entries.sort_by_key(|(k, _)| yaml_key_string(k));
            Yaml::Hash(entries.into_iter().map(|(k, v)| (k.clone(), sort_yaml(v))).collect())
        }
        other => other.clone(),
    }
}

/// Emit YAML documents. The "---" marker is written before every document
/// except a lone first one (unless `explicit_start`).
pub fn emit_yaml(docs: &[Yaml], explicit_start: bool) -> Result<String, String> {
    let mut out = String::new();
    for (i, d) in docs.iter().enumerate() {
        let mut s = String::new();
        {
            let mut em = YamlEmitter::new(&mut s);
            em.multiline_strings(true);
            em.dump(d).map_err(|e| format!("{e:?}"))?;
        }
        if i == 0 && !explicit_start && docs.len() == 1 {
            if let Some(rest) = s.strip_prefix("---\n") {
                s = rest.to_string();
            } else if let Some(rest) = s.strip_prefix("--- ") {
                s = rest.to_string();
            }
        }
        out.push_str(&s);
        out.push('\n');
    }
    Ok(out)
}

fn starts_with_marker(text: &str) -> bool {
    text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('%')).is_some_and(|l| l == "---" || l.starts_with("--- "))
}

pub fn format_yaml(text: &str) -> Result<String, ParseError> {
    let docs = load_yaml(text)?;
    emit_yaml(&docs, starts_with_marker(text)).map_err(|e| error_at(text, 0, e))
}

pub fn sort_yaml_text(text: &str) -> Result<String, ParseError> {
    let docs: Vec<Yaml> = load_yaml(text)?.iter().map(sort_yaml).collect();
    emit_yaml(&docs, starts_with_marker(text)).map_err(|e| error_at(text, 0, e))
}

/// YAML → JSON value: one document as itself, several as an array.
pub fn yaml_value(text: &str) -> Result<Value, ParseError> {
    let docs = load_yaml(text)?;
    Ok(match docs.len() {
        0 => Value::Null,
        1 => yaml_to_value(&docs[0]),
        _ => Value::Array(docs.iter().map(yaml_to_value).collect()),
    })
}

pub fn yaml_to_json(text: &str, indent: &str) -> Result<String, ParseError> {
    Ok(pretty_value(&yaml_value(text)?, indent))
}

pub fn json_to_yaml(text: &str) -> Result<String, ParseError> {
    let v = json_value(text)?;
    emit_yaml(&[value_to_yaml(&v)], false).map_err(|e| error_at(text, 0, e))
}

/// Does the text look like it has comments (which formatting drops)?
pub fn yaml_has_comments(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim_start();
        t.starts_with('#') || l.contains(" #") || l.contains("\t#")
    })
}

pub fn describe_yaml(text: &str) -> Result<String, ParseError> {
    let docs = load_yaml(text)?;
    let kind = |y: &Yaml| match y {
        Yaml::Hash(h) => format!("a mapping with {} key{}", h.len(), plural(h.len())),
        Yaml::Array(a) => format!("a sequence of {} item{}", a.len(), plural(a.len())),
        Yaml::Null => "empty (null)".into(),
        _ => "a scalar".into(),
    };
    Ok(match docs.len() {
        0 => "The text has no YAML documents.".into(),
        1 => format!("One document; the root is {}.", kind(&docs[0])),
        n => format!("{n} documents; the first root is {}.", kind(&docs[0])),
    })
}

/// Positions of YAML nodes: (document, path, byte offset). A mapping entry
/// is recorded at its key, then its value.
pub fn yaml_positions(text: &str) -> Result<Vec<(usize, Vec<Seg>, usize)>, ParseError> {
    enum Frame {
        Seq { path: Vec<Seg>, next: usize },
        Map { path: Vec<Seg>, key: Option<Seg>, want_key: bool },
        /// A complex (non-scalar) key: ignored.
        Skip,
    }
    struct Rec<'a> {
        conv: Conv<'a>,
        stack: Vec<Frame>,
        doc: usize,
        out: Vec<(usize, Vec<Seg>, usize)>,
    }
    impl Rec<'_> {
        /// Path of a node starting now, or None when it is a mapping key.
        fn node(&mut self, ev: &Event, at: usize) -> Option<Vec<Seg>> {
            match self.stack.last_mut() {
                None => Some(vec![]),
                Some(Frame::Skip) => None,
                Some(Frame::Seq { path, next }) => {
                    let mut p = path.clone();
                    p.push(Seg::Index(*next));
                    *next += 1;
                    Some(p)
                }
                Some(Frame::Map { path, key, want_key }) => {
                    if *want_key {
                        *want_key = false;
                        let k = match ev {
                            Event::Scalar(s, ..) => Seg::Key(s.clone()),
                            _ => Seg::Key("?".into()),
                        };
                        let mut p = path.clone();
                        p.push(k.clone());
                        *key = Some(k);
                        self.out.push((self.doc, p, at));
                        None
                    } else {
                        *want_key = true;
                        let mut p = path.clone();
                        p.push(key.take().unwrap_or(Seg::Key("?".into())));
                        Some(p)
                    }
                }
            }
        }
    }
    struct Conv<'a> {
        text: &'a str,
        chars: usize,
        bytes: usize,
    }
    impl Conv<'_> {
        fn byte(&mut self, idx: usize) -> usize {
            if idx < self.chars {
                self.chars = 0;
                self.bytes = 0;
            }
            for c in self.text[self.bytes..].chars() {
                if self.chars >= idx {
                    break;
                }
                self.chars += 1;
                self.bytes += c.len_utf8();
            }
            self.bytes
        }
    }
    impl MarkedEventReceiver for Rec<'_> {
        fn on_event(&mut self, ev: Event, mark: Marker) {
            let at = self.conv.byte(mark.index());
            match &ev {
                Event::DocumentStart => self.stack.clear(),
                Event::DocumentEnd => self.doc += 1,
                Event::Scalar(..) | Event::Alias(_) => {
                    if let Some(p) = self.node(&ev, at) {
                        self.out.push((self.doc, p, at));
                    }
                }
                Event::SequenceStart(..) | Event::MappingStart(..) => {
                    let is_key = matches!(self.stack.last(), Some(Frame::Map { want_key: true, .. }));
                    let p = self.node(&ev, at);
                    match p {
                        Some(p) => {
                            self.out.push((self.doc, p.clone(), at));
                            self.stack.push(if matches!(ev, Event::SequenceStart(..)) {
                                Frame::Seq { path: p, next: 0 }
                            } else {
                                Frame::Map { path: p, key: None, want_key: true }
                            });
                        }
                        None => {
                            let _ = is_key;
                            self.stack.push(Frame::Skip);
                        }
                    }
                }
                Event::SequenceEnd | Event::MappingEnd => {
                    self.stack.pop();
                }
                _ => {}
            }
        }
    }
    let mut rec = Rec { conv: Conv { text, chars: 0, bytes: 0 }, stack: Vec::new(), doc: 0, out: Vec::new() };
    let mut parser = Parser::new_from_str(text);
    parser.load(&mut rec, true).map_err(|e| yaml_error(text, &e))?;
    Ok(rec.out)
}

/// The path of the YAML node at byte `pos`.
pub fn yaml_path_at(text: &str, pos: usize) -> Result<Vec<Seg>, ParseError> {
    let recs = yaml_positions(text)?;
    Ok(recs.into_iter().take_while(|(_, _, at)| *at <= pos).last().map(|(_, p, _)| p).unwrap_or_default())
}

/// Byte offset of the node at (`doc`, `segs`).
pub fn yaml_locate(recs: &[(usize, Vec<Seg>, usize)], doc: usize, segs: &[Seg]) -> Option<usize> {
    let norm = |s: &Seg| match s {
        Seg::Index(i) => i.to_string(),
        Seg::Key(k) => k.clone(),
    };
    recs.iter()
        .find(|(d, p, _)| *d == doc && p.len() == segs.len() && p.iter().zip(segs).all(|(a, b)| norm(a) == norm(b)))
        .map(|(_, _, at)| *at)
}

// ---------------------------------------------------------------------------
// JSON Schema generation
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Shape {
    null: bool,
    boolean: bool,
    integer: bool,
    number: bool,
    string: bool,
    /// None: no strings yet; Some(None): strings with different formats.
    format: Option<Option<&'static str>>,
    objects: usize,
    props: Vec<(String, Shape, usize)>,
    prop_index: HashMap<String, usize>,
    array: bool,
    items: Option<Box<Shape>>,
}

fn string_format(s: &str) -> Option<&'static str> {
    let b = s.as_bytes();
    let digits = |r: std::ops::Range<usize>| b.get(r).is_some_and(|x| x.iter().all(u8::is_ascii_digit));
    let is_date = b.len() >= 10 && digits(0..4) && b[4] == b'-' && digits(5..7) && b[7] == b'-' && digits(8..10);
    if is_date && b.len() == 10 {
        return Some("date");
    }
    if is_date && b.len() >= 20 && matches!(b[10], b'T' | b't' | b' ') && digits(11..13) && b[13] == b':' && digits(14..16) && b[16] == b':' && digits(17..19) {
        let mut i = 19;
        if b.get(i) == Some(&b'.') {
            i += 1;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        let tz = &s[i..];
        let offset = tz.len() == 6 && matches!(tz.as_bytes()[0], b'+' | b'-') && tz.as_bytes()[3] == b':' && digits(i + 1..i + 3) && digits(i + 4..i + 6);
        if tz == "Z" || tz == "z" || offset {
            return Some("date-time");
        }
    }
    let hex = |r: &str| r.chars().all(|c| c.is_ascii_hexdigit());
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 5 && [8, 4, 4, 4, 12].iter().zip(&parts).all(|(n, p)| p.len() == *n && hex(p)) {
        return Some("uuid");
    }
    if let Some((user, domain)) = s.split_once('@') {
        if !user.is_empty() && !s.contains(char::is_whitespace) && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') && !domain.contains('@') {
            return Some("email");
        }
    }
    if let Some((scheme, rest)) = s.split_once("://") {
        if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) && !rest.is_empty() && !s.contains(char::is_whitespace) {
            return Some("uri");
        }
    }
    None
}

impl Shape {
    fn add(&mut self, v: &Value) {
        match v {
            Value::Null => self.null = true,
            Value::Bool(_) => self.boolean = true,
            Value::Number(n) => {
                if n.is_i64() || n.is_u64() {
                    self.integer = true;
                } else {
                    self.number = true;
                }
            }
            Value::String(s) => {
                self.string = true;
                let f = string_format(s);
                self.format = match self.format {
                    None => Some(f),
                    Some(prev) if prev == f => Some(f),
                    Some(_) => Some(None),
                };
            }
            Value::Array(a) => {
                self.array = true;
                for it in a {
                    self.items.get_or_insert_with(Default::default).add(it);
                }
            }
            Value::Object(m) => {
                self.objects += 1;
                for (k, v) in m {
                    let i = match self.prop_index.get(k) {
                        Some(i) => *i,
                        None => {
                            self.props.push((k.clone(), Shape::default(), 0));
                            self.prop_index.insert(k.clone(), self.props.len() - 1);
                            self.props.len() - 1
                        }
                    };
                    self.props[i].1.add(v);
                    self.props[i].2 += 1;
                }
            }
        }
    }

    fn schema(&self) -> Value {
        let mut types: Vec<&str> = Vec::new();
        if self.objects > 0 {
            types.push("object");
        }
        if self.array {
            types.push("array");
        }
        if self.string {
            types.push("string");
        }
        if self.number {
            types.push("number");
        } else if self.integer {
            types.push("integer");
        }
        if self.boolean {
            types.push("boolean");
        }
        if self.null {
            types.push("null");
        }
        let mut m = Map::new();
        match types.len() {
            0 => return Value::Object(m),
            1 => {
                m.insert("type".into(), Value::String(types[0].into()));
            }
            _ => {
                m.insert("type".into(), Value::Array(types.iter().map(|t| Value::String((*t).into())).collect()));
            }
        }
        if let Some(Some(f)) = self.format {
            m.insert("format".into(), Value::String(f.into()));
        }
        if self.objects > 0 {
            let mut props = Map::new();
            for (k, s, _) in &self.props {
                props.insert(k.clone(), s.schema());
            }
            m.insert("properties".into(), Value::Object(props));
            let required: Vec<Value> = self.props.iter().filter(|(_, _, n)| *n == self.objects).map(|(k, _, _)| Value::String(k.clone())).collect();
            if !required.is_empty() {
                m.insert("required".into(), Value::Array(required));
            }
        }
        if let Some(items) = &self.items {
            m.insert("items".into(), items.schema());
        }
        Value::Object(m)
    }
}

pub const SCHEMA_DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// Infer a JSON Schema (draft 2020-12) describing `v`. Arrays merge their
/// items; object keys present in every instance are `required`.
pub fn generate_schema(v: &Value) -> Value {
    let mut shape = Shape::default();
    shape.add(v);
    let mut m = Map::new();
    m.insert("$schema".into(), Value::String(SCHEMA_DRAFT.into()));
    if let Value::Object(body) = shape.schema() {
        m.extend(body);
    }
    Value::Object(m)
}

// ---------------------------------------------------------------------------
// JSON Schema validation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct SchemaProblem {
    pub path: Vec<Seg>,
    pub message: String,
}

/// `$ref` loader: local files only (JSON or YAML), never network.
struct LocalLoader;

impl boon::UrlLoader for LocalLoader {
    fn load(&self, url: &str) -> Result<Value, Box<dyn std::error::Error>> {
        let Some(path) = crate::markdown::path_from_file_url(url) else {
            return Err(format!("{url}: only local schema files can be loaded").into());
        };
        let Some(real) = crate::markdown::safe_local_path(&path) else {
            return Err(format!("{}: not found, or a network location (not loaded)", path.display()).into());
        };
        let text = std::fs::read_to_string(&real)?;
        schema_value(&text, &path).map_err(|e| e.into())
    }
}

/// A schema document: JSON, or YAML for .yaml/.yml files (or when it isn't
/// JSON).
pub fn schema_value(text: &str, path: &Path) -> Result<Value, String> {
    let yaml_ext = path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"));
    if !yaml_ext {
        match json_value(text) {
            Ok(v) => return Ok(v),
            Err(e) if !text.trim_start().starts_with(['{', '[']) => {
                if let Ok(v) = yaml_value(text) {
                    return Ok(v);
                }
                return Err(format!("the schema is not valid JSON: {e}"));
            }
            Err(e) => return Err(format!("the schema is not valid JSON: {e}")),
        }
    }
    yaml_value(text).map_err(|e| format!("the schema is not valid YAML: {e}"))
}

/// Check `instance` against `schema`. `schema_location` is the schema's
/// file path (relative `$ref`s resolve against it), or None for a schema
/// that isn't saved. Err is a problem with the schema itself.
pub fn validate_with_schema(instance: &Value, schema: &Value, schema_location: Option<&Path>) -> Result<Vec<SchemaProblem>, String> {
    let loc = match schema_location {
        Some(p) => p.to_string_lossy().into_owned(),
        None => "urn:rusty-notepad:untitled-schema".to_string(),
    };
    let mut c = boon::Compiler::new();
    c.set_default_draft(boon::Draft::V2020_12);
    c.enable_format_assertions();
    c.use_loader(Box::new(LocalLoader));
    c.add_resource(&loc, schema.clone()).map_err(|e| format!("{e:#}"))?;
    let mut schemas = boon::Schemas::new();
    let idx = c.compile(&loc, &mut schemas).map_err(|e| format!("{e:#}"))?;
    let Err(err) = schemas.validate(instance, idx) else { return Ok(vec![]) };
    fn leaves(e: &boon::ValidationError, out: &mut Vec<SchemaProblem>) {
        if e.causes.is_empty() {
            let path = e
                .instance_location
                .tokens
                .iter()
                .map(|t| match t {
                    boon::InstanceToken::Prop(p) => Seg::Key(p.to_string()),
                    boon::InstanceToken::Item(i) => Seg::Index(*i),
                })
                .collect();
            let p = SchemaProblem { path, message: e.kind.to_string() };
            if !out.contains(&p) {
                out.push(p);
            }
        } else {
            for c in &e.causes {
                leaves(c, out);
            }
        }
    }
    let mut out = Vec::new();
    leaves(&err, &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_keeps_numbers_escapes_and_order() {
        let src = r#"{"b":1.50,"a":[1,2,{"x":"\u00e9\n"}],"big":123456789012345678901234567890,"e":{},"f":[]}"#;
        let out = format_json(src, "  ").unwrap();
        assert_eq!(
            out,
            "{\n  \"b\": 1.50,\n  \"a\": [\n    1,\n    2,\n    {\n      \"x\": \"\\u00e9\\n\"\n    }\n  ],\n  \"big\": 123456789012345678901234567890,\n  \"e\": {},\n  \"f\": []\n}"
        );
        assert_eq!(compress_json(&out).unwrap(), src);
        assert_eq!(compress_json(" [ 1 , \"a b\" ] ").unwrap(), "[1,\"a b\"]");
    }

    #[test]
    fn sort_keys_recursively() {
        let out = sort_json(r#"{"b":{"z":1,"y":2},"a":[{"d":1,"c":2}]}"#, "\t").unwrap();
        assert_eq!(compress_json(&out).unwrap(), r#"{"a":[{"c":2,"d":1}],"b":{"y":2,"z":1}}"#);
        assert!(out.contains("\n\t\"a\": ["));
    }

    #[test]
    fn errors_have_positions() {
        let e = parse_json("{\n  \"a\": 1,\n  \"b\": tru\n}").unwrap_err();
        assert_eq!((e.line, e.col), (3, 8), "{e}");
        assert!(e.msg.contains("true"));
        let e = parse_json("[1, 2,]").unwrap_err();
        assert!(e.msg.contains("trailing comma") && e.col == 7, "{e}");
        let e = parse_json("{'a': 1}").unwrap_err();
        assert!(e.msg.contains("double-quoted"), "{e}");
        assert!(parse_json("").unwrap_err().msg.contains("empty"));
        assert!(parse_json("01").unwrap_err().msg.contains("leading zeros"));
        assert!(parse_json("\"a\tb\"").unwrap_err().msg.contains("control"));
        assert!(parse_json("{} x").unwrap_err().msg.contains("after the JSON value"));
        assert!(parse_json("\"\\ud800\"").unwrap_err().msg.contains("surrogate"));
        assert!(parse_json("\u{feff}{\"é\":\"\\ud83d\\ude00\"}").is_ok());
        let deep = "[".repeat(600) + &"]".repeat(600);
        assert!(parse_json(&deep).unwrap_err().msg.contains("nesting"));
    }

    #[test]
    fn duplicates_and_summary() {
        let d = parse_json(r#"{"a":1,"b":[true,null],"a":2}"#).unwrap();
        assert_eq!(d.duplicates, vec![("a".to_string(), 23)]);
        assert_eq!(describe_json(&d), "The root is an object with 3 keys; 6 values in total, nested 3 levels deep.");
        assert_eq!(json_value(r#"{"a":1,"a":2}"#).unwrap(), serde_json::json!({"a": 2}));
    }

    #[test]
    fn string_escaping() {
        assert_eq!(escape_json_string("say \"hi\"\n\t\\"), r#""say \"hi\"\n\t\\""#);
        assert_eq!(unescape_json_string(r#""{\"a\":1}\n""#).unwrap(), "{\"a\":1}\n");
        assert_eq!(unescape_json_string(r#"tab\there"#).unwrap(), "tab\there");
        assert!(unescape_json_string(r#""a"b""#).is_err());
    }

    #[test]
    fn paths() {
        let text = r#"{"store": {"book": [{"title": "A"}, {"first name": "B"}]}}"#;
        let d = parse_json(text).unwrap();
        let pos = text.find("\"B\"").unwrap() + 1;
        let p = json_path_at(&d.root, pos);
        assert_eq!(jsonpath_string(&p), "$.store.book[1]['first name']");
        assert_eq!(pointer_string(&p), "/store/book/1/first name");
        assert_eq!(parse_path("$.store.book[1]['first name']").unwrap(), p);
        assert_eq!(parse_path("store.book[1]").unwrap(), vec![Seg::Key("store".into()), Seg::Key("book".into()), Seg::Index(1)]);
        let (s, e) = json_locate(&d.root, &parse_path("/store/book/1/first name").unwrap()).unwrap();
        assert_eq!(&text[s..e], r#""first name": "B""#);
        assert_eq!(json_locate(&d.root, &parse_path("$.store.book[5]").unwrap()), None);
        assert_eq!(pointer_string(&[Seg::Key("a/b~c".into())]), "/a~1b~0c");
        assert_eq!(parse_path("/a~1b~0c").unwrap(), vec![Seg::Key("a/b~c".into())]);
        assert!(parse_path("$.a[x]").is_err());
    }

    #[test]
    fn yaml_round_trips() {
        let y = "name: demo\nitems:\n  - 1\n  - two\n  - {a: true}\nempty: ~\nratio: 0.5\n";
        let v = yaml_value(y).unwrap();
        assert_eq!(v, serde_json::json!({"name": "demo", "items": [1, "two", {"a": true}], "empty": null, "ratio": 0.5}));
        let j = yaml_to_json(y, "  ").unwrap();
        assert!(j.starts_with("{\n  \"name\": \"demo\""), "{j}");
        let back = json_to_yaml(&j).unwrap();
        assert_eq!(yaml_value(&back).unwrap(), v);
        assert!(!back.starts_with("---"), "{back}");
        let f = format_yaml("a:   1\nb: [p,   q]\n").unwrap();
        assert_eq!(f, "a: 1\nb:\n  - p\n  - q\n");
        assert_eq!(format_yaml("v: [y, \"no\"]\n").unwrap(), "v:\n  - \"y\"\n  - \"no\"\n");
        assert!(format_yaml("---\na: 1\n").unwrap().starts_with("---"));
        let multi = format_yaml("a: 1\n---\nb: 2\n").unwrap();
        assert_eq!(multi.matches("---").count(), 2, "{multi}");
        assert_eq!(yaml_value("a: 1\n---\nb: 2\n").unwrap(), serde_json::json!([{"a": 1}, {"b": 2}]));
        assert_eq!(sort_yaml_text("b: 1\na: {d: 1, c: 2}\n").unwrap(), "a:\n  c: 2\n  d: 1\nb: 1\n");
        let anchors = yaml_value("base: &b {x: 1}\nuse: *b\n").unwrap();
        assert_eq!(anchors["use"], serde_json::json!({"x": 1}));
    }

    #[test]
    fn yaml_errors_and_positions() {
        let e = load_yaml("a: 1\nb: [1, 2\nc: 3\n").unwrap_err();
        assert!(e.line >= 2, "{e}");
        let e = load_yaml("a: 1\n  b: 2\n").unwrap_err();
        assert_eq!(e.line, 2, "{e}");
        let text = "server:\n  ports:\n    - 80\n    - 443\n  name: é x\n";
        let recs = yaml_positions(text).unwrap();
        let at = yaml_locate(&recs, 0, &[Seg::Key("server".into()), Seg::Key("ports".into()), Seg::Index(1)]).unwrap();
        assert_eq!(&text[at..at + 3], "443");
        let at = yaml_locate(&recs, 0, &[Seg::Key("server".into()), Seg::Key("name".into())]).unwrap();
        assert_eq!(&text[at..at + 4], "name");
        let p = yaml_path_at(text, text.find("443").unwrap() + 1).unwrap();
        assert_eq!(jsonpath_string(&p), "$.server.ports[1]");
        let p = yaml_path_at(text, text.find("é").unwrap()).unwrap();
        assert_eq!(jsonpath_string(&p), "$.server.name");
        assert!(yaml_has_comments("a: 1 # note\n") && !yaml_has_comments("a: '#1'\n"));
        assert_eq!(describe_yaml("a: 1\n---\n- x\n").unwrap(), "2 documents; the first root is a mapping with 1 key.");
    }

    #[test]
    fn yaml_bombs_and_depth_are_refused() {
        let mut bomb = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
        for i in 1..9 {
            bomb.push_str(&format!("a{i}: &a{i} [*a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}]\n", p = i - 1));
        }
        let e = load_yaml(&bomb).unwrap_err();
        assert!(e.msg.contains("expand"), "{e}");
        let deep = "[".repeat(600) + &"]".repeat(600);
        let e = load_yaml(&deep).unwrap_err();
        assert!(e.msg.contains("nesting") || e.msg.contains("recursion"), "{e}");
        let block: String = (0..600).map(|i| format!("{}- \n", "  ".repeat(i))).collect();
        let e = load_yaml(&block).unwrap_err();
        assert!(e.msg.contains("nesting") || e.msg.contains("recursion"), "{e}");
        // Ordinary aliases are fine.
        assert!(load_yaml("a: &x {k: 1}\nb: *x\nc: *x\n").is_ok());
        // Neither half is too deep alone, but the alias expands in place.
        // (The scanner itself stops flow nesting past ~250 levels.)
        let half = |inner: &str| "[".repeat(200) + inner + &"]".repeat(200);
        let stacked = format!("a: &a {}\nb: &b {}\nc: {}\n", half("1"), half("*a"), half("*b"));
        let e = load_yaml(&stacked).unwrap_err();
        assert!(e.msg.contains("nesting"), "{e}");
        assert!(load_yaml(&format!("a: &a {}\nb: [*a]\n", half("1"))).is_ok());
        assert!(crate::markdown::is_network_path(Path::new("/NET/host/x")));
        assert!(crate::markdown::is_network_path(Path::new("/system/volumes/data/Network/x")));
        // Spellings the name check can't see are caught by the file system
        // type (/net is an autofs mount); ordinary paths still resolve.
        assert_eq!(crate::markdown::safe_local_path(Path::new("/System/Volumes/Data/ne\u{0074}/somehost/x")), None);
        assert_eq!(crate::markdown::safe_local_path(Path::new("/\u{017f}ystem/Volumes/Data/net/somehost/x")), None);
        assert!(crate::markdown::safe_local_path(&std::env::temp_dir()).is_some());
        // Paths with .. can't reach network mounts.
        assert_eq!(crate::markdown::safe_local_path(Path::new("/tmp/../net/somehost/x.json")), None);
    }

    #[test]
    fn schema_generation() {
        let v = serde_json::json!({
            "id": 1, "name": "x", "price": 9.5, "tags": ["a"], "when": "2024-05-01T10:00:00Z",
            "items": [{"sku": "a", "qty": 1}, {"sku": "b", "note": null}], "contact": "me@example.com"
        });
        let s = generate_schema(&v);
        assert_eq!(s["$schema"], SCHEMA_DRAFT);
        assert_eq!(s["type"], "object");
        assert_eq!(s["properties"]["id"]["type"], "integer");
        assert_eq!(s["properties"]["price"]["type"], "number");
        assert_eq!(s["properties"]["tags"]["items"]["type"], "string");
        assert_eq!(s["properties"]["when"]["format"], "date-time");
        assert_eq!(s["properties"]["contact"]["format"], "email");
        assert_eq!(s["properties"]["items"]["items"]["required"], serde_json::json!(["sku"]));
        assert_eq!(s["properties"]["items"]["items"]["properties"]["note"]["type"], "null");
        assert_eq!(s["required"].as_array().unwrap().len(), 7);
        let keys: Vec<&String> = s["properties"].as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "id"); // document order is kept
        // The generated schema accepts the document it came from.
        assert_eq!(validate_with_schema(&v, &s, None).unwrap(), vec![]);
        assert_eq!(string_format("2024-05-01"), Some("date"));
        assert_eq!(string_format("123e4567-e89b-12d3-a456-426614174000"), Some("uuid"));
        assert_eq!(string_format("https://x.org/a"), Some("uri"));
        assert_eq!(string_format("hello"), None);
    }

    #[test]
    fn schema_validation() {
        let schema = serde_json::json!({
            "type": "object",
            "required": ["name", "age"],
            "properties": {"name": {"type": "string"}, "age": {"type": "integer", "minimum": 0}, "mail": {"format": "email"}},
            "additionalProperties": false
        });
        let ok = serde_json::json!({"name": "a", "age": 3});
        assert!(validate_with_schema(&ok, &schema, None).unwrap().is_empty());
        let bad = serde_json::json!({"name": 1, "age": -1, "mail": "nope", "x": 0});
        let probs = validate_with_schema(&bad, &schema, None).unwrap();
        let paths: Vec<String> = probs.iter().map(|p| pointer_string(&p.path)).collect();
        assert!(paths.contains(&"/name".to_string()) && paths.contains(&"/age".to_string()) && paths.contains(&"/mail".to_string()), "{probs:?}");
        assert!(probs.iter().any(|p| p.path.is_empty()), "additionalProperties is reported at the root: {probs:?}");
        let missing = validate_with_schema(&serde_json::json!({}), &schema, None).unwrap();
        assert!(missing.iter().any(|p| p.message.contains("name") && p.message.contains("age")), "{missing:?}");
        // A broken schema is an error, not a list of problems.
        assert!(validate_with_schema(&ok, &serde_json::json!({"type": 12}), None).is_err());
        // Remote $refs are never fetched.
        let remote = serde_json::json!({"$ref": "https://example.com/schema.json"});
        let e = validate_with_schema(&ok, &remote, None).unwrap_err();
        assert!(e.contains("example.com"), "{e}");
    }

    #[test]
    fn schema_files_with_refs() {
        let dir = std::env::temp_dir().join(format!("rn-schema-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("defs.yaml"), "$defs:\n  pos:\n    type: integer\n    minimum: 1\n").unwrap();
        let main = dir.join("main.json");
        let text = r#"{"type":"array","items":{"$ref":"defs.yaml#/$defs/pos"}}"#;
        std::fs::write(&main, text).unwrap();
        let schema = schema_value(text, &main).unwrap();
        let probs = validate_with_schema(&serde_json::json!([1, 0, 2]), &schema, Some(&main)).unwrap();
        assert_eq!(probs.len(), 1, "{probs:?}");
        assert_eq!(probs[0].path, vec![Seg::Index(1)]);
        assert_eq!(schema_value("type: string\n", &dir.join("s.yml")).unwrap(), serde_json::json!({"type": "string"}));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
