//! XML text tools (Tools ▸ XML): pretty print, linearize, the XPath of the
//! caret, namespace bindings for XPath, entity escaping and XML → JSON.
//!
//! Formatting works on the original tokens, so tags, attribute order and
//! quoting, entities, comments and CDATA are kept exactly; only the
//! whitespace between elements changes. Elements with mixed content (text
//! next to child elements) or `xml:space="preserve"` are left untouched,
//! since whitespace there is part of the content. Well-formedness is
//! checked with libxml2 (`xmllib`) before any rewrite.

use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    /// `<name …>`: (name, attributes as (name, start, end of value))
    Start(String, Vec<(String, usize, usize)>),
    /// `<name …/>`
    Empty(String, Vec<(String, usize, usize)>),
    End(String),
    Text,
    /// Comment, CDATA, processing instruction, DOCTYPE.
    Other,
    CData,
}

#[derive(Debug, Clone)]
struct Token {
    kind: Tok,
    start: usize,
    end: usize,
}

fn find_from(s: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    s.get(from..)?.windows(pat.len()).position(|w| w == pat).map(|p| p + from)
}

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let s = text.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < s.len() {
        if s[i] != b'<' {
            let st = i;
            while i < s.len() && s[i] != b'<' {
                i += 1;
            }
            out.push(Token { kind: Tok::Text, start: st, end: i });
            continue;
        }
        let st = i;
        let rest = &s[i..];
        let (kind, end) = if rest.starts_with(b"<!--") {
            (Tok::Other, find_from(s, i + 4, b"-->").ok_or("unterminated comment")? + 3)
        } else if rest.starts_with(b"<![CDATA[") {
            (Tok::CData, find_from(s, i + 9, b"]]>").ok_or("unterminated CDATA section")? + 3)
        } else if rest.starts_with(b"<?") {
            (Tok::Other, find_from(s, i + 2, b"?>").ok_or("unterminated processing instruction")? + 2)
        } else if rest.starts_with(b"<!") {
            // DOCTYPE (with an optional [internal subset]).
            let mut j = i + 2;
            let mut depth = 0i32;
            let mut quote = 0u8;
            loop {
                let c = *s.get(j).ok_or("unterminated DOCTYPE")?;
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                } else if s[j..].starts_with(b"<!--") {
                    j = find_from(s, j + 4, b"-->").ok_or("unterminated comment")? + 2;
                } else {
                    match c {
                        b'"' | b'\'' => quote = c,
                        b'[' => depth += 1,
                        b']' => depth -= 1,
                        b'>' if depth <= 0 => break,
                        _ => {}
                    }
                }
                j += 1;
            }
            (Tok::Other, j + 1)
        } else if rest.starts_with(b"</") {
            let e = find_from(s, i, b">").ok_or("unterminated end tag")?;
            (Tok::End(text[i + 2..e].trim().to_string()), e + 1)
        } else {
            // Start or empty-element tag, with attributes.
            let mut j = i + 1;
            while j < s.len() && !s[j].is_ascii_whitespace() && s[j] != b'>' && s[j] != b'/' {
                j += 1;
            }
            let name = text[i + 1..j].to_string();
            let mut attrs = Vec::new();
            loop {
                while j < s.len() && s[j].is_ascii_whitespace() {
                    j += 1;
                }
                match s.get(j) {
                    None => return Err("unterminated start tag".into()),
                    Some(b'>') => break,
                    Some(b'/') if s.get(j + 1) == Some(&b'>') => break,
                    _ => {}
                }
                let an = j;
                while j < s.len() && !s[j].is_ascii_whitespace() && s[j] != b'=' && s[j] != b'>' {
                    j += 1;
                }
                let aname = text[an..j].to_string();
                while j < s.len() && s[j].is_ascii_whitespace() {
                    j += 1;
                }
                if s.get(j) != Some(&b'=') {
                    return Err(format!("attribute {aname} has no value"));
                }
                j += 1;
                while j < s.len() && s[j].is_ascii_whitespace() {
                    j += 1;
                }
                let q = *s.get(j).ok_or("unterminated start tag")?;
                if q != b'"' && q != b'\'' {
                    return Err(format!("attribute {aname} is not quoted"));
                }
                let ve = s[j + 1..].iter().position(|c| *c == q).ok_or("unterminated attribute value")? + j + 1;
                attrs.push((aname, an, ve + 1));
                j = ve + 1;
            }
            if s[j] == b'/' {
                (Tok::Empty(name, attrs), j + 2)
            } else {
                (Tok::Start(name, attrs), j + 1)
            }
        };
        out.push(Token { kind, start: st, end });
        i = end;
    }
    Ok(out)
}

