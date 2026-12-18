//! Tools ▸ XML commands (also in the editor's context menu). Like the JSON
//! tools, text commands work on the selection or the whole document.
//! Well-formedness, schema validation (XSD, DTD, RELAX NG) and XPath use
//! the system libxml2 (`xmllib`); formatting and the rest are in `xmltools`.
//! Nothing is fetched from the network: only local schema files load.

use crate::app::App;
use crate::cmd::*;
use crate::dialogs;
use crate::jsoncmd::{local_schema_path, read_text, Target};
use crate::jsontools as jt;
use crate::xmllib::{self as xl, SchemaKind, XPathResult, XmlProblem};
use crate::xmltools as xt;
use std::path::{Path, PathBuf};

/// A chosen schema: kind, text, file and a label for messages.
type Chosen = (SchemaKind, String, Option<PathBuf>, String);

enum SchemaSource {
    Declared,
    Doc(usize),
    File(PathBuf),
    Browse,
}

/// What kind of schema a file holds, from its name or its content.
pub(crate) fn schema_kind(path: Option<&Path>, text: &str) -> SchemaKind {
    match path.and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("xsd") => return SchemaKind::Xsd,
        Some("dtd") => return SchemaKind::Dtd,
        Some("rng") => return SchemaKind::RelaxNg,
        _ => {}
    }
    if text.contains("http://relaxng.org/ns/structure/1.0") {
        SchemaKind::RelaxNg
    } else if text.contains("http://www.w3.org/2001/XMLSchema") {
        SchemaKind::Xsd
    } else if text.contains("<!ELEMENT") || text.contains("<!ATTLIST") || text.contains("<!ENTITY") {
        SchemaKind::Dtd
    } else {
        SchemaKind::Xsd
    }
}

fn kind_name(k: SchemaKind) -> &'static str {
    match k {
        SchemaKind::Xsd => "XML Schema",
        SchemaKind::Dtd => "DTD",
        SchemaKind::RelaxNg => "RELAX NG schema",
    }
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// Byte offset of 1-based `line`/`col` in `text` (col counts characters).
fn offset_of(text: &str, line: usize, col: usize) -> usize {
    let mut at = 0;
    for _ in 1..line.max(1) {
        match text[at..].find('\n') {
            Some(n) => at += n + 1,
            None => return text.len(),
        }
    }
    let line_end = text[at..].find('\n').map_or(text.len(), |n| at + n);
    text[at..line_end].char_indices().nth(col.saturating_sub(1)).map_or(line_end, |(i, _)| at + i)
}

/// A selection that is not a whole document is checked inside a wrapper
/// element, so several sibling elements or plain text are fine.
const WRAP_OPEN: &str = "<rn-selection>";
const WRAP_CLOSE: &str = "</rn-selection>";

fn needs_wrap(t: &Target) -> bool {
    !t.whole && !t.text.trim_start().starts_with("<?xml") && !t.text.trim_start().starts_with("<!DOCTYPE")
}

impl App {
    pub(crate) fn xml_command(&mut self, id: isize) {
        match id {
            TOOL_XML_FORMAT => {
                let indent = self.jt_indent();
                self.xc_rewrite(|t| xt::format_xml(t, &indent));
            }
            TOOL_XML_LINEARIZE => self.xc_rewrite(xt::linearize_xml),
            TOOL_XML_CHECK => self.xc_check(),
            TOOL_XML_VALIDATE => self.xc_validate(),
            TOOL_XML_XPATH => self.xc_xpath(),
            TOOL_XML_COPY_XPATH => self.xc_copy_xpath(),
            TOOL_XML_ESCAPE => {
                let t = self.jt_target();
                let out = xt::escape_xml(&t.text);
                self.jt_replace(&t, &out);
            }
            TOOL_XML_UNESCAPE => {
                let t = self.jt_target();
                let out = xt::unescape_xml(&t.text);
                self.jt_replace(&t, &out);
            }
            TOOL_XML_TO_JSON => self.xc_to_json(),
            _ => {}
        }
    }

