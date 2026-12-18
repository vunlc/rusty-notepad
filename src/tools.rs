//! Macro ▸ Save/Delete/play saved macros, Run ▸ Run… with Notepad++'s
//! variables and saved commands, and Window ▸ Windows… (Notepad++
//! `RunMacroDlg`, `RunDlg`, `WindowsDlg`).

use crate::app::{App, MACRO};
use crate::config::{RunCommand, SavedMacro};
use crate::dialogs::{self, rect, Form, FIRST};
use crate::scintilla_consts::*;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSAlert, NSView};
use objc2_foundation::NSString;
use std::path::Path;

/// Notepad++ Run dialog variables.
pub const RUN_VARS: [&str; 12] = [
    "FULL_CURRENT_PATH",
    "CURRENT_DIRECTORY",
    "FILE_NAME",
    "NAME_PART",
    "EXT_PART",
    "CURRENT_WORD",
    "CURRENT_LINE",
    "CURRENT_COLUMN",
    "CURRENT_LINESTR",
    "NPP_DIRECTORY",
    "NPP_FULL_FILE_PATH",
    "CLIPBOARD_TEXT",
];

/// Single-quote `v` for /bin/sh.
pub fn sh_quote(v: &str) -> String {
    format!("'{}'", v.replace('\'', "'\\''"))
}

/// Expand `$(VAR)` and `$(SYS.NAME)` in a /bin/sh command template. Every
/// value is shell-quoted for the quoting context it appears in (bare, inside
/// "…" or inside '…'), so file names or selected text can never inject
/// shell syntax. Unknown variables are left as they are.
pub fn expand_vars(cmd: &str, get: &dyn Fn(&str) -> Option<String>) -> String {
    #[derive(PartialEq, Clone, Copy)]
    enum Ctx {
        Bare,
        Double,
        Single,
    }
    let mut out = String::new();
    let mut ctx = Ctx::Bare;
    let mut i = 0;
    let b = cmd.as_bytes();
    while i < b.len() {
        if cmd[i..].starts_with("$(") {
            if let Some(j) = cmd[i + 2..].find(')') {
                let name = &cmd[i + 2..i + 2 + j];
                let val = if let Some(sys) = name.strip_prefix("SYS.") { std::env::var(sys).ok() } else { get(name) };
                if let Some(v) = val {
                    match ctx {
                        Ctx::Bare => out.push_str(&sh_quote(&v)),
                        // Close the quote, insert the quoted value, reopen.
                        Ctx::Double => {
                            out.push('"');
                            out.push_str(&sh_quote(&v));
                            out.push('"');
                        }
                        Ctx::Single => {
                            out.push('\'');
                            out.push_str(&sh_quote(&v));
                            out.push('\'');
                        }
                    }
                    i += 3 + j;
                    continue;
                }
            }
        }
        let c = cmd[i..].chars().next().unwrap_or(' ');
        match (ctx, c) {
            (Ctx::Bare, '\\') | (Ctx::Double, '\\') => {
                // Keep an escaped character as is.
                out.push(c);
                i += 1;
                if let Some(n) = cmd[i..].chars().next() {
                    out.push(n);
                    i += n.len_utf8();
                }
                continue;
            }
            (Ctx::Bare, '"') => ctx = Ctx::Double,
            (Ctx::Double, '"') => ctx = Ctx::Bare,
            (Ctx::Bare, '\'') => ctx = Ctx::Single,
            (Ctx::Single, '\'') => ctx = Ctx::Bare,
            _ => {}
        }
        out.push(c);
        i += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cmd: &str, val: &str) -> String {
        let line = expand_vars(cmd, &|n| (n == "X").then(|| val.to_string()));
        let out = std::process::Command::new("/bin/sh").arg("-c").arg(format!("printf %s {line}")).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    }

    #[test]
    fn values_are_quoted_in_every_context() {
        let evil = "a b'\"$(touch /nonexistent/x)`id`;$HOME\\";
        assert_eq!(run("$(X)", evil), evil);
        assert_eq!(run("\"$(X)\"", evil), evil);
        assert_eq!(run("'$(X)'", evil), evil);
        assert_eq!(run("\"pre/$(X)/post\"", evil), format!("pre/{evil}/post"));
        assert_eq!(run("pre$(X)", "v"), "prev");
        assert_eq!(expand_vars("$(UNKNOWN) x", &|_| None), "$(UNKNOWN) x");
    }
}