#[derive(Debug)]
enum Node {
    Element(Element),
    Text { start: usize, end: usize },
    CData { start: usize, end: usize },
    Other { start: usize, end: usize },
}

#[derive(Debug)]
struct Element {
    name: String,
    attrs: Vec<(String, usize, usize)>,
    /// Whole element, start tag to end tag.
    start: usize,
    end: usize,
    /// End of the start tag.
    start_tag_end: usize,
    children: Vec<Node>,
    empty_tag: bool,
}

fn build(text: &str) -> Result<Vec<Node>, String> {
    let toks = tokenize(text)?;
    let mut stack: Vec<Element> = Vec::new();
    let mut top: Vec<Node> = Vec::new();
    fn push(stack: &mut [Element], top: &mut Vec<Node>, n: Node) {
        match stack.last_mut() {
            Some(e) => e.children.push(n),
            None => top.push(n),
        }
    }
    for t in toks {
        match t.kind {
            Tok::Start(name, attrs) => stack.push(Element { name, attrs, start: t.start, end: t.end, start_tag_end: t.end, children: vec![], empty_tag: false }),
            Tok::Empty(name, attrs) => {
                let e = Element { name, attrs, start: t.start, end: t.end, start_tag_end: t.end, children: vec![], empty_tag: true };
                push(&mut stack, &mut top, Node::Element(e));
            }
            Tok::End(name) => {
                let mut e = stack.pop().ok_or_else(|| format!("unexpected </{name}>"))?;
                if e.name != name {
                    return Err(format!("</{name}> does not match <{}>", e.name));
                }
                e.end = t.end;
                push(&mut stack, &mut top, Node::Element(e));
            }
            Tok::Text => push(&mut stack, &mut top, Node::Text { start: t.start, end: t.end }),
            Tok::CData => push(&mut stack, &mut top, Node::CData { start: t.start, end: t.end }),
            Tok::Other => push(&mut stack, &mut top, Node::Other { start: t.start, end: t.end }),
        }
    }
    if let Some(e) = stack.last() {
        return Err(format!("<{}> is not closed", e.name));
    }
    Ok(top)
}

fn is_blank(text: &str, start: usize, end: usize) -> bool {
    text[start..end].chars().all(char::is_whitespace)
}

struct Fmt<'a> {
    text: &'a str,
    out: String,
    indent: Option<&'a str>,
}

impl Fmt<'_> {
    fn newline(&mut self, level: usize) {
        if let Some(ind) = self.indent {
            if !self.out.is_empty() {
                self.out.push('\n');
            }
            for _ in 0..level {
                self.out.push_str(ind);
            }
        }
    }

    fn raw(&mut self, start: usize, end: usize) {
        self.out.push_str(&self.text[start..end]);
    }

    fn element(&mut self, e: &Element, level: usize) {
        if e.empty_tag || e.children.is_empty() {
            return self.raw(e.start, e.end);
        }
        let preserve = e.attrs.iter().any(|(n, s, en)| n == "xml:space" && self.text[*s..*en].contains("preserve"));
        let has_text = e.children.iter().any(|c| matches!(c, Node::Text { start, end } if !is_blank(self.text, *start, *end)) || matches!(c, Node::CData { .. }));
        let has_markup = e.children.iter().any(|c| matches!(c, Node::Element(_) | Node::Other { .. }));
        // Text-only content, mixed content and preserved space: as written.
        if preserve || has_text || !has_markup {
            return self.raw(e.start, e.end);
        }
        self.raw(e.start, e.start_tag_end);
        for c in &e.children {
            self.node(c, level + 1);
        }
        self.newline(level);
        let end_tag_start = self.text[..e.end].rfind("</").unwrap_or(e.end);
        self.raw(end_tag_start, e.end);
    }

    fn node(&mut self, n: &Node, level: usize) {
        match n {
            Node::Text { start, end } => {
                if !is_blank(self.text, *start, *end) {
                    self.newline(level);
                    let t = self.text[*start..*end].trim();
                    self.out.push_str(t);
                }
            }
            Node::CData { start, end } | Node::Other { start, end } => {
                self.newline(level);
                self.raw(*start, *end);
            }
            Node::Element(e) => {
                self.newline(level);
                self.element(e, level);
            }
        }
    }
}