    /// Document position of a libxml2 line/column within target `t`.
    fn xc_pos(&self, t: &Target, wrapped: bool, line: usize, col: usize) -> usize {
        let col = if wrapped && line <= 1 { col.saturating_sub(WRAP_OPEN.len()) } else { col };
        t.start + offset_of(&t.text, line, col.max(1))
    }

    /// Well-formedness errors in the target (positions in the document).
    fn xc_errors(&self, t: &Target) -> Vec<(usize, usize, String)> {
        let wrapped = needs_wrap(t);
        let problems = if wrapped { xl::check(&format!("{WRAP_OPEN}{}{WRAP_CLOSE}", t.text)) } else { xl::check(&t.text) };
        self.xc_locate(t, wrapped, &problems)
    }

    fn xc_locate(&self, t: &Target, wrapped: bool, problems: &[XmlProblem]) -> Vec<(usize, usize, String)> {
        problems
            .iter()
            .map(|p| {
                let a = if p.line == 0 { t.start } else { self.xc_pos(t, wrapped, p.line, p.col) };
                let b = self.sci.line_end(self.sci.line_from_pos(a));
                let msg = p.message.replace("rn-selection", "(selection)");
                (a, b.max(a), if p.warning { format!("warning: {msg}") } else { msg })
            })
            .collect()
    }

    /// Show syntax errors: the first in an alert, all in the results panel.
    fn xc_show_errors(&mut self, title: &str, errors: &[(usize, usize, String)]) {
        let Some((a, _, msg)) = errors.first().cloned() else { return };
        if errors.len() > 1 {
            self.show_problem_report(&format!("XML syntax: {}", plural(errors.len(), "problem")), errors);
        }
        let line = self.sci.line_from_pos(a);
        self.sci.send(crate::scintilla_consts::SCI_ENSUREVISIBLE, line, 0);
        self.sci.set_sel(a, a);
        self.sci.send(crate::scintilla_consts::SCI_SCROLLCARET, 0, 0);
        let col = self.sci.text_range(self.sci.line_start(line), a).chars().count() + 1;
        let more = if errors.len() > 1 { format!("\n\nAll {} problems are listed in the results panel.", errors.len()) } else { String::new() };
        dialogs::alert(self.mtm, title, &format!("The text is not well-formed XML.\n\n{msg}\n\nLine {}, column {col}.{more}", line + 1), &["OK"], true);
    }

    fn xc_rewrite(&mut self, f: impl Fn(&str) -> Result<String, String>) {
        let t = self.jt_target();
        let errors = self.xc_errors(&t);
        if !errors.is_empty() {
            return self.xc_show_errors("Invalid XML", &errors);
        }
        match f(&t.text) {
            Ok(out) => self.jt_replace(&t, &out),
            Err(e) => dialogs::info(self.mtm, "XML", &e),
        }
    }

    fn xc_check(&mut self) {
        let t = self.jt_target();
        let errors = self.xc_errors(&t);
        if !errors.is_empty() {
            return self.xc_show_errors("Check XML Syntax", &errors);
        }
        let what = if t.whole { "The document" } else { "The selection" };
        dialogs::info(self.mtm, "Check XML Syntax", &format!("{what} is well-formed XML.\n\n{}", xt::describe_xml(&t.text)));
    }

    fn xc_base(&self) -> Option<String> {
        self.current_doc().path.as_ref().map(|p| p.to_string_lossy().into_owned())
    }

