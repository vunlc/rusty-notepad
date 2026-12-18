//! Command-line arguments (Notepad++ `CmdLineParams`, the subset that
//! makes sense on macOS).

use std::path::PathBuf;

pub const HELP: &str = "Usage:\n\n\
rusty-notepad [--help] [-multiInst] [-noPlugin] [-l<Language>] [-n<line>] [-c<column>] [-p<pos>] \
[-x<left>] [-y<top>] [-nosession] [-notabbar] [-ro] [-alwaysOnTop] [-openFoldersAsWorkspace] [filePath]\n\n\
--help : This help message\n\
-multiInst : Launch another Rusty Notepad instance\n\
-noPlugin : Launch without loading any plugin\n\
-l<Language> : Open file or Ghost type with syntax highlighting of choice (e.g. -lpython)\n\
-n<line> : Scroll to indicated line on filePath\n\
-c<column> : Scroll to indicated column on filePath\n\
-p<pos> : Scroll to indicated position on filePath\n\
-x<left> : Move window to indicated left side position on the screen\n\
-y<top> : Move window to indicated top position on the screen\n\
-nosession : Launch without previous session\n\
-notabbar : Launch without tab bar\n\
-ro : Make the filePath read-only\n\
-alwaysOnTop : Make the window always on top\n\
-openFoldersAsWorkspace : open filePath(s) of folder(s) as workspace\n\
filePath : file or folder name to open (absolute or relative path name)";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct CmdLine {
    pub files: Vec<PathBuf>,
    pub help: bool,
    pub multi_inst: bool,
    pub no_plugin: bool,
    pub lang: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub pos: Option<usize>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub no_session: bool,
    pub no_tabbar: bool,
    pub read_only: bool,
    pub always_on_top: bool,
    pub folders_as_workspace: bool,
}

impl CmdLine {
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> CmdLine {
        let mut c = CmdLine::default();
        for a in args {
            if a.starts_with("-psn") || a == "--selftest" || a.starts_with("-NS") {
                continue;
            }
            let lower = a.to_ascii_lowercase();
            if a == "--help" || a == "-h" {
                c.help = true;
            } else if lower == "-multiinst" {
                c.multi_inst = true;
            } else if lower == "-noplugin" {
                c.no_plugin = true;
            } else if lower == "-nosession" {
                c.no_session = true;
            } else if lower == "-notabbar" {
                c.no_tabbar = true;
            } else if lower == "-ro" {
                c.read_only = true;
            } else if lower == "-alwaysontop" {
                c.always_on_top = true;
            } else if lower == "-openfoldersasworkspace" {
                c.folders_as_workspace = true;
            } else if let Some(v) = a.strip_prefix("-l").filter(|v| !v.is_empty() && !lower.starts_with("-lo")) {
                c.lang = Some(v.to_ascii_lowercase());
            } else if let Some(v) = a.strip_prefix("-n").and_then(|v| v.parse().ok()) {
                c.line = Some(v);
            } else if let Some(v) = a.strip_prefix("-c").and_then(|v| v.parse().ok()) {
                c.column = Some(v);
            } else if let Some(v) = a.strip_prefix("-p").and_then(|v| v.parse().ok()) {
                c.pos = Some(v);
            } else if let Some(v) = a.strip_prefix("-x").and_then(|v| v.parse().ok()) {
                c.x = Some(v);
            } else if let Some(v) = a.strip_prefix("-y").and_then(|v| v.parse().ok()) {
                c.y = Some(v);
            } else if a.starts_with('-') && a.len() > 1 && !std::path::Path::new(&a).exists() {
                // Unknown option: ignored, as Notepad++ does.
            } else {
                c.files.push(PathBuf::from(a));
            }
        }
        c
    }

    pub fn from_env() -> CmdLine {
        CmdLine::parse(std::env::args().skip(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_options() {
        let c = CmdLine::parse(["-n12", "-c3", "-lpython", "-ro", "-nosession", "-multiInst", "a.txt", "-psn_0_1"].map(String::from));
        assert_eq!(c.line, Some(12));
        assert_eq!(c.column, Some(3));
        assert_eq!(c.lang.as_deref(), Some("python"));
        assert!(c.read_only && c.no_session && c.multi_inst);
        assert_eq!(c.files, vec![PathBuf::from("a.txt")]);
    }
}