fn emit(text: &str, indent: Option<&str>) -> Result<String, String> {
    let nodes = build(text)?;
    let mut f = Fmt { text, out: String::with_capacity(text.len() + text.len() / 4), indent };
    for n in &nodes {
        f.node(n, 0);
    }
    Ok(f.out)
}

/// Pretty print (the text must be well-formed; see `xmllib::check`).
pub fn format_xml(text: &str, indent: &str) -> Result<String, String> {
    emit(text, Some(indent))
}

/// Remove the whitespace between elements.
pub fn linearize_xml(text: &str) -> Result<String, String> {
    emit(text, None)
}

/// XPath of the caret, like `/catalog/book[2]/title` (`[n]` only where
/// there are several siblings of that name), ending in `/@attr` when the
/// caret is on an attribute.
pub fn xpath_at(text: &str, pos: usize) -> Result<String, String> {
    let nodes = build(text)?;
    let mut path = String::new();
    let mut level: &[Node] = &nodes;
    loop {
        let elems: Vec<&Element> = level.iter().filter_map(|n| if let Node::Element(e) = n { Some(e) } else { None }).collect();
        let Some(e) = elems.iter().find(|e| e.start <= pos && pos < e.end.max(e.start + 1)) else { break };
        let same: Vec<&&Element> = elems.iter().filter(|x| x.name == e.name).collect();
        path.push('/');
        path.push_str(&e.name);
        if same.len() > 1 {
            let idx = same.iter().position(|x| std::ptr::eq(**x, *e)).unwrap_or(0) + 1;
            path.push_str(&format!("[{idx}]"));
        }
        if pos < e.start_tag_end {
            if let Some((a, _, _)) = e.attrs.iter().find(|(_, s, en)| *s <= pos && pos < *en) {
                path.push_str("/@");
                path.push_str(a);
            }
            break;
        }
        level = &e.children;
    }
    if path.is_empty() {
        path.push('/');
    }
    Ok(path)
}

/// Namespace declarations (prefix, uri) for XPath. The default namespace
/// is bound to the prefix "default" (XPath 1.0 has no default namespace).
pub fn namespaces(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let Ok(toks) = tokenize(text) else { return out };
    for t in toks {
        let (Tok::Start(_, attrs) | Tok::Empty(_, attrs)) = &t.kind else { continue };
        for (name, _, end) in attrs {
            let prefix = if name == "xmlns" {
                "default".to_string()
            } else if let Some(p) = name.strip_prefix("xmlns:") {
                p.to_string()
            } else {
                continue;
            };
            let raw = &text[..*end];
            let q = raw.as_bytes()[raw.len() - 1] as char;
            let vstart = raw[..raw.len() - 1].rfind(q).map(|i| i + 1).unwrap_or(raw.len());
            let uri = unescape_xml(&raw[vstart..raw.len() - 1]);
            if !uri.is_empty() && !out.iter().any(|(p, _)| *p == prefix) {
                out.push((prefix, uri));
            }
        }
    }
    out
}

/// `xsi:schemaLocation` / `xsi:noNamespaceSchemaLocation` file hints.
pub fn schema_hints(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(toks) = tokenize(text) else { return out };
    for t in toks {
        let (Tok::Start(_, attrs) | Tok::Empty(_, attrs)) = &t.kind else { continue };
        for (name, s, end) in attrs {
            let local = name.rsplit(':').next().unwrap_or(name);
            if local != "schemaLocation" && local != "noNamespaceSchemaLocation" {
                continue;
            }
            let raw = &text[*s..*end];
            let Some(eq) = raw.find('=') else { continue };
            let v = unescape_xml(raw[eq + 1..].trim().trim_matches(['"', '\'']));
            let parts: Vec<&str> = v.split_whitespace().collect();
            if local == "schemaLocation" {
                // namespace location pairs
                out.extend(parts.chunks(2).filter_map(|c| c.get(1)).map(|s| s.to_string()));
            } else {
                out.extend(parts.iter().map(|s| s.to_string()));
            }
        }
        break; // hints live on the root element
    }
    out
}

