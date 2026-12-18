//! Project Panels (Notepad++'s ProjectPanel.cpp): workspaces of projects,
//! folders and files, stored in Notepad++'s `.workspace` XML format:
//!
//! ```xml
//! <NotepadPlus>
//!     <Project name="Demo">
//!         <Folder name="src">
//!             <File name="src/main.c" />
//!         </Folder>
//!     </Project>
//! </NotepadPlus>
//! ```
//! File names are stored relative to the workspace file when they are
//! inside its folder (`getRelativePath`), and resolved against it on load.

use crate::app::App;
use crate::cmd;
use crate::dialogs;
use crate::panels::{Node, TreeBuilder};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{NSPoint, NSString};
use std::path::{Path, PathBuf};

pub const KIND_WS: u8 = 10;
pub const KIND_PROJECT: u8 = 11;
pub const KIND_FOLDER: u8 = 12;
pub const KIND_FILE: u8 = 13;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjItem {
    pub name: String,
    pub kind: u8,
    /// Absolute path (files only).
    pub path: Option<PathBuf>,
    pub children: Vec<ProjItem>,
}

#[derive(Clone, Debug, Default)]
pub struct ProjectWorkspace {
    pub file: Option<PathBuf>,
    pub projects: Vec<ProjItem>,
    pub dirty: bool,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

impl ProjectWorkspace {
    pub fn parse(xml: &str, base: Option<&Path>) -> Result<ProjectWorkspace, String> {
        let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
        let root = doc.root_element();
        if root.tag_name().name() != "NotepadPlus" {
            return Err("Not a Notepad++ workspace file".into());
        }
        fn walk(n: roxmltree::Node, base: Option<&Path>) -> Vec<ProjItem> {
            let mut out = Vec::new();
            for c in n.children().filter(|c| c.is_element()) {
                let name = c.attribute("name").unwrap_or("").to_string();
                match c.tag_name().name() {
                    "Project" => out.push(ProjItem { name, kind: KIND_PROJECT, path: None, children: walk(c, base) }),
                    "Folder" => out.push(ProjItem { name, kind: KIND_FOLDER, path: None, children: walk(c, base) }),
                    "File" => {
                        let rel = name.replace('\\', "/");
                        let p = PathBuf::from(&rel);
                        let abs = if p.is_absolute() { p } else { base.map(|b| b.join(&p)).unwrap_or(p) };
                        let display = abs.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(rel);
                        out.push(ProjItem { name: display, kind: KIND_FILE, path: Some(abs), children: Vec::new() });
                    }
                    _ => {}
                }
            }
            out
        }
        Ok(ProjectWorkspace { file: None, projects: walk(root, base), dirty: false })
    }

    pub fn load(path: &Path) -> Result<ProjectWorkspace, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut ws = Self::parse(&text, path.parent())?;
        ws.file = Some(path.to_path_buf());
        Ok(ws)
    }

