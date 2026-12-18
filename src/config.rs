//! Persistent settings and session, the equivalent of Notepad++'s
//! `config.xml` and `session.xml`, stored as JSON under
//! `~/Library/Application Support/Rusty Notepad/`.

use crate::encoding::Eol;
use crate::search::SearchOptions;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub font_name: String,
    pub font_size: u32,
    pub tab_width: u32,
    pub use_spaces: bool,
    pub word_wrap: bool,
    pub show_whitespace: bool,
    pub show_eol: bool,
    pub show_indent_guides: bool,
    pub show_line_numbers: bool,
    pub show_bookmark_margin: bool,
    pub show_fold_margin: bool,
    pub show_change_history: bool,
    pub highlight_current_line: bool,
    pub smart_highlight: bool,
    pub brace_highlight: bool,
    pub auto_indent: bool,
    pub auto_close_brackets: bool,
    pub remember_session: bool,
    pub backup_unsaved: bool,
    pub check_file_changes: bool,
    pub default_eol: Eol,
    pub edge_column: u32,
    pub zoom: i32,
    pub recent_files: Vec<String>,
    pub max_recent: usize,
    pub find_history: Vec<String>,
    pub replace_history: Vec<String>,
    pub search: SearchOptions,
    pub window_frame: Option<[f64; 4]>,
    pub date_time_format: String,
    pub show_status_bar: bool,
    pub show_tab_bar: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "Default".into(),
            font_name: "Menlo".into(),
            font_size: 12,
            tab_width: 4,
            use_spaces: false,
            word_wrap: false,
            show_whitespace: false,
            show_eol: false,
            show_indent_guides: true,
            show_line_numbers: true,
            show_bookmark_margin: true,
            show_fold_margin: true,
            show_change_history: true,
            highlight_current_line: true,
            smart_highlight: true,
            brace_highlight: true,
            auto_indent: true,
            auto_close_brackets: false,
            remember_session: true,
            backup_unsaved: true,
            check_file_changes: true,
            default_eol: Eol::Lf,
            edge_column: 0,
            zoom: 0,
            recent_files: Vec::new(),
            max_recent: 15,
            find_history: Vec::new(),
            replace_history: Vec::new(),
            search: SearchOptions { wrap: true, ..Default::default() },
            window_frame: None,
            date_time_format: "yyyy-MM-dd HH:mm:ss".into(),
            show_status_bar: true,
            show_tab_bar: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SessionFile {
    /// Path on disk, or None for an untitled ("new 1") document.
    pub path: Option<String>,
    pub untitled_name: Option<String>,
    /// Snapshot of unsaved content (Notepad++ "session snapshot").
    pub backup: Option<String>,
    pub lang: String,
    pub encoding: String,
    pub eol: Option<Eol>,
    pub first_visible_line: usize,
    pub caret: usize,
    pub anchor: usize,
    pub bookmarks: Vec<usize>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    pub files: Vec<SessionFile>,
    pub active: usize,
}

pub fn config_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("Rusty Notepad")
}

pub fn backup_dir() -> PathBuf {
    config_dir().join("backup")
}

fn read_json<T: for<'de> Deserialize<'de> + Default>(name: &str) -> T {
    let p = config_dir().join(name);
    std::fs::read(&p)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_json<T: Serialize>(name: &str, v: &T) -> std::io::Result<()> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    std::fs::rename(tmp, dir.join(name))
}

impl Settings {
    pub fn load() -> Settings {
        read_json("config.json")
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_json("config.json", self)
    }
    pub fn push_recent(&mut self, path: &str) {
        self.recent_files.retain(|p| p != path);
        self.recent_files.insert(0, path.to_string());
        self.recent_files.truncate(self.max_recent.max(1));
    }
    pub fn push_history(list: &mut Vec<String>, item: &str) {
        if item.is_empty() {
            return;
        }
        list.retain(|p| p != item);
        list.insert(0, item.to_string());
        list.truncate(20);
    }
}

impl Session {
    pub fn load() -> Session {
        read_json("session.json")
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_json("session.json", self)
    }
}

/// Convert a Notepad++-style date format ("yyyy-MM-dd HH:mm:ss") into a
/// chrono format string.
pub fn npp_date_format_to_chrono(fmt: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = fmt.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut n = 1;
        while i + n < chars.len() && chars[i + n] == c {
            n += 1;
        }
        let piece = match (c, n) {
            ('y', 4..) => "%Y".to_string(),
            ('y', _) => "%y".to_string(),
            ('M', 4..) => "%B".to_string(),
            ('M', 3) => "%b".to_string(),
            ('M', 2) => "%m".to_string(),
            ('M', 1) => "%-m".to_string(),
            ('d', 4..) => "%A".to_string(),
            ('d', 3) => "%a".to_string(),
            ('d', 2) => "%d".to_string(),
            ('d', 1) => "%-d".to_string(),
            ('H', 2..) => "%H".to_string(),
            ('H', 1) => "%-H".to_string(),
            ('h', 2..) => "%I".to_string(),
            ('h', 1) => "%-I".to_string(),
            ('m', 2..) => "%M".to_string(),
            ('m', 1) => "%-M".to_string(),
            ('s', 2..) => "%S".to_string(),
            ('s', 1) => "%-S".to_string(),
            ('t', _) => "%p".to_string(),
            ('%', _) => "%%".repeat(n),
            _ => chars[i..i + n].iter().collect(),
        };
        out.push_str(&piece);
        i += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_with_missing_fields() {
        let s: Settings = serde_json::from_str(r#"{"tab_width": 8}"#).unwrap();
        assert_eq!(s.tab_width, 8);
        assert_eq!(s.font_name, "Menlo");
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.tab_width, 8);
    }

    #[test]
    fn recent_list() {
        let mut s = Settings { max_recent: 2, ..Default::default() };
        s.push_recent("a");
        s.push_recent("b");
        s.push_recent("a");
        s.push_recent("c");
        assert_eq!(s.recent_files, vec!["c", "a"]);
    }

    #[test]
    fn date_format() {
        assert_eq!(npp_date_format_to_chrono("yyyy-MM-dd HH:mm:ss"), "%Y-%m-%d %H:%M:%S");
        assert_eq!(npp_date_format_to_chrono("d MMM yy, h:mm tt"), "%-d %b %y, %-I:%M %p");
    }
}