/// Does the text declare a DOCTYPE?
pub fn has_doctype(text: &str) -> bool {
    tokenize(text).map(|t| t.iter().any(|t| t.kind == Tok::Other && text[t.start..].starts_with("<!DOCTYPE"))).unwrap_or(false)
}

pub fn escape_xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            _ => o.push(c),
        }
    }
    o
}

/// The five predefined entities and character references; other entities
/// are left as they are.
pub fn unescape_xml(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o.push_str(&rest[..i]);
        let after = &rest[i..];
        let Some(semi) = after.find(';').filter(|n| *n <= 12) else {
            o.push('&');
            rest = &after[1..];
            continue;
        };
        let ent = &after[1..semi];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                o.push(c);
                rest = &after[semi + 1..];
            }
            None => {
                o.push('&');
                rest = &after[1..];
            }
        }
    }
    o.push_str(rest);
    o
}

/// XML → JSON: `{"root": {...}}`; attributes become `"@name"`, text next
/// to attributes or child elements becomes `"#text"`, repeated child
/// elements become arrays, and an element with only text becomes a string.
pub fn xml_to_json(text: &str) -> Result<Value, String> {
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opt).map_err(|e| e.to_string())?;
    fn qname(n: &roxmltree::Node) -> String {
        let tn = n.tag_name();
        match tn.namespace().and_then(|ns| n.lookup_prefix(ns)) {
            Some(p) if !p.is_empty() => format!("{p}:{}", tn.name()),
            _ => tn.name().to_string(),
        }
    }
    fn conv(n: roxmltree::Node, depth: usize) -> Value {
        let text: String = n.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect::<String>().trim().to_string();
        let kids: Vec<roxmltree::Node> = n.children().filter(|c| c.is_element()).collect();
        if n.attributes().len() == 0 && kids.is_empty() {
            return if text.is_empty() { Value::Null } else { Value::String(text) };
        }
        let mut m = Map::new();
        for a in n.attributes() {
            let name = match a.namespace().and_then(|ns| n.lookup_prefix(ns)) {
                Some(p) if !p.is_empty() => format!("@{p}:{}", a.name()),
                _ => format!("@{}", a.name()),
            };
            m.insert(name, Value::String(a.value().to_string()));
        }
        if depth < 500 {
            for k in kids {
                let key = qname(&k);
                let v = conv(k, depth + 1);
                // conv() never returns an array, so an array here means the
                // name was repeated.
                match m.get_mut(&key) {
                    Some(Value::Array(a)) => a.push(v),
                    Some(existing) => {
                        let prev = existing.take();
                        *existing = Value::Array(vec![prev, v]);
                    }
                    None => {
                        m.insert(key, v);
                    }
                }
            }
        }
        if !text.is_empty() {
            m.insert("#text".into(), Value::String(text));
        }
        Value::Object(m)
    }
    let root = doc.root_element();
    let mut m = Map::new();
    m.insert(qname(&root), conv(root, 0));
    Ok(Value::Object(m))
}