    /// Ask which schema to use. Returns None for the declared DTD.
    fn xc_choose_schema(&mut self, text: &str) -> Option<Option<Chosen>> {
        let mut items: Vec<(String, SchemaSource)> = Vec::new();
        let dir = self.current_doc().path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
        if xt::has_doctype(text) {
            items.push(("The DTD the document declares (DOCTYPE)".into(), SchemaSource::Declared));
        }
        for hint in xt::schema_hints(text) {
            if let Some(p) = local_schema_path(&hint, dir.as_deref()) {
                if !items.iter().any(|(_, s)| matches!(s, SchemaSource::File(q) if *q == p)) {
                    items.push((format!("schemaLocation: {}", p.display()), SchemaSource::File(p)));
                }
            }
        }
        if let Some(p) = self.last_xml_schema.clone().filter(|p| p.is_file()) {
            if !items.iter().any(|(_, s)| matches!(s, SchemaSource::File(q) if *q == p)) {
                items.push((format!("Last used: {}", p.display()), SchemaSource::File(p)));
            }
        }
        let mut docs: Vec<(bool, String, usize)> = (0..self.docs.len())
            .filter(|i| *i != self.cur)
            .map(|i| {
                let name = self.docs[i].display_name();
                let lower = name.to_ascii_lowercase();
                let schemaish = [".xsd", ".dtd", ".rng"].iter().any(|e| lower.ends_with(e));
                (!schemaish, format!("Open document: {name}"), i)
            })
            .collect();
        docs.sort_by_key(|a| a.0);
        items.extend(docs.into_iter().map(|(_, l, i)| (l, SchemaSource::Doc(i))));
        items.push(("Choose a schema file (.xsd, .dtd, .rng)…".into(), SchemaSource::Browse));

        let choice = if items.len() == 1 {
            0
        } else {
            let mut f = dialogs::Form::new(self.mtm, "Validate XML Against Schema", "Which schema should the document be checked against? XML Schema (.xsd), DTD and RELAX NG (.rng) are supported.", 480.0);
            let labels: Vec<String> = items.iter().map(|(l, _)| l.clone()).collect();
            let pop = f.popup("Schema:", &labels, 0);
            if f.run(&["Validate", "Cancel"]) != 0 {
                return None;
            }
            f.selected(pop)
        };
        let (schema_text, path, label) = match &items.get(choice)?.1 {
            SchemaSource::Declared => return Some(None),
            SchemaSource::Doc(i) => {
                let i = *i;
                let name = self.docs[i].display_name();
                let path = self.docs[i].path.clone();
                (self.jt_doc_text(i), path, name)
            }
            SchemaSource::File(p) => match read_text(p) {
                Some(t) => (t, Some(p.clone()), p.display().to_string()),
                None => {
                    dialogs::info(self.mtm, "Validate XML Against Schema", &format!("{} could not be read as text.", p.display()));
                    return None;
                }
            },
            SchemaSource::Browse => {
                let p = dialogs::open_files(self.mtm, dir.as_deref()).into_iter().next()?;
                let Some(t) = read_text(&p) else {
                    dialogs::info(self.mtm, "Validate XML Against Schema", &format!("{} could not be read as text.", p.display()));
                    return None;
                };
                (t, Some(p.clone()), p.display().to_string())
            }
        };
        if let Some(p) = &path {
            self.last_xml_schema = Some(p.clone());
        }
        Some(Some((schema_kind(path.as_deref(), &schema_text), schema_text, path, label)))
    }

    fn xc_validate(&mut self) {
        const TITLE: &str = "Validate XML Against Schema";
        let t = self.jt_target();
        let errors = self.xc_errors(&t);
        if !errors.is_empty() {
            return self.xc_show_errors(TITLE, &errors);
        }
        if needs_wrap(&t) {
            return dialogs::info(self.mtm, TITLE, "Select a whole element (or nothing, to validate the document).");
        }
        let Some(choice) = self.xc_choose_schema(&t.text) else { return };
        let (label, result) = match choice {
            None => ("the declared DTD".to_string(), xl::validate_declared_dtd(&t.text, self.xc_base().as_deref())),
            Some((kind, schema, path, label)) => {
                let label = format!("{} {label}", kind_name(kind));
                (label, self.xml_validate_text(&t, kind, &schema, path.as_deref()))
            }
        };
        match result {
            Err(p) => {
                let msgs: Vec<String> = p.iter().take(8).map(|p| if p.line > 0 { format!("line {}: {}", p.line, p.message) } else { p.message.clone() }).collect();
                dialogs::info(self.mtm, TITLE, &format!("The schema ({label}) cannot be used:\n\n{}", msgs.join("\n")));
            }
            Ok(p) => {
                let n = self.xc_report(&t, &label, &p);
                if n == 0 {
                    let what = if t.whole { "The document" } else { "The selection" };
                    dialogs::info(self.mtm, TITLE, &format!("{what} is valid against {label}."));
                }
            }
        }
    }