    /// The XML for this workspace saved as `target`.
    pub fn to_xml(&self, target: Option<&Path>) -> String {
        let base = target.and_then(|t| t.parent());
        fn write(items: &[ProjItem], base: Option<&Path>, depth: usize, out: &mut String) {
            let ind = "    ".repeat(depth);
            for it in items {
                match it.kind {
                    KIND_PROJECT | KIND_FOLDER => {
                        let tag = if it.kind == KIND_PROJECT { "Project" } else { "Folder" };
                        out.push_str(&format!("{ind}<{tag} name=\"{}\">\n", esc(&it.name)));
                        write(&it.children, base, depth + 1, out);
                        out.push_str(&format!("{ind}</{tag}>\n"));
                    }
                    _ => {
                        let p = it.path.clone().unwrap_or_default();
                        let name = match base.and_then(|b| p.strip_prefix(b).ok()) {
                            Some(rel) => rel.to_string_lossy().to_string(),
                            None => p.to_string_lossy().to_string(),
                        };
                        out.push_str(&format!("{ind}<File name=\"{}\" />\n", esc(&name)));
                    }
                }
            }
        }
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" ?>\n<NotepadPlus>\n");
        write(&self.projects, base, 1, &mut out);
        out.push_str("</NotepadPlus>\n");
        out
    }

    pub fn save_to(&mut self, path: &Path, keep: bool) -> Result<(), String> {
        std::fs::write(path, self.to_xml(Some(path))).map_err(|e| e.to_string())?;
        if keep {
            self.file = Some(path.to_path_buf());
            self.dirty = false;
        }
        Ok(())
    }

    pub fn title(&self) -> String {
        self.file.as_ref().and_then(|f| f.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Workspace".into())
    }

    /// Children list addressed by an index path ("" = the projects).
    pub fn list_mut(&mut self, path: &[usize]) -> Option<&mut Vec<ProjItem>> {
        let mut list = &mut self.projects;
        for &i in path {
            list = &mut list.get_mut(i)?.children;
        }
        Some(list)
    }

    pub fn item(&self, path: &[usize]) -> Option<&ProjItem> {
        let (last, parent) = path.split_last()?;
        let mut list = &self.projects;
        for &i in parent {
            list = &list.get(i)?.children;
        }
        list.get(*last)
    }

    pub fn item_mut(&mut self, path: &[usize]) -> Option<&mut ProjItem> {
        let (last, parent) = path.split_last()?;
        self.list_mut(parent)?.get_mut(*last)
    }

    pub fn remove(&mut self, path: &[usize]) -> Option<ProjItem> {
        let (last, parent) = path.split_last()?;
        let l = self.list_mut(parent)?;
        if *last < l.len() {
            let r = l.remove(*last);
            self.dirty = true;
            Some(r)
        } else {
            None
        }
    }

    /// Move an item up (-1) or down (+1) among its siblings.
    pub fn move_item(&mut self, path: &[usize], delta: isize) -> Option<Vec<usize>> {
        let (last, parent) = path.split_last()?;
        let l = self.list_mut(parent)?;
        let to = *last as isize + delta;
        if to < 0 || to as usize >= l.len() {
            return None;
        }
        l.swap(*last, to as usize);
        self.dirty = true;
        let mut p = parent.to_vec();
        p.push(to as usize);
        Some(p)
    }
}

pub fn parse_key(key: &str) -> Vec<usize> {
    key.split('/').filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect()
}

fn key_of(path: &[usize]) -> String {
    path.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("/")
}

impl App {
    fn project_panel_id(n: usize) -> String {
        format!("project{}", n + 1)
    }

    pub(crate) fn refresh_project(&mut self, n: usize) {
        let id = Self::project_panel_id(n);
        let Some(t) = self.panels.ui.get(&id).and_then(|u| u.tree.clone()) else { return };
        let expanded = t.expanded_keys();
        let ws = &self.panels.projects[n];
        let mut b = TreeBuilder::default();
        let title = format!("{}{}", if ws.dirty { "*" } else { "" }, ws.title());
        let root = b.add(None, Node { cells: vec![title], key: "ws".into(), kind: KIND_WS, expanded: true, ..Default::default() });
        fn add(b: &mut TreeBuilder, parent: usize, items: &[ProjItem], prefix: &mut Vec<usize>, expanded: &[String]) {
            for (i, it) in items.iter().enumerate() {
                prefix.push(i);
                let key = key_of(prefix);
                let exp = expanded.contains(&key) || it.kind == KIND_PROJECT;
                let missing = it.kind == KIND_FILE && it.path.as_ref().map(|p| !p.exists()).unwrap_or(true);
                let label = if missing { format!("{} (missing)", it.name) } else { it.name.clone() };
                let ni = b.add(Some(parent), Node { cells: vec![label], key, kind: it.kind, expanded: exp, ..Default::default() });
                add(b, ni, &it.children, prefix, expanded);
                prefix.pop();
            }
        }
        add(&mut b, root, &ws.projects, &mut Vec::new(), &expanded);
        t.set_tree(b);
    }

    pub(crate) fn project_open_node(&mut self, n: usize, key: &str) {
        let path = self.panels.projects[n].item(&parse_key(key)).and_then(|it| it.path.clone());
        if let Some(p) = path {
            self.open_paths(&[p]);
        }
    }

