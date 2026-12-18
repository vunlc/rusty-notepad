//! Macro ▸ Save/Delete/play saved macros and Window ▸ Windows… (Notepad++
//! `RunMacroDlg`, `WindowsDlg`).

use crate::app::{App, MACRO};
use crate::config::SavedMacro;
use crate::dialogs::{self, rect, Form, FIRST};
use objc2::MainThreadOnly;
use objc2_app_kit::{NSAlert, NSView};
use objc2_foundation::NSString;
use std::path::Path;

impl App {
    /// Macro ▸ Delete/modify saved macros.
    pub(crate) fn delete_macro(&mut self) {
        let mtm = self.mtm;
        loop {
            let items: Vec<(String, String)> = self.settings.macros.iter().map(|m| (m.name.clone(), m.shortcut.clone())).collect();
            if items.is_empty() {
                dialogs::info(mtm, "Macros", "There is nothing saved yet.");
                return;
            }
            let title = "Modify Shortcut / Delete Macro";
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
                    let m = &mut self.settings.macros[i];
                    m.name = n.trim().into();
                    m.shortcut = s.trim().into();
                }
                1 => {
                    self.settings.macros.remove(i);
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
