//! Language definitions: keyword lists, file extensions and comment tokens,
//! read from Notepad++'s `langs.model.xml`, combined with the
//! language → Lexilla lexer table from ScintillaEditView.cpp.

use crate::lang_table::{LangInfo, LANGS};
use std::collections::HashMap;
use std::path::Path;

pub const LANGS_XML: &str = include_str!("../resources/langs.model.xml");

#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct LangDef {
    pub name: String,
    pub exts: Vec<String>,
    pub comment_line: Option<String>,
    pub comment_start: Option<String>,
    pub comment_end: Option<String>,
    /// keyword class name ("instre1", "type1", "substyle1", ...) → words
    pub keywords: Vec<(String, String)>,
}

pub struct Langs {
    pub defs: HashMap<String, LangDef>,
}

/// Index of a keyword class into Scintilla's SCI_SETKEYWORDS slots
/// (LANG_INDEX_* in NppConstants.h).
pub fn keyword_class_index(class: &str) -> Option<usize> {
    Some(match class {
        "instre1" => 0,
        "instre2" => 1,
        "type1" => 2,
        "type2" => 3,
        "type3" => 4,
        "type4" => 5,
        "type5" => 6,
        "type6" => 7,
        "type7" => 8,
        _ => return None,
    })
}

impl Langs {
    pub fn load() -> Langs {
        Self::parse(LANGS_XML)
    }

    pub fn parse(xml: &str) -> Langs {
        let mut defs = HashMap::new();
        if let Ok(doc) = roxmltree::Document::parse(xml) {
            for node in doc.descendants().filter(|n| n.has_tag_name("Language")) {
                let name = node.attribute("name").unwrap_or_default().to_string();
                if name.is_empty() {
                    continue;
                }
                let exts = node
                    .attribute("ext")
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
                let nonempty = |s: Option<&str>| s.filter(|v| !v.is_empty()).map(|v| v.to_string());
                let keywords = node
                    .children()
                    .filter(|c| c.has_tag_name("Keywords"))
                    .map(|c| (c.attribute("name").unwrap_or_default().to_string(), c.text().unwrap_or_default().to_string()))
                    .collect();
                defs.insert(
                    name.clone(),
                    LangDef {
                        name,
                        exts,
                        comment_line: nonempty(node.attribute("commentLine")),
                        comment_start: nonempty(node.attribute("commentStart")),
                        comment_end: nonempty(node.attribute("commentEnd")),
                        keywords,
                    },
                );
            }
        }
        Langs { defs }
    }

    pub fn get(&self, name: &str) -> Option<&LangDef> {
        self.defs.get(name)
    }

    pub fn keywords(&self, name: &str, class: &str) -> &str {
        self.get(name)
            .and_then(|d| d.keywords.iter().find(|(c, _)| c == class).map(|(_, w)| w.as_str()))
            .unwrap_or("")
    }

    /// Detect the language from a file name (extension or well-known file
    /// names), as Notepad++ `NppParameters::getLangFromExt` does.
    pub fn detect_from_path(&self, path: &Path) -> Option<String> {
        let file_name = path.file_name()?.to_string_lossy().to_string();
        let lower = file_name.to_ascii_lowercase();
        let special = match lower.as_str() {
            "makefile" | "gnumakefile" => Some("makefile"),
            "cmakelists.txt" => Some("cmake"),
            "dockerfile" | ".bashrc" | ".bash_profile" | ".zshrc" | ".profile" => Some("bash"),
            "cargo.lock" => Some("toml"),
            _ => None,
        };
        if let Some(s) = special {
            return Some(s.to_string());
        }
        let ext = Path::new(&lower).extension()?.to_string_lossy().to_string();
        // Notepad++ walks languages in the order of the language table.
        for info in LANGS {
            if let Some(def) = self.defs.get(info.name) {
                if info.name == "normal" {
                    continue;
                }
                if def.exts.iter().any(|e| *e == ext) {
                    return Some(info.name.to_string());
                }
            }
        }
        None
    }

    /// Port of `FileManager::detectLanguageFromTextBeginning` (Buffer.cpp):
    /// shebang lines and a few well-known first lines.
    pub fn detect_from_content(text: &str) -> Option<&'static str> {
        let start = text.trim_start_matches('\u{FEFF}');
        let first_line: &str = start.lines().next().unwrap_or("");
        if first_line.starts_with("#!") {
            for (pat, lang) in [("sh", "bash"), ("python", "python"), ("perl", "perl"), ("php", "php"), ("ruby", "ruby"), ("node", "javascript.js")] {
                if first_line.contains(pat) {
                    return Some(lang);
                }
            }
            return None;
        }
        let trimmed = start.trim_start();
        for (pat, lang) in [("<?xml", "xml"), ("<?php", "php"), ("<html", "html"), ("<!DOCTYPE html", "html"), ("<?", "php")] {
            if trimmed.starts_with(pat) {
                return Some(lang);
            }
        }
        None
    }
}

pub fn info(name: &str) -> Option<&'static LangInfo> {
    LANGS.iter().find(|l| l.name == name)
}

/// Languages offered in the Language menu (internal ones are hidden).
pub fn menu_langs() -> Vec<&'static LangInfo> {
    let mut v: Vec<&'static LangInfo> = LANGS
        .iter()
        .filter(|l| !matches!(l.name, "normal" | "searchResult" | "udf" | "javascript" | "errorlist"))
        .collect();
    v.sort_by_key(|l| l.short.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_model() {
        let l = Langs::load();
        assert!(l.defs.len() > 80, "only {} languages", l.defs.len());
        let cpp = l.get("cpp").unwrap();
        assert_eq!(cpp.comment_line.as_deref(), Some("//"));
        assert!(l.keywords("cpp", "instre1").contains("while"));
    }

    #[test]
    fn detects_by_extension() {
        let l = Langs::load();
        assert_eq!(l.detect_from_path(Path::new("/a/b/main.rs")).as_deref(), Some("rust"));
        assert_eq!(l.detect_from_path(Path::new("x.PY")).as_deref(), Some("python"));
        assert_eq!(l.detect_from_path(Path::new("index.html")).as_deref(), Some("html"));
        assert_eq!(l.detect_from_path(Path::new("Makefile")).as_deref(), Some("makefile"));
        assert_eq!(l.detect_from_path(Path::new("a.json")).as_deref(), Some("json"));
        assert_eq!(l.detect_from_path(Path::new("a.unknownext")), None);
    }

    #[test]
    fn detects_by_content() {
        assert_eq!(Langs::detect_from_content("#!/usr/bin/env python3\n"), Some("python"));
        assert_eq!(Langs::detect_from_content("<?xml version=\"1.0\"?>"), Some("xml"));
        assert_eq!(Langs::detect_from_content("hello"), None);
    }

    #[test]
    fn every_table_lexer_exists_in_lexilla() {
        extern "C" {
            fn CreateLexer(name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        }
        for info in LANGS {
            if matches!(info.lexer, "null" | "user" | "searchResult") {
                continue;
            }
            let c = std::ffi::CString::new(info.lexer).unwrap();
            let p = unsafe { CreateLexer(c.as_ptr()) };
            assert!(!p.is_null(), "no lexer {} for {}", info.lexer, info.name);
        }
    }
}