    pub(crate) fn build_project_menu(&mut self, n: usize, node: Option<&Node>, menu: &NSMenu) {
        let mtm = self.mtm;
        let add = |title: &str, tag: isize| menu.addItem(&crate::menu::make_item(mtm, title, tag, "", Default::default()));
        let sep = || menu.addItem(&NSMenuItem::separatorItem(mtm));
        self.panels.ctx = Some((Self::project_panel_id(n), node.and_then(|x| self.project_tree_index(n, &x.key))));
        match node.map(|x| x.kind) {
            None | Some(KIND_WS) => {
                add("New Workspace", cmd::PROJ_NEW_WS);
                add("Open Workspace…", cmd::PROJ_OPEN_WS);
                add("Reload Workspace", cmd::PROJ_RELOAD_WS);
                add("Save", cmd::PROJ_SAVE_WS);
                add("Save As…", cmd::PROJ_SAVEAS_WS);
                add("Save a Copy As…", cmd::PROJ_SAVECOPY_WS);
                sep();
                add("Add New Project", cmd::PROJ_ADD_PROJECT);
            }
            Some(KIND_FILE) => {
                add("Open", cmd::PROJ_OPEN_FILE);
                add("Rename", cmd::PROJ_RENAME);
                add("Modify File Path…", cmd::PROJ_MODIFY_PATH);
                add("Remove", cmd::PROJ_REMOVE);
                sep();
                add("Move Up", cmd::PROJ_MOVE_UP);
                add("Move Down", cmd::PROJ_MOVE_DOWN);
            }
            Some(_) => {
                add("Rename", cmd::PROJ_RENAME);
                add("Add Folder", cmd::PROJ_ADD_FOLDER);
                add("Add Files…", cmd::PROJ_ADD_FILES);
                add("Add Files from Directory…", cmd::PROJ_ADD_DIR);
                add("Remove", cmd::PROJ_REMOVE);
                sep();
                add("Move Up", cmd::PROJ_MOVE_UP);
                add("Move Down", cmd::PROJ_MOVE_DOWN);
            }
        }
    }

    fn project_tree_index(&self, n: usize, key: &str) -> Option<usize> {
        self.panels.ui.get(&Self::project_panel_id(n)).and_then(|u| u.tree.as_ref()).and_then(|t| t.find_key(key))
    }

