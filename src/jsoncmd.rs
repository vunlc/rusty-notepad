//! Tools ▸ JSON and Tools ▸ YAML commands (also in the editor's context
//! menu). Text commands work on the selection, or on the whole document
//! when nothing is selected. Conversions and generated schemas open in a
//! new document; problems are listed in the results panel, where clicking
//! a line jumps to the value.

use crate::app::App;
use crate::cmd::*;
use crate::dialogs;
use crate::jsontools::{self as jt, ParseError, Seg};
use crate::scintilla_consts::*;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq)]
enum Fmt {
    Json,
    Yaml,
}

impl Fmt {
    fn name(self) -> &'static str {
        match self {
            Fmt::Json => "JSON",
            Fmt::Yaml => "YAML",
        }
    }
}

/// The text a command works on.
pub(crate) struct Target {
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub whole: bool,
}

enum SchemaSource {
    Doc(usize),
    File(PathBuf),
    Browse,
}

impl App {
    pub(crate) fn json_yaml_command(&mut self, id: isize) {
        match id {
            TOOL_JSON_FORMAT => self.jt_rewrite(Fmt::Json, "format", |t, ind| jt::format_json(t, ind)),
            TOOL_JSON_COMPRESS => self.jt_rewrite(Fmt::Json, "compress", |t, _| jt::compress_json(t)),
            TOOL_JSON_SORT => self.jt_rewrite(Fmt::Json, "sort", |t, ind| jt::sort_json(t, ind)),
            TOOL_JSON_VALIDATE => self.jt_validate(Fmt::Json),
            TOOL_JSON_SCHEMA_VALIDATE => self.jt_validate_schema(Fmt::Json),
            TOOL_JSON_SCHEMA_GENERATE => self.jt_generate_schema(Fmt::Json),
            TOOL_JSON_COPY_PATH => self.jt_copy_path(Fmt::Json, false),
            TOOL_JSON_COPY_POINTER => self.jt_copy_path(Fmt::Json, true),
            TOOL_JSON_GOTO_PATH => self.jt_goto_path(Fmt::Json),
            TOOL_JSON_ESCAPE => {
                let t = self.jt_target();
                let out = jt::escape_json_string(&t.text);
                self.jt_replace(&t, &out);
            }
            TOOL_JSON_UNESCAPE => {
                let t = self.jt_target();
                match jt::unescape_json_string(&t.text) {
                    Ok(out) => self.jt_replace(&t, &out),
                    Err(e) => dialogs::info(self.mtm, "Unescape JSON String", &format!("The text is not a valid JSON string:\n{e}")),
                }
            }
            TOOL_JSON_TO_YAML => self.jt_convert(Fmt::Json),
            TOOL_YAML_FORMAT => {
                if self.jt_confirm_comments("Format YAML") {
                    self.jt_rewrite(Fmt::Yaml, "format", |t, _| jt::format_yaml(t));
                }
            }
            TOOL_YAML_SORT => {
                if self.jt_confirm_comments("Sort YAML Keys") {
                    self.jt_rewrite(Fmt::Yaml, "sort", |t, _| jt::sort_yaml_text(t));
                }
            }
            TOOL_YAML_VALIDATE => self.jt_validate(Fmt::Yaml),
            TOOL_YAML_SCHEMA_VALIDATE => self.jt_validate_schema(Fmt::Yaml),
            TOOL_YAML_SCHEMA_GENERATE => self.jt_generate_schema(Fmt::Yaml),
            TOOL_YAML_COPY_PATH => self.jt_copy_path(Fmt::Yaml, false),
            TOOL_YAML_GOTO_PATH => self.jt_goto_path(Fmt::Yaml),
            TOOL_YAML_TO_JSON => self.jt_convert(Fmt::Yaml),
            _ => {}
        }
    }

    /// The selection, or the whole document.
    pub(crate) fn jt_target(&self) -> Target {
        let (a, b) = self.sci.selection();
        if b > a {
            Target { start: a, end: b, text: self.sci.text_range(a, b), whole: false }
        } else {
            Target { start: 0, end: self.sci.length(), text: self.sci.text(), whole: true }
        }
    }