    fn xml_validate_text(&self, t: &Target, kind: SchemaKind, schema: &str, schema_path: Option<&Path>) -> xl::Validation {
        let base = self.xc_base();
        let (doc, _) = xl::parse(&t.text, base.as_deref(), false)?;
        let schema_base = schema_path.map(|p| p.to_string_lossy().into_owned());
        xl::validate(&doc, kind, schema, schema_base.as_deref())
    }

    /// List validation problems in the results panel and select the first.
    /// Returns the number of problems listed.
    fn xc_report(&mut self, t: &Target, label: &str, problems: &[XmlProblem]) -> usize {
        if problems.is_empty() {
            return 0;
        }
        let errors = problems.iter().filter(|p| !p.warning).count();
        let located = self.xc_locate(t, false, problems);
        self.show_problem_report(&format!("XML validation: {} against {label}", plural(problems.len(), "problem")), &located);
        if let Some((a, b, _)) = located.first() {
            self.jt_select(*a, *b);
        }
        self.set_status_message(&plural(errors, "validation error"));
        problems.len()
    }

    /// Self test: validate the document against schema text without dialogs.
    #[allow(dead_code)]
    pub(crate) fn xml_schema_check_for_test(&mut self, schema: &str) -> Result<usize, String> {
        let t = self.jt_target();
        let kind = schema_kind(None, schema);
        match self.xml_validate_text(&t, kind, schema, None) {
            Ok(p) => Ok(self.xc_report(&t, "test schema", &p)),
            Err(p) => Err(p.first().map(|p| p.message.clone()).unwrap_or_default()),
        }
    }

    /// Self test: evaluate XPath without dialogs.
    #[allow(dead_code)]
    pub(crate) fn xml_xpath_for_test(&mut self, expr: &str) -> Result<XPathResult, String> {
        let text = self.sci.text();
        let (doc, _) = xl::parse(&text, None, false).map_err(|p| p.first().map(|p| p.message.clone()).unwrap_or_default())?;
        xl::xpath(&doc, expr, &xt::namespaces(&text)).map_err(|p| p.first().map(|p| p.message.clone()).unwrap_or_default())
    }

    fn xc_xpath(&mut self) {
        const TITLE: &str = "Evaluate XPath";
        let text = self.sci.text();
        let whole = Target { start: 0, end: text.len(), text: text.clone(), whole: true };
        let errors = self.xc_errors(&whole);
        if !errors.is_empty() {
            return self.xc_show_errors(TITLE, &errors);
        }
        let ns = xt::namespaces(&text);
        let mut hint = String::from("XPath 1.0 expression, e.g. //book[@id='2']/title or count(//item):");
        if !ns.is_empty() {
            let list: Vec<String> = ns.iter().take(6).map(|(p, u)| format!("{p} = {u}")).collect();
            hint.push_str(&format!("\n\nNamespace prefixes (\"default\" is the default namespace):\n{}", list.join("\n")));
        }
        let Some(expr) = dialogs::prompt(self.mtm, TITLE, &hint, &self.last_xpath.clone()) else { return };
        let expr = expr.trim().to_string();
        if expr.is_empty() {
            return;
        }
        self.last_xpath = expr.clone();
        let base = self.xc_base();
        let Ok((doc, _)) = xl::parse(&text, base.as_deref(), false) else { return };
        match xl::xpath(&doc, &expr, &ns) {
            Err(p) => {
                let msgs: Vec<String> = p.iter().map(|p| p.message.clone()).collect();
                dialogs::info(self.mtm, TITLE, &format!("The expression could not be evaluated:\n\n{}", msgs.join("\n")));
            }
            Ok(XPathResult::Value(v)) => {
                self.copy_to_clipboard(&v);
                dialogs::info(self.mtm, TITLE, &format!("{expr}\n\n= {v}\n\n(The result was copied to the clipboard.)"));
            }
            Ok(XPathResult::Nodes(nodes)) if nodes.is_empty() => dialogs::info(self.mtm, TITLE, &format!("No nodes match {expr}.")),
            Ok(XPathResult::Nodes(nodes)) => {
                let located: Vec<(usize, usize, String)> = nodes
                    .iter()
                    .map(|n| {
                        let (a, b) = self.xc_line_span(n.line);
                        let mut v: String = n.value.split_whitespace().collect::<Vec<_>>().join(" ");
                        if v.chars().count() > 120 {
                            v = v.chars().take(117).collect::<String>() + "…";
                        }
                        (a, b, format!("{}  {v}", n.path))
                    })
                    .collect();
                self.show_problem_report(&format!("XPath {expr}: {}", plural(nodes.len(), "match")), &located);
                if let Some((a, b, _)) = located.first() {
                    self.jt_select(*a, *b);
                }
                self.set_status_message(&plural(nodes.len(), "match"));
            }
        }
    }