impl App {
    /// Value of a Run variable for the current document.
    pub(crate) fn run_var(&self, name: &str) -> Option<String> {
        let d = self.current_doc();
        let path = d.path.as_deref();
        let s = &self.sci;
        let exe = std::env::current_exe().ok();
        Some(match name {
            "FULL_CURRENT_PATH" => d.full_name(),
            "CURRENT_DIRECTORY" => path.and_then(Path::parent).map(|p| p.display().to_string()).unwrap_or_default(),
            "FILE_NAME" => d.display_name(),
            "NAME_PART" => path.and_then(Path::file_stem).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| d.display_name()),
            "EXT_PART" => path.and_then(Path::extension).map(|p| format!(".{}", p.to_string_lossy())).unwrap_or_default(),
            "CURRENT_WORD" => self.selection_or_word(),
            "CURRENT_LINE" => (s.line_from_pos(s.current_pos()) + 1).to_string(),
            "CURRENT_COLUMN" => (s.send(SCI_GETCOLUMN, s.current_pos(), 0) + 1).to_string(),
            "CURRENT_LINESTR" => {
                let l = s.line_from_pos(s.current_pos());
                s.text_range(s.line_start(l), s.line_end(l))
            }
            "NPP_DIRECTORY" => exe.as_ref().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default(),
            "NPP_FULL_FILE_PATH" => exe.map(|p| p.display().to_string()).unwrap_or_default(),
            "CLIPBOARD_TEXT" => unsafe { objc2_app_kit::NSPasteboard::generalPasteboard().stringForType(objc2_app_kit::NSPasteboardTypeString) }
                .map(|s| s.to_string())
                .unwrap_or_default(),
            _ => return None,
        })
    }

    /// Run a command line through /bin/sh (detached), after variable expansion.
    pub(crate) fn run_user_command(&mut self, cmd: &str) {
        let line = expand_vars(cmd, &|n| self.run_var(n));
        let dir = self.current_doc().path.as_deref().and_then(Path::parent).map(|p| p.to_path_buf());
        let mut c = std::process::Command::new("/bin/sh");
        c.arg("-c").arg(&line);
        if let Some(d) = dir.filter(|d| d.is_dir()) {
            c.current_dir(d);
        }
        if let Err(e) = c.stdin(std::process::Stdio::null()).spawn() {
            dialogs::info(self.mtm, "Run", &format!("Cannot run the command:\n{line}\n\n{e}"));
        }
    }

    /// Run ▸ Run… dialog: a command line (with history from the saved
    /// commands), Run / Save… / Cancel.
    pub(crate) fn run_dialog(&mut self) {
        let mtm = self.mtm;
        let mut f = Form::new(mtm, "Run…", "The Program to Run (run with /bin/sh; variables such as $(FULL_CURRENT_PATH), $(CURRENT_WORD), $(SYS.HOME) are expanded):", 460.0);
        let cmd = f.field("", &self.settings.run_last, 460.0);
        let names: Vec<String> = std::iter::once("— saved commands —".to_string()).chain(self.settings.run_commands.iter().map(|c| c.name.clone())).collect();
        let pick = f.popup("Saved:", &names, 0);
        let vars: Vec<String> = std::iter::once("— insert variable —".to_string()).chain(RUN_VARS.iter().map(|v| format!("$({v})"))).collect();
        let var = f.popup("Variables:", &vars, 0);
        {
            let cmds: Vec<String> = self.settings.run_commands.iter().map(|c| c.command.clone()).collect();
            let field = f.field_ref(cmd);
            let pop = f.popup_ref(pick);
            f.on_change(pick, move || {
                let i = pop.indexOfSelectedItem();
                if i > 0 {
                    if let Some(c) = cmds.get(i as usize - 1) {
                        field.setStringValue(&NSString::from_str(c));
                    }
                }
            });
            let field = f.field_ref(cmd);
            let pop = f.popup_ref(var);
            f.on_change(var, move || {
                let i = pop.indexOfSelectedItem();
                if i > 0 {
                    let cur = field.stringValue().to_string();
                    field.setStringValue(&NSString::from_str(&format!("{cur}$({})", RUN_VARS[i as usize - 1])));
                    pop.selectItemAtIndex(0);
                }
            });
        }
        let r = f.run(&["Run", "Save…", "Cancel"]);
        let line = f.text(cmd);
        if r == 2 || line.trim().is_empty() {
            return;
        }
        self.settings.run_last = line.clone();
        if r == 1 {
            let Some(name) = dialogs::prompt(mtm, "Save Command", "Name:", "") else { return };
            if name.trim().is_empty() {
                return;
            }
            let shortcut = dialogs::prompt(mtm, "Save Command", "Shortcut (e.g. Cmd+Shift+F5; empty for none):", "").unwrap_or_default();
            self.settings.run_commands.push(RunCommand { name: name.trim().into(), command: line, shortcut: shortcut.trim().into() });
            let _ = self.settings.save();
            self.build_dynamic_main_menus();
            return;
        }
        self.run_user_command(&line);
    }

    /// Run ▸ Modify Shortcut/Delete Command…
    pub(crate) fn manage_run_commands(&mut self) {
        self.manage_list(true);
    }

    /// Macro ▸ Delete/modify saved macros.
    pub(crate) fn delete_macro(&mut self) {
        self.manage_list(false);
    }

    fn manage_list(&mut self, run: bool) {
        let mtm = self.mtm;
        loop {
            let items: Vec<(String, String)> = if run {
                self.settings.run_commands.iter().map(|c| (c.name.clone(), c.shortcut.clone())).collect()
            } else {
                self.settings.macros.iter().map(|m| (m.name.clone(), m.shortcut.clone())).collect()
            };
            if items.is_empty() {
                dialogs::info(mtm, if run { "Run commands" } else { "Macros" }, "There is nothing saved yet.");
                return;
            }
            let title = if run { "Modify Shortcut / Delete Command" } else { "Modify Shortcut / Delete Macro" };
            let mut f = Form::new(mtm, title, "Select an item:", 420.0);
            let labels: Vec<String> = items.iter().map(|(n, s)| if s.is_empty() { n.clone() } else { format!("{n}    ({s})") }).collect();
            let pick = f.popup("", &labels, 0);
            let r = f.run(&["Modify…", "Delete", "Close"]);
            let i = f.selected(pick);
            match r {
                0 => {
                    let (name, sc) = &items[i];
                    let Some(n) = dialogs::prompt(mtm, title, "Name:", name) else { continue };
                    let Some(s) = dialogs::prompt(mtm, title, "Shortcut (e.g. Cmd+Alt+1; empty for none):", sc) else { continue };
                    if run {
                        let c = &mut self.settings.run_commands[i];
                        c.name = n.trim().into();
                        c.shortcut = s.trim().into();
                    } else {
                        let m = &mut self.settings.macros[i];
                        m.name = n.trim().into();
                        m.shortcut = s.trim().into();
                    }
                }
                1 => {
                    if run {
                        self.settings.run_commands.remove(i);
                    } else {
                        self.settings.macros.remove(i);
                    }
                }
                _ => break,
            }
            let _ = self.settings.save();
            self.build_dynamic_main_menus();
        }
    }

    /// Macro ▸ Save Current Recorded Macro…
    pub(crate) fn save_macro(&mut self) {
        let steps = MACRO.with(|m| m.borrow().steps.clone());
        if steps.is_empty() {
            dialogs::info(self.mtm, "Save Current Recorded Macro", "There is no recorded macro.");
            return;
        }
        let Some(name) = dialogs::prompt(self.mtm, "Save Current Recorded Macro", "Name:", "") else { return };
        if name.trim().is_empty() {
            return;
        }
        let shortcut = dialogs::prompt(self.mtm, "Save Current Recorded Macro", "Shortcut (e.g. Cmd+Alt+1; empty for none):", "").unwrap_or_default();
        self.settings.macros.push(SavedMacro { name: name.trim().into(), shortcut: shortcut.trim().into(), steps });
        let _ = self.settings.save();
        self.build_dynamic_main_menus();
    }

    pub(crate) fn play_saved_macro(&mut self, i: usize) {
        if let Some(m) = self.settings.macros.get(i) {
            let steps = m.steps.clone();
            self.play_steps(&steps, 1);
        }
    }

    /// Window ▸ Windows…: list of open documents with Activate / Save /
    /// Close Window(s) / Sort.
    pub(crate) fn show_windows_dialog(&mut self) {
        let mtm = self.mtm;
        loop {
            let a = NSAlert::new(mtm);
            a.setMessageText(&NSString::from_str("Windows"));
            for b in ["Activate", "Save", "Close Window(s)", "Sort Tabs", "OK"] {
                a.addButtonWithTitle(&NSString::from_str(b));
            }
            let v = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 560.0, 300.0));
            let tree = crate::panels::TreePanel::new(mtm, "windows", &[("Name", 170.0), ("Path", 260.0), ("Type", 60.0), ("Size", 60.0)]);
            let mut b = crate::panels::TreeBuilder::default();
            for i in 0..self.docs.len() {
                let d = &self.docs[i];
                let name = if self.is_dirty(i) { format!("{}*", d.display_name()) } else { d.display_name() };
                let path = d.path.as_deref().and_then(Path::parent).map(|p| p.display().to_string()).unwrap_or_default();
                let ty = crate::langs::info(&d.lang).map(|l| l.short.to_string()).unwrap_or_else(|| d.lang.clone());
                let ty = d.udl.clone().unwrap_or(ty);
                let size = self.doc_length(i).to_string();
                b.add(None, crate::panels::Node::new(vec![name, path, ty, size], i.to_string(), 0));
            }
            tree.set_tree(b);
            tree.outline().setAllowsMultipleSelection(true);
            tree.select(Some(self.cur));
            let sv = tree.view();
            sv.setFrame(rect(0.0, 0.0, 560.0, 300.0));
            v.addSubview(&sv);
            a.setAccessoryView(Some(&v));
            a.layout();
            let r = a.runModal() - FIRST;
            let sel: Vec<usize> = tree.selected_all();
            match r {
                0 => {
                    if let Some(&i) = sel.first() {
                        self.switch_to(i);
                    }
                    return;
                }
                1 => {
                    for &i in &sel {
                        self.save_doc(i);
                    }
                }
                2 => {
                    let ids = sel.iter().filter_map(|&i| self.docs.get(i).map(|d| d.id)).collect();
                    self.close_docs(ids);
                }
                3 => self.sort_tabs(0),
                _ => return,
            }
        }
    }
}