    /// One indentation level, from the document's tab settings.
    pub(crate) fn jt_indent(&self) -> String {
        if self.sci.call(SCI_GETUSETABS) != 0 {
            return "\t".into();
        }
        let n = match self.sci.call(SCI_GETINDENT) {
            0 => self.sci.call(SCI_GETTABWIDTH),
            n => n,
        };
        " ".repeat(n.clamp(1, 16) as usize)
    }

    /// Replace the target with `new` (as one undo step), using the
    /// document's line endings and keeping a final newline as it was.
    pub(crate) fn jt_replace(&mut self, t: &Target, new: &str) {
        let eol = self.current_doc().eol.as_str();
        let mut out = new.trim_end_matches('\n').to_string();
        if eol != "\n" {
            out = out.replace('\n', eol);
        }
        if t.text.ends_with('\n') {
            out.push_str(eol);
        }
        if out == t.text {
            self.set_status_message("No changes");
            return;
        }
        let s = &self.sci;
        s.call(SCI_BEGINUNDOACTION);
        s.replace_range(t.start, t.end, &out);
        s.call(SCI_ENDUNDOACTION);
        if t.whole {
            s.goto_pos(0);
        } else {
            s.set_sel(t.start, t.start + out.len());
        }
    }

    /// Show a syntax error and put the caret on it.
    fn jt_parse_error(&mut self, fmt: Fmt, base: usize, e: &ParseError) {
        let pos = (base + e.offset).min(self.sci.length());
        let line = self.sci.line_from_pos(pos);
        let col = self.sci.text_range(self.sci.line_start(line), pos).chars().count() + 1;
        self.sci.send(SCI_ENSUREVISIBLE, line, 0);
        self.sci.set_sel(pos, pos);
        self.sci.send(SCI_SCROLLCARET, 0, 0);
        dialogs::alert(self.mtm, &format!("Invalid {}", fmt.name()), &format!("{}\n\nLine {}, column {}.", e.msg, line + 1, col), &["OK"], true);
    }

    fn jt_rewrite(&mut self, fmt: Fmt, _what: &str, f: impl Fn(&str, &str) -> Result<String, ParseError>) {
        let t = self.jt_target();
        let indent = self.jt_indent();
        match f(&t.text, &indent) {
            Ok(out) => self.jt_replace(&t, &out),
            Err(e) => self.jt_parse_error(fmt, t.start, &e),
        }
    }

    /// Formatting YAML re-writes it from the data, which drops comments.
    fn jt_confirm_comments(&self, title: &str) -> bool {
        if !jt::yaml_has_comments(&self.jt_target().text) {
            return true;
        }
        dialogs::alert(
            self.mtm,
            title,
            "The YAML is rewritten from its data, so comments are removed and anchors are expanded. You can undo the change.",
            &["Continue", "Cancel"],
            true,
        ) == 0
    }