    /// The Workspace ▾ / Edit ▾ toolbar buttons pop up the menus.
    fn popup_project_menu(&mut self, n: usize, edit: bool) {
        let id = Self::project_panel_id(n);
        let Some(ui) = self.panels.ui.get(&id) else { return };
        let node = if edit { ui.tree.as_ref().and_then(|t| t.selected().and_then(|i| t.node(i))) } else { None };
        let anchor = ui.toolbar.clone();
        let menu = NSMenu::new(self.mtm);
        if edit && node.is_none() {
            return;
        }
        self.build_project_menu(n, node.as_ref(), &menu);
        if let Some(tb) = anchor {
            let x = if edit { 110.0 } else { 4.0 };
            menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(x, 0.0), Some(&tb));
        }
    }

    fn save_workspace(&mut self, n: usize, mode: u8) -> bool {
        // mode: 0 save, 1 save as, 2 save a copy as
        let target = if mode == 0 { self.panels.projects[n].file.clone() } else { None };
        let target = match target {
            Some(t) => t,
            None => match dialogs::save_file(self.mtm, &format!("{}.workspace", self.panels.projects[n].title()), None) {
                Some(p) => p,
                None => return false,
            },
        };
        match self.panels.projects[n].save_to(&target, mode != 2) {
            Ok(()) => {
                if mode != 2 {
                    self.settings.project_workspaces[n] = Some(target.to_string_lossy().to_string());
                }
                true
            }
            Err(e) => {
                dialogs::info(self.mtm, "Save workspace", &e);
                false
            }
        }
    }

    /// Ask to save a modified workspace; false if cancelled.
    fn confirm_workspace_dropped(&mut self, n: usize) -> bool {
        if !self.panels.projects[n].dirty {
            return true;
        }
        match dialogs::alert(self.mtm, "Project Panel", "The workspace was modified. Do you want to save it?", &["Save", "Cancel", "Don't Save"], true) {
            0 => self.save_workspace(n, 0),
            2 => true,
            _ => false,
        }
    }

    pub(crate) fn project_command(&mut self, id: isize) {
        if (cmd::PROJ_MENU_BASE..cmd::PROJ_MENU_BASE + 3).contains(&id) {
            return self.popup_project_menu((id - cmd::PROJ_MENU_BASE) as usize, false);
        }
        if (cmd::PROJ_EDIT_MENU_BASE..cmd::PROJ_EDIT_MENU_BASE + 3).contains(&id) {
            return self.popup_project_menu((id - cmd::PROJ_EDIT_MENU_BASE) as usize, true);
        }
        let Some((panel, node)) = self.panels.ctx.clone() else { return };
        let Some(n) = panel.strip_prefix("project").and_then(|x| x.parse::<usize>().ok()).map(|x| x.clamp(1, 3) - 1) else { return };
        let key = node.and_then(|i| self.panels.ui.get(&panel).and_then(|u| u.tree.as_ref()).and_then(|t| t.node(i))).map(|x| x.key).unwrap_or_default();
        let path = parse_key(if key == "ws" { "" } else { &key });
        let mtm = self.mtm;
        match id {
            cmd::PROJ_NEW_WS => {
                if self.confirm_workspace_dropped(n) {
                    self.panels.projects[n] = ProjectWorkspace::default();
                    self.settings.project_workspaces[n] = None;
                }
            }
            cmd::PROJ_OPEN_WS => {
                if self.confirm_workspace_dropped(n) {
                    if let Some(f) = dialogs::open_files(mtm, None).into_iter().next() {
                        match ProjectWorkspace::load(&f) {
                            Ok(ws) => {
                                self.panels.projects[n] = ws;
                                self.settings.project_workspaces[n] = Some(f.to_string_lossy().to_string());
                            }
                            Err(e) => dialogs::info(mtm, "Open workspace", &e),
                        }
                    }
                }
            }
            cmd::PROJ_RELOAD_WS => {
                if let Some(f) = self.panels.projects[n].file.clone() {
                    if let Ok(ws) = ProjectWorkspace::load(&f) {
                        self.panels.projects[n] = ws;
                    }
                }
            }
            cmd::PROJ_SAVE_WS => {
                self.save_workspace(n, 0);
            }
            cmd::PROJ_SAVEAS_WS => {
                self.save_workspace(n, 1);
            }
            cmd::PROJ_SAVECOPY_WS => {
                self.save_workspace(n, 2);
            }
            cmd::PROJ_ADD_PROJECT => {
                if let Some(name) = dialogs::prompt(mtm, "Add New Project", "Project name:", "Project Name") {
                    let ws = &mut self.panels.projects[n];
                    ws.projects.push(ProjItem { name, kind: KIND_PROJECT, path: None, children: Vec::new() });
                    ws.dirty = true;
                }
            }
            cmd::PROJ_ADD_FOLDER => {
                if let Some(name) = dialogs::prompt(mtm, "Add Folder", "Folder name:", "Folder Name") {
                    let ws = &mut self.panels.projects[n];
                    if let Some(l) = ws.item_mut(&path).map(|it| &mut it.children) {
                        l.push(ProjItem { name, kind: KIND_FOLDER, path: None, children: Vec::new() });
                        ws.dirty = true;
                    }
                }
            }
            cmd::PROJ_ADD_FILES => {
                let files = dialogs::open_files(mtm, None);
                let ws = &mut self.panels.projects[n];
                if let Some(l) = ws.item_mut(&path).map(|it| &mut it.children) {
                    for f in files {
                        let name = f.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                        l.push(ProjItem { name, kind: KIND_FILE, path: Some(f), children: Vec::new() });
                    }
                    ws.dirty = true;
                }
            }
            cmd::PROJ_ADD_DIR => {
                if let Some(dir) = dialogs::choose_dir(mtm, None) {
                    let ws = &mut self.panels.projects[n];
                    if let Some(l) = ws.item_mut(&path).map(|it| &mut it.children) {
                        l.extend(folder_items(&dir));
                        ws.dirty = true;
                    }
                }
            }
            cmd::PROJ_RENAME => {
                let cur = self.panels.projects[n].item(&path).map(|it| it.name.clone()).unwrap_or_default();
                if let Some(name) = dialogs::prompt(mtm, "Rename", "New name:", &cur) {
                    let ws = &mut self.panels.projects[n];
                    if let Some(it) = ws.item_mut(&path) {
                        it.name = name;
                        ws.dirty = true;
                    }
                }
            }
            cmd::PROJ_MODIFY_PATH => {
                let cur = self.panels.projects[n].item(&path).and_then(|it| it.path.clone()).unwrap_or_default();
                if let Some(p) = dialogs::prompt(mtm, "Modify File Path", "File path:", &cur.to_string_lossy()) {
                    let ws = &mut self.panels.projects[n];
                    if let Some(it) = ws.item_mut(&path) {
                        let pb = PathBuf::from(p);
                        it.name = pb.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                        it.path = Some(pb);
                        ws.dirty = true;
                    }
                }
            }
            cmd::PROJ_REMOVE => {
                let kind = self.panels.projects[n].item(&path).map(|it| it.kind);
                let ok = kind == Some(KIND_FILE)
                    || dialogs::alert(mtm, "Remove", "All the sub-items will be removed.\nAre you sure you want to remove it?", &["Remove", "Cancel"], true) == 0;
                if ok {
                    self.panels.projects[n].remove(&path);
                }
            }
            cmd::PROJ_MOVE_UP | cmd::PROJ_MOVE_DOWN => {
                self.panels.projects[n].move_item(&path, if id == cmd::PROJ_MOVE_UP { -1 } else { 1 });
            }
            cmd::PROJ_OPEN_FILE => self.project_open_node(n, &key),
            _ => return,
        }
        self.refresh_project(n);
    }

    /// Ask to save modified workspaces at quit; false if cancelled.
    pub(crate) fn confirm_workspaces_at_quit(&mut self) -> bool {
        (0..3).all(|n| self.confirm_workspace_dropped(n))
    }
}

