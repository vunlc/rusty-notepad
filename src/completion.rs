//! Auto-completion and call tips wired into the editor (Notepad++'s
//! `AutoCompletion` driven from NppNotification.cpp).

use crate::app::App;
use crate::autocomplete::{AutoCompleteOptions, AutoMode};

impl App {
    pub(crate) fn ac_options(&self) -> AutoCompleteOptions {
        let st = &self.settings;
        AutoCompleteOptions {
            mode: match st.ac_mode {
                0 => AutoMode::Off,
                1 => AutoMode::Func,
                2 => AutoMode::Word,
                _ => AutoMode::Both,
            },
            from_nth_char: st.ac_from_char.max(1),
            ignore_numbers: st.ac_ignore_numbers,
            func_params_hint: st.ac_param_hint,
            auto_close_html_xml_tag: st.ac_close_tag,
            ..Default::default()
        }
    }

    fn ensure_ac_language(&mut self) {
        let Some(d) = self.docs.get(self.cur) else { return };
        let lang = d.udl.clone().unwrap_or_else(|| d.lang.clone());
        if self.completer.language() != lang {
            self.completer.set_language(&lang);
        }
        self.completer.set_dark_theme(self.theme.is_dark());
    }

    pub(crate) fn autocomplete_char_added(&mut self, ch: i32) {
        let Some(c) = u32::try_from(ch).ok().and_then(char::from_u32) else { return };
        // Word completion scans the whole document on every keystroke.
        if self.cur_large() {
            return;
        }
        self.ensure_ac_language();
        let opts = self.ac_options();
        self.completer.on_char_added(&self.sci, c, &opts);
    }

    pub(crate) fn autocomplete_update_ui(&mut self) {
        self.completer.on_update_ui(&self.sci);
    }

    pub(crate) fn autocomplete_calltip_click(&mut self, position: i32) {
        self.completer.on_calltip_click(&self.sci, position);
    }

    pub(crate) fn autocomplete_selection(&mut self, method: i32) {
        let opts = self.ac_options();
        self.completer.on_autoc_selection(&self.sci, method, &opts);
    }

    /// Edit ▸ Auto-Completion commands.
    pub(crate) fn autocomplete_command(&mut self, id: isize) {
        use crate::cmd::*;
        self.ensure_ac_language();
        let opts = self.ac_options();
        match id {
            EDIT_FUNC_COMPLETION => {
                self.completer.show_function_completion(&self.sci);
            }
            EDIT_WORD_COMPLETION => {
                self.completer.show_word_completion(&self.sci, &opts);
            }
            EDIT_PARAM_HINT => {
                self.completer.show_call_tip(&self.sci);
            }
            EDIT_PARAM_PREV => self.completer.show_prev_overload(&self.sci),
            EDIT_PARAM_NEXT => self.completer.show_next_overload(&self.sci),
            EDIT_PATH_COMPLETION => self.path_completion(),
            _ => {}
        }
    }

    /// Edit ▸ Auto-Completion ▸ Path Completion (AutoCompletion::showPathCompletion).
    fn path_completion(&mut self) {
        use crate::scintilla_consts::*;
        let s = &self.sci;
        let pos = s.current_pos();
        let line_start = s.line_start(s.line_from_pos(pos));
        let before = s.text_range(line_start, pos);
        // The path is the text after the last whitespace or quote.
        let start = before.rfind(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '(' || c == '<').map(|i| i + 1).unwrap_or(0);
        let typed = &before[start..];
        if !typed.starts_with('/') && !typed.starts_with('~') {
            return;
        }
        let expanded = if let Some(rest) = typed.strip_prefix('~') {
            format!("{}{}", dirs::home_dir().map(|h| h.display().to_string()).unwrap_or_default(), rest)
        } else {
            typed.to_string()
        };
        let (dir, prefix) = match expanded.rfind('/') {
            Some(i) => (&expanded[..=i], &expanded[i + 1..]),
            None => return,
        };
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut names: Vec<String> = rd
            .flatten()
            .map(|e| {
                let n = e.file_name().to_string_lossy().to_string();
                if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    format!("{n}/")
                } else {
                    n
                }
            })
            .filter(|n| n.to_lowercase().starts_with(&prefix.to_lowercase()) && !n.contains('\n'))
            .collect();
        if names.is_empty() {
            return;
        }
        names.sort_by_key(|n| n.to_lowercase());
        s.send(SCI_AUTOCSETSEPARATOR, '\n' as usize, 0);
        s.send_str(SCI_AUTOCSHOW, prefix.len(), &names.join("\n"));
        s.send(SCI_AUTOCSETSEPARATOR, ' ' as usize, 0);
    }
}