    fn jt_value(&mut self, fmt: Fmt, t: &Target) -> Option<Value> {
        let r = match fmt {
            Fmt::Json => jt::json_value(&t.text),
            Fmt::Yaml => jt::yaml_value(&t.text),
        };
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.jt_parse_error(fmt, t.start, &e);
                None
            }
        }
    }

    fn jt_validate(&mut self, fmt: Fmt) {
        let t = self.jt_target();
        let what = if t.whole { "The document" } else { "The selection" };
        match fmt {
            Fmt::Json => match jt::parse_json(&t.text) {
                Ok(doc) => {
                    let mut msg = format!("{what} is valid JSON.\n\n{}", jt::describe_json(&doc));
                    if !doc.duplicates.is_empty() {
                        msg.push_str(&format!("\n\nWarning: {} duplicate key{} (the last value wins):", doc.duplicates.len(), if doc.duplicates.len() == 1 { "" } else { "s" }));
                        for (k, off) in doc.duplicates.iter().take(10) {
                            msg.push_str(&format!("\n  \"{k}\" on line {}", self.sci.line_from_pos(t.start + off) + 1));
                        }
                    }
                    dialogs::info(self.mtm, "Validate JSON", &msg);
                }
                Err(e) => self.jt_parse_error(fmt, t.start, &e),
            },
            Fmt::Yaml => match jt::describe_yaml(&t.text) {
                Ok(d) => dialogs::info(self.mtm, "Validate YAML", &format!("{what} is valid YAML.\n\n{d}")),
                Err(e) => self.jt_parse_error(fmt, t.start, &e),
            },
        }
    }

    /// Open `text` in a new document with `lang`.
    pub(crate) fn jt_new_doc(&mut self, text: &str, lang: &str) {
        self.new_doc();
        let eol = self.current_doc().eol.as_str();
        let body = if eol == "\n" { text.to_string() } else { text.replace('\n', eol) };
        self.sci.set_text(&body);
        self.set_language(lang);
        self.sci.goto_pos(0);
    }

    fn jt_generate_schema(&mut self, fmt: Fmt) {
        let t = self.jt_target();
        let Some(v) = self.jt_value(fmt, &t) else { return };
        let schema = jt::generate_schema(&v);
        let indent = self.jt_indent();
        let out = jt::pretty_value(&schema, &indent) + "\n";
        self.jt_new_doc(&out, "json");
        self.set_status_message("Generated JSON Schema (draft 2020-12)");
    }

    fn jt_convert(&mut self, from: Fmt) {
        let t = self.jt_target();
        let indent = self.jt_indent();
        let (r, lang) = match from {
            Fmt::Json => (jt::json_to_yaml(&t.text), "yaml"),
            Fmt::Yaml => (jt::yaml_to_json(&t.text, &indent).map(|s| s + "\n"), "json"),
        };
        match r {
            Ok(out) => self.jt_new_doc(&out, lang),
            Err(e) => self.jt_parse_error(from, t.start, &e),
        }
    }

    fn jt_copy_path(&mut self, fmt: Fmt, pointer: bool) {
        let text = self.sci.text();
        let pos = self.sci.current_pos();
        let path = match fmt {
            Fmt::Json => jt::parse_json(&text).map(|d| jt::json_path_at(&d.root, pos)),
            Fmt::Yaml => jt::yaml_path_at(&text, pos),
        };
        match path {
            Ok(p) => {
                let s = if pointer { jt::pointer_string(&p) } else { jt::jsonpath_string(&p) };
                self.copy_to_clipboard(&s);
                self.set_status_message(&format!("Copied {s}"));
            }
            Err(e) => self.jt_parse_error(fmt, 0, &e),
        }
    }

    fn jt_goto_path(&mut self, fmt: Fmt) {
        let title = format!("Go to {} Path", fmt.name());
        let Some(input) = dialogs::prompt(self.mtm, &title, "JSONPath ($.a.b[0]) or JSON Pointer (/a/b/0):", &self.last_data_path.clone()) else { return };
        self.last_data_path = input.clone();
        let segs = match jt::parse_path(&input) {
            Ok(s) => s,
            Err(e) => return dialogs::info(self.mtm, &title, &format!("Invalid path: {e}")),
        };
        let text = self.sci.text();
        let span = match fmt {
            Fmt::Json => match jt::parse_json(&text) {
                Ok(d) => jt::json_locate(&d.root, &segs),
                Err(e) => return self.jt_parse_error(fmt, 0, &e),
            },
            Fmt::Yaml => match jt::yaml_positions(&text) {
                Ok(recs) => jt::yaml_locate(&recs, 0, &segs).map(|at| (at, at)),
                Err(e) => return self.jt_parse_error(fmt, 0, &e),
            },
        };
        match span {
            Some((a, b)) => self.jt_select(a, b),
            None => dialogs::info(self.mtm, &title, &format!("{} was not found in the document.", jt::jsonpath_string(&segs))),
        }
    }

    pub(crate) fn jt_select(&mut self, a: usize, b: usize) {
        let line = self.sci.line_from_pos(a);
        self.sci.send(SCI_ENSUREVISIBLE, line, 0);
        let b = if b > a { b } else { self.sci.line_end(line) };
        self.sci.set_sel(a, b);
        self.sci.scroll_range_into_view(a, b);
        self.sci.send(SCI_VERTICALCENTRECARET, 0, 0);
        self.sci.set_focus();
    }

    // ------------------------------------------------------------------
    // Schema validation
    // ------------------------------------------------------------------

    /// Text of another open document (in the active view).
    pub(crate) fn jt_doc_text(&mut self, i: usize) -> String {
        let cur = self.cur;
        self.switch_to(i);
        let text = self.sci.text();
        self.switch_to(cur);
        text
    }

    /// Ask which schema to use: a `$schema` file named by the data, the
    /// schema used last, another open document, or a file.
    fn jt_choose_schema(&mut self, data: &Value) -> Option<(Value, Option<PathBuf>, String)> {
        let mut items: Vec<(String, SchemaSource)> = Vec::new();
        let base = self.current_doc().path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
        if let Some(p) = data.get("$schema").and_then(Value::as_str).and_then(|s| local_schema_path(s, base.as_deref())) {
            items.push((format!("$schema: {}", p.display()), SchemaSource::File(p)));
        }
        if let Some(p) = self.last_schema.clone().filter(|p| p.is_file()) {
            if !items.iter().any(|(_, s)| matches!(s, SchemaSource::File(q) if *q == p)) {
                items.push((format!("Last used: {}", p.display()), SchemaSource::File(p)));
            }
        }
        // Open documents, schema-looking ones first.
        let mut docs: Vec<(bool, String, usize)> = (0..self.docs.len())
            .filter(|i| *i != self.cur)
            .map(|i| {
                let d = &self.docs[i];
                let name = d.display_name();
                let lower = name.to_ascii_lowercase();
                (!lower.contains("schema"), format!("Open document: {name}"), i)
            })
            .collect();
        docs.sort_by(|a, b| a.0.cmp(&b.0));
        items.extend(docs.into_iter().map(|(_, l, i)| (l, SchemaSource::Doc(i))));
        items.push(("Choose a schema file…".into(), SchemaSource::Browse));

        let choice = if items.len() == 1 {
            0
        } else {
            let mut f = dialogs::Form::new(self.mtm, "Validate Against Schema", "Which JSON Schema should the data be checked against?", 460.0);
            let labels: Vec<String> = items.iter().map(|(l, _)| l.clone()).collect();
            let pop = f.popup("Schema:", &labels, 0);
            if f.run(&["Validate", "Cancel"]) != 0 {
                return None;
            }
            f.selected(pop)
        };
        let (text, path, label) = match &items.get(choice)?.1 {
            SchemaSource::Doc(i) => {
                let i = *i;
                let name = self.docs[i].display_name();
                let path = self.docs[i].path.clone();
                (self.jt_doc_text(i), path, name)
            }
            SchemaSource::File(p) => (read_text(p)?, Some(p.clone()), p.display().to_string()),
            SchemaSource::Browse => {
                let p = dialogs::open_files(self.mtm, base.as_deref()).into_iter().next()?;
                let Some(t) = read_text(&p) else {
                    dialogs::info(self.mtm, "Validate Against Schema", &format!("{} could not be read as text.", p.display()));
                    return None;
                };
                (t, Some(p.clone()), p.display().to_string())
            }
        };
        let schema_path = path.clone().unwrap_or_else(|| PathBuf::from("schema.json"));
        match jt::schema_value(&text, &schema_path) {
            Ok(v) => {
                if let Some(p) = &path {
                    self.last_schema = Some(p.clone());
                }
                Some((v, path, label))
            }
            Err(e) => {
                dialogs::info(self.mtm, "Validate Against Schema", &format!("{label}: {e}"));
                None
            }
        }
    }

    fn jt_validate_schema(&mut self, fmt: Fmt) {
        let t = self.jt_target();
        let Some(data) = self.jt_value(fmt, &t) else { return };
        let Some((schema, schema_path, label)) = self.jt_choose_schema(&data) else { return };
        let title = format!("Validate {} Against Schema", fmt.name());
        match self.jt_schema_report(fmt, &t, &data, &schema, schema_path.as_deref(), &label) {
            Err(e) => dialogs::info(self.mtm, &title, &format!("The schema {label} cannot be used:\n\n{e}")),
            Ok(0) => {
                let what = if t.whole { "The document" } else { "The selection" };
                dialogs::info(self.mtm, &title, &format!("{what} is valid against {label}."));
            }
            Ok(_) => {}
        }
    }

    /// Validate and, if there are problems, list them in the results panel
    /// and select the first. Returns the number of problems.
    fn jt_schema_report(&mut self, fmt: Fmt, t: &Target, data: &Value, schema: &Value, schema_path: Option<&Path>, label: &str) -> Result<usize, String> {
        let problems = jt::validate_with_schema(data, schema, schema_path)?;
        if problems.is_empty() {
            return Ok(0);
        }
        let located = self.jt_locate_problems(fmt, t, &problems);
        let n = problems.len();
        let header = format!("Schema validation: {n} problem{} against {label}", if n == 1 { "" } else { "s" });
        self.show_problem_report(&header, &located);
        if let Some((a, b, _)) = located.first() {
            self.jt_select(*a, *b);
        }
        self.set_status_message(&format!("{n} schema problem{}", if n == 1 { "" } else { "s" }));
        Ok(n)
    }

    /// Self test: validate the document against `schema` without dialogs.
    #[allow(dead_code)]
    pub(crate) fn json_schema_check_for_test(&mut self, yaml: bool, schema: &Value) -> Result<usize, String> {
        let fmt = if yaml { Fmt::Yaml } else { Fmt::Json };
        let t = self.jt_target();
        let data = match fmt {
            Fmt::Json => jt::json_value(&t.text),
            Fmt::Yaml => jt::yaml_value(&t.text),
        }
        .map_err(|e| e.to_string())?;
        self.jt_schema_report(fmt, &t, &data, schema, None, "test schema")
    }

    fn jt_locate_problems(&self, fmt: Fmt, t: &Target, problems: &[jt::SchemaProblem]) -> Vec<(usize, usize, String)> {
        let label = |p: &[Seg], m: &str| {
            let where_ = if p.is_empty() { "(root)".to_string() } else { jt::jsonpath_string(p) };
            format!("{where_}: {m}")
        };
        match fmt {
            Fmt::Json => {
                let doc = jt::parse_json(&t.text).ok();
                problems
                    .iter()
                    .map(|p| {
                        let (a, b) = doc.as_ref().and_then(|d| jt::json_locate(&d.root, &p.path)).unwrap_or((0, 0));
                        // Select only the first line of a multi-line value.
                        let b = t.text[a..b].find('\n').map(|n| a + n).unwrap_or(b);
                        (t.start + a, t.start + b, label(&p.path, &p.message))
                    })
                    .collect()
            }
            Fmt::Yaml => {
                let recs = jt::yaml_positions(&t.text).unwrap_or_default();
                let multi = jt::load_yaml(&t.text).map(|d| d.len() > 1).unwrap_or(false);
                problems
                    .iter()
                    .map(|p| {
                        let (doc, segs) = match (multi, p.path.first()) {
                            (true, Some(Seg::Index(i))) => (*i, &p.path[1..]),
                            _ => (0, &p.path[..]),
                        };
                        let at = jt::yaml_locate(&recs, doc, segs).unwrap_or(0);
                        let end = t.text[at..].find('\n').map(|n| at + n).unwrap_or(t.text.len());
                        (t.start + at, t.start + end, label(&p.path, &p.message))
                    })
                    .collect()
            }
        }
    }
}

pub(crate) fn read_text(p: &Path) -> Option<String> {
    std::fs::read_to_string(crate::markdown::safe_local_path(p)?).ok()
}

/// A `$schema` value that names a local file (relative to the document, an
/// absolute path or a file:// URL). Web URLs are ignored: nothing is
/// downloaded.
pub(crate) fn local_schema_path(s: &str, base: Option<&Path>) -> Option<PathBuf> {
    let lower = s.to_ascii_lowercase();
    let p = if lower.starts_with("file://") {
        crate::markdown::path_from_file_url(s)?
    } else if lower.contains("://") {
        return None;
    } else if Path::new(s).is_absolute() {
        PathBuf::from(s)
    } else {
        base?.join(s)
    };
    crate::markdown::safe_local_path(&p).filter(|p| p.is_file())
}