/// One-line description of a well-formed document.
pub fn describe_xml(text: &str) -> String {
    let Ok(nodes) = build(text) else { return String::new() };
    fn walk(ns: &[Node], depth: usize, count: &mut usize, max: &mut usize) {
        for n in ns {
            if let Node::Element(e) = n {
                *count += 1;
                *max = (*max).max(depth);
                walk(&e.children, depth + 1, count, max);
            }
        }
    }
    let (mut count, mut max) = (0, 0);
    walk(&nodes, 1, &mut count, &mut max);
    let root = nodes.iter().find_map(|n| if let Node::Element(e) = n { Some(e.name.clone()) } else { None }).unwrap_or_default();
    format!("Root element <{root}>; {count} element{} in total, nested {max} level{} deep.", if count == 1 { "" } else { "s" }, if max == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_print_keeps_tokens() {
        let src = "<?xml version=\"1.0\"?><!-- c --><root a='1'  b=\"x &amp; y\"><item id=\"1\">text &lt; 5</item><empty/><e></e><mixed>Hello <b>you</b>!</mixed><c><![CDATA[ <raw> ]]></c><pre xml:space=\"preserve\">  <x/>  </pre></root>";
        let out = format_xml(src, "  ").unwrap();
        assert_eq!(
            out,
            "<?xml version=\"1.0\"?>\n<!-- c -->\n<root a='1'  b=\"x &amp; y\">\n  <item id=\"1\">text &lt; 5</item>\n  <empty/>\n  <e></e>\n  <mixed>Hello <b>you</b>!</mixed>\n  <c><![CDATA[ <raw> ]]></c>\n  <pre xml:space=\"preserve\">  <x/>  </pre>\n</root>"
        );
        // Re-formatting is stable; linearizing gives back the original.
        assert_eq!(format_xml(&out, "  ").unwrap(), out);
        assert_eq!(linearize_xml(&out).unwrap(), src);
        // CDATA next to elements is character data: mixed content, kept as is.
        let mixed = "<r><a/><![CDATA[x]]></r>";
        assert_eq!(format_xml(mixed, " ").unwrap(), mixed);
    }

    #[test]
    fn reindents_existing_whitespace() {
        let src = "<a>\n<b>\n      <c>1</c>\n</b>\n    </a>\n";
        assert_eq!(format_xml(src, "\t").unwrap(), "<a>\n\t<b>\n\t\t<c>1</c>\n\t</b>\n</a>");
        let dt = "<!DOCTYPE a [\n <!ELEMENT a (#PCDATA)> <!-- ] > -->\n]><a>x</a>";
        assert_eq!(format_xml(dt, " ").unwrap(), "<!DOCTYPE a [\n <!ELEMENT a (#PCDATA)> <!-- ] > -->\n]>\n<a>x</a>");
        assert!(format_xml("<a><b></a>", " ").is_err());
    }

    #[test]
    fn xpath_of_caret() {
        let t = "<lib>\n <book id=\"1\"><t>A</t></book>\n <book id=\"2\"><t>B</t></book>\n <mag/>\n</lib>";
        assert_eq!(xpath_at(t, t.find("B").unwrap()).unwrap(), "/lib/book[2]/t");
        assert_eq!(xpath_at(t, t.find("id=\"2").unwrap() + 1).unwrap(), "/lib/book[2]/@id");
        assert_eq!(xpath_at(t, t.find("<mag").unwrap() + 2).unwrap(), "/lib/mag");
        assert_eq!(xpath_at(t, 2).unwrap(), "/lib");
    }

    #[test]
    fn namespaces_and_hints() {
        let t = r#"<r xmlns="urn:d" xmlns:x="urn:x" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:schemaLocation="urn:d d.xsd urn:x x.xsd"><x:a/></r>"#;
        let ns = namespaces(t);
        assert!(ns.contains(&("default".into(), "urn:d".into())) && ns.contains(&("x".into(), "urn:x".into())), "{ns:?}");
        assert_eq!(schema_hints(t), vec!["d.xsd".to_string(), "x.xsd".to_string()]);
        assert_eq!(schema_hints(r#"<r xsi:noNamespaceSchemaLocation="s.xsd"/>"#), vec!["s.xsd".to_string()]);
        assert!(has_doctype("<!DOCTYPE r SYSTEM \"r.dtd\"><r/>") && !has_doctype("<r/>"));
    }

    #[test]
    fn escaping() {
        assert_eq!(escape_xml("a<b & \"c\" 'd'>"), "a&lt;b &amp; &quot;c&quot; &apos;d&apos;&gt;");
        assert_eq!(unescape_xml("a&lt;b &amp;amp; &#65;&#x42; &nbsp; & x"), "a<b &amp; AB &nbsp; & x");
    }

    #[test]
    fn to_json() {
        let v = xml_to_json(r#"<lib xmlns:x="urn:x"><book id="1"><t>A</t></book><book id="2"><t>B</t><x:n>z</x:n></book><note>hi</note><e/></lib>"#).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"lib": {
                "book": [{"@id": "1", "t": "A"}, {"@id": "2", "t": "B", "x:n": "z"}],
                "note": "hi", "e": null
            }})
        );
        let v = xml_to_json("<p lang=\"en\">Hello</p>").unwrap();
        assert_eq!(v, serde_json::json!({"p": {"@lang": "en", "#text": "Hello"}}));
        assert!(xml_to_json("<a>").is_err());
    }

    #[test]
    fn description() {
        assert_eq!(describe_xml("<a><b/><b><c/></b></a>"), "Root element <a>; 4 elements in total, nested 3 levels deep.");
    }
}