/// "Add Files from Directory": the folder's files and sub-folders.
fn folder_items(dir: &Path) -> Vec<ProjItem> {
    let name = dir.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let mut kids = Vec::new();
    for n in crate::panels::dir_children(dir, false) {
        let p = PathBuf::from(&n.key);
        if n.kind == 1 {
            kids.extend(folder_items(&p));
        } else {
            kids.push(ProjItem { name: n.cells[0].clone(), kind: KIND_FILE, path: Some(p), children: Vec::new() });
        }
    }
    vec![ProjItem { name, kind: KIND_FOLDER, path: None, children: kids }]
}

#[allow(dead_code)]
fn _ns(_: &NSString) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_round_trip() {
        let xml = r#"<NotepadPlus>
    <Project name="Demo">
        <Folder name="src">
            <File name="src\main.c" />
            <File name="/abs/other.h" />
        </Folder>
        <File name="README.md" />
    </Project>
</NotepadPlus>"#;
        let base = Path::new("/work/demo");
        let ws = ProjectWorkspace::parse(xml, Some(base)).unwrap();
        assert_eq!(ws.projects.len(), 1);
        let p = &ws.projects[0];
        assert_eq!(p.name, "Demo");
        assert_eq!(p.children[0].kind, KIND_FOLDER);
        assert_eq!(p.children[0].children[0].path.as_deref(), Some(Path::new("/work/demo/src/main.c")));
        assert_eq!(p.children[0].children[1].path.as_deref(), Some(Path::new("/abs/other.h")));
        assert_eq!(p.children[1].name, "README.md");
        let out = ws.to_xml(Some(&base.join("demo.workspace")));
        assert!(out.contains("<File name=\"src/main.c\" />"));
        assert!(out.contains("<File name=\"/abs/other.h\" />"));
        let again = ProjectWorkspace::parse(&out, Some(base)).unwrap();
        assert_eq!(again.projects, ws.projects);
    }

    #[test]
    fn move_and_remove() {
        let mut ws = ProjectWorkspace::default();
        for n in ["a", "b", "c"] {
            ws.projects.push(ProjItem { name: n.into(), kind: KIND_PROJECT, ..Default::default() });
        }
        assert_eq!(ws.move_item(&[0], 1), Some(vec![1]));
        assert_eq!(ws.projects[1].name, "a");
        assert_eq!(ws.move_item(&[2], 1), None);
        assert_eq!(ws.remove(&[0]).unwrap().name, "b");
        assert_eq!(ws.projects.len(), 2);
        assert!(ws.dirty);
    }
}
