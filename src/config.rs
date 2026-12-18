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
    // --- View ▸ Show Symbol extras
    pub show_wrap_symbol: bool,
    pub show_npc: bool,
    pub show_cc_unicode_eol: bool,
    // --- Split view
    pub split_ratio: f64,
    pub zoom_sync: bool,
    // --- Docking panels
    pub dock_width: f64,
    /// Panels open in the dock, by id ("funclist", "docmap", ...).
    pub dock_panels: Vec<String>,
    pub dock_active: String,
    pub workspace_folders: Vec<String>,
    /// Workspace files of Project Panel 1..3.
    pub project_workspaces: Vec<Option<String>>,
    // --- Auto-completion (Preferences ▸ Auto-Completion)
    /// 0 = off, 1 = function, 2 = word, 3 = function and word.
    pub ac_mode: u8,
    pub ac_from_char: usize,
    pub ac_ignore_numbers: bool,
    pub ac_param_hint: bool,
    pub ac_close_tag: bool,
    // --- Localization (nativeLang file stem; "english" = built-in)
    pub ui_language: String,
    // --- Shortcut Mapper overrides: command id → key spec ("cmd+shift+K",
    // "" = no shortcut)
    pub shortcuts: std::collections::BTreeMap<isize, String>,
    // --- Run menu
    pub run_commands: Vec<RunCommand>,
    pub run_last: String,
    // --- Saved macros (Macro ▸ Save Current Recorded Macro)
    pub macros: Vec<SavedMacro>,
    pub search_engine: String,
    // --- Printing
    pub print_line_numbers: bool,
    pub print_header: bool,
    pub print_footer: bool,
    /// Scintilla SC_PRINT_* mode: 0 = as on screen, 1 = invert, 2 = black
    /// on white, 3 = colour on white, 4 = colour on white for text styles
    /// only, 5 = screen colours including the line-number margin.
    pub print_colour_mode: u8,
    /// Header / footer texts: left, middle, right (Notepad++ variables such
    /// as $(FULL_CURRENT_PATH) and $(CURRENT_PRINTING_PAGE) are expanded).
    pub print_header_parts: [String; 3],
    pub print_footer_parts: [String; 3],
    // --- Style Configurator: theme name → style key → user override
    pub style_overrides: std::collections::BTreeMap<String, crate::style_config::StyleOverrides>,
    // --- Misc
    pub multi_instance: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct RunCommand {
    pub name: String,
    pub command: String,
    pub shortcut: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SavedMacro {
    pub name: String,
    pub shortcut: String,
    pub steps: Vec<crate::app::MacroStep>,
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
            show_wrap_symbol: false,
            show_npc: false,
            show_cc_unicode_eol: true,
            split_ratio: 0.5,
            zoom_sync: true,
            dock_width: 280.0,
            dock_panels: Vec::new(),
            dock_active: String::new(),
            workspace_folders: Vec::new(),
            project_workspaces: vec![None, None, None],
            ac_mode: 3,
            ac_from_char: 1,
            ac_ignore_numbers: true,
            ac_param_hint: true,
            ac_close_tag: false,
            ui_language: "english".into(),
            shortcuts: Default::default(),
            run_commands: default_run_commands(),
            run_last: String::new(),
            macros: Vec::new(),
            search_engine: "https://www.google.com/search?q=$(CURRENT_WORD)".into(),
            print_line_numbers: true,
            print_header: true,
            print_footer: true,
            print_colour_mode: 0,
            print_header_parts: ["$(FULL_CURRENT_PATH)".into(), String::new(), "$(SHORT_DATE) $(TIME)".into()],
            print_footer_parts: [String::new(), "$(CURRENT_PRINTING_PAGE)".into(), String::new()],
            style_overrides: Default::default(),
            multi_instance: false,
        }
    }
}

/// Notepad++'s default Run menu entries (shortcuts.xml UserDefinedCommands),
/// adapted to macOS.
pub fn default_run_commands() -> Vec<RunCommand> {
    let c = |name: &str, command: &str| RunCommand { name: name.into(), command: command.into(), shortcut: String::new() };
    vec![
        c("Get PHP help", "open \"https://www.php.net/$(CURRENT_WORD)\""),
        c("Wikipedia Search", "open \"https://en.wikipedia.org/wiki/Special:Search?search=$(CURRENT_WORD)\""),
        c("Open file in another instance", "\"$(NPP_FULL_FILE_PATH)\" -multiInst -nosession \"$(FULL_CURRENT_PATH)\""),
        c("Open in Terminal", "open -a Terminal \"$(CURRENT_DIRECTORY)\""),
    ]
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
    /// User Defined Language of the document (by name).
    pub udl: Option<String>,
    pub encoding: String,
    pub eol: Option<Eol>,
    pub first_visible_line: usize,
    pub caret: usize,
    pub anchor: usize,
    pub bookmarks: Vec<usize>,
    pub read_only: bool,
    pub pinned: bool,
    pub tab_color: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Session {
    pub files: Vec<SessionFile>,
    pub active: usize,
    /// Documents of the second view.
    pub sub_files: Vec<SessionFile>,
    pub sub_active: usize,
    /// 0 = main view had the focus, 1 = second view.
    pub active_view: u8,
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