    /// The text of 1-based `line`, without its indentation.
    fn xc_line_span(&self, line: usize) -> (usize, usize) {
        if line == 0 {
            return (0, 0);
        }
        let l = (line - 1).min(self.sci.line_from_pos(self.sci.length()));
        let (a, b) = (self.sci.line_start(l), self.sci.line_end(l));
        let lead = self.sci.text_range(a, b).len() - self.sci.text_range(a, b).trim_start().len();
        (a + lead, b)
    }

    fn xc_copy_xpath(&mut self) {
        let text = self.sci.text();
        let whole = Target { start: 0, end: text.len(), text: text.clone(), whole: true };
        let errors = self.xc_errors(&whole);
        if !errors.is_empty() {
            return self.xc_show_errors("Copy XPath", &errors);
        }
        match xt::xpath_at(&text, self.sci.current_pos()) {
            Ok(p) if p.is_empty() => self.set_status_message("The caret is not inside an element"),
            Ok(p) => {
                self.copy_to_clipboard(&p);
                self.set_status_message(&format!("Copied {p}"));
            }
            Err(e) => dialogs::info(self.mtm, "Copy XPath", &e),
        }
    }

    fn xc_to_json(&mut self) {
        let t = self.jt_target();
        let errors = self.xc_errors(&t);
        if !errors.is_empty() {
            return self.xc_show_errors("Convert XML to JSON", &errors);
        }
        let src = if needs_wrap(&t) { format!("{WRAP_OPEN}{}{WRAP_CLOSE}", t.text) } else { t.text.clone() };
        match xt::xml_to_json(&src) {
            Ok(mut v) => {
                if needs_wrap(&t) {
                    v = v.get(WRAP_OPEN.trim_matches(['<', '>'])).cloned().unwrap_or(v);
                }
                let indent = self.jt_indent();
                let out = jt::pretty_value(&v, &indent) + "\n";
                self.jt_new_doc(&out, "json");
            }
            Err(e) => dialogs::info(self.mtm, "Convert XML to JSON", &e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_and_kinds() {
        let t = "ab\ncdé\nf";
        assert_eq!(offset_of(t, 1, 1), 0);
        assert_eq!(offset_of(t, 2, 3), 5);
        assert_eq!(offset_of(t, 2, 9), 7); // clamped to the line end
        assert_eq!(offset_of(t, 9, 1), t.len());
        assert_eq!(schema_kind(Some(Path::new("a.RNG")), ""), SchemaKind::RelaxNg);
        assert_eq!(schema_kind(None, "<!ELEMENT a (#PCDATA)>"), SchemaKind::Dtd);
        assert_eq!(schema_kind(None, "<xs:schema xmlns:xs=\"http://www.w3.org/2001/XMLSchema\"/>"), SchemaKind::Xsd);
    }
}
