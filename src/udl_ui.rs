//! User Defined Language integration: Language ▸ User Defined Language
//! menu, applying a UDL to a document, and the UDL dialog (Notepad++
//! `UserDefineDialog`).
//!
//! Load order (later definitions of the same name replace earlier ones):
//! the samples embedded in the binary, Notepad++'s single
//! `userDefineLang.xml` in the config folder, then every `*.xml` of the
//! `userDefineLangs` folder in file name order. Edits made in the dialog
//! are written back to the file the language was loaded from; built-in
//! samples and new languages get their own file in `userDefineLangs`, so
//! they override the embedded copy on the next load.

use crate::app::App;
use crate::cmd;
use crate::dialogs::{self, Form};
use crate::langs::Langs;
use crate::sci::Sci;
use crate::scintilla_consts::*;
use crate::styles::{color_from_ns, ns_color, Theme};
use crate::udl::{self, UdlStyle, UserLang, KEYWORD_LIST_NAMES, STYLE_NAMES};
use objc2::rc::Retained;
use objc2_app_kit::{
    NSButton, NSColorWell, NSControlStateValueOff, NSControlStateValueOn, NSMenu, NSMenuItem, NSPopUpButton, NSTextField,
    NSTextView,
};
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

// ---- loading -----------------------------------------------------------------

/// Where a loaded UDL came from (where edits are written back to).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UdlSource {
    /// A sample embedded in the binary.
    Embedded,
    /// A user file (`userDefineLang.xml` or a file of `userDefineLangs`).
    File(PathBuf),
    /// Created in the dialog, not saved yet.
    New,
}

#[derive(Debug, Clone)]
pub struct LoadedUdl {
    pub lang: UserLang,
    pub source: UdlSource,
}

/// `<config>/userDefineLangs`.
pub fn user_dir() -> PathBuf {
    crate::config::config_dir().join("userDefineLangs")
}

/// Notepad++'s single-file `userDefineLang.xml` in the config folder.
pub fn single_file() -> PathBuf {
    crate::config::config_dir().join("userDefineLang.xml")
}

fn read_udl_file(path: &Path) -> Result<Vec<UserLang>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    udl::parse(&String::from_utf8_lossy(&bytes))
}

/// All UDLs with their sources: embedded samples (by file name), then
/// `single` (if it exists), then the `*.xml` files of `dir` in file name
/// order. A language whose name was already loaded is replaced in place,
/// so the last definition wins and the menu order stays stable.
pub fn load_with_sources(single: Option<&Path>, dir: Option<&Path>) -> Vec<LoadedUdl> {
    let mut out: Vec<LoadedUdl> = Vec::new();
    let add = |found: Vec<UserLang>, source: &UdlSource, out: &mut Vec<LoadedUdl>| {
        for lang in found {
            let e = LoadedUdl { lang, source: source.clone() };
            match out.iter_mut().find(|x| x.lang.name == e.lang.name) {
                Some(slot) => *slot = e,
                None => out.push(e),
            }
        }
    };

    let mut embedded: Vec<(&str, &[u8])> = crate::embedded::list("userDefineLangs")
        .filter(|(n, _)| n.to_ascii_lowercase().ends_with(".xml"))
        .collect();
    embedded.sort_by(|a, b| a.0.cmp(b.0));
    for (_, bytes) in embedded {
        if let Ok(found) = udl::parse(&String::from_utf8_lossy(bytes)) {
            add(found, &UdlSource::Embedded, &mut out);
        }
    }

    if let Some(f) = single.filter(|f| f.is_file()) {
        if let Ok(found) = read_udl_file(f) {
            add(found, &UdlSource::File(f.to_path_buf()), &mut out);
        }
    }

    if let Some(dir) = dir {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.is_file() && p.extension().map(|e| e.eq_ignore_ascii_case("xml")).unwrap_or(false))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        for f in files {
            if let Ok(found) = read_udl_file(&f) {
                add(found, &UdlSource::File(f.clone()), &mut out);
            }
        }
    }
    out
}

// ---- detection -----------------------------------------------------------------

/// `getUserDefinedLangNameFromExt` for a path.
pub fn detect_udl(udls: &[UserLang], path: &Path, dark: bool) -> Option<String> {
    let name = path.file_name()?.to_string_lossy().to_string();
    udl::find_for_file(udls, &name, dark).map(|u| u.name.clone())
}

/// Language of a file from its name, as `Buffer::setFileName` determines
/// it: a UDL whose extensions match wins over the built-in languages.
/// Returns (language name, UDL name); the language is "udf" for a UDL.
pub fn detect_language(langs: &Langs, udls: &[UserLang], path: &Path, dark: bool) -> (Option<String>, Option<String>) {
    match detect_udl(udls, path, dark) {
        Some(u) => (Some("udf".to_string()), Some(u)),
        None => (langs.detect_from_path(path), None),
    }
}

/// The style part of `setUserLexer` for the UDL called `name` (if any) on
/// `sci`, relative to the theme's default colours.
pub(crate) fn apply_udl_styles(sci: &Sci, theme: &Theme, udls: &[UserLang], name: Option<&str>) {
    let Some(u) = name.and_then(|n| udl::find_by_name(udls, n)) else { return };
    let (fg, bg) = theme_default_colors(theme);
    u.apply_styles(sci, fg, bg);
}

fn theme_default_colors(theme: &Theme) -> (u32, u32) {
    let def = theme.global("Default Style");
    (def.and_then(|d| d.fg).unwrap_or(0x000000), def.and_then(|d| d.bg).unwrap_or(0xFFFFFF))
}

// ---- saving ----------------------------------------------------------------------

/// One language as edited in the dialog.
#[derive(Debug, Clone)]
pub struct UdlEdit {
    pub lang: UserLang,
    pub source: UdlSource,
    /// The language as loaded (None for languages created in the dialog).
    pub orig: Option<UserLang>,
}

impl UdlEdit {
    fn loaded(l: LoadedUdl) -> UdlEdit {
        UdlEdit { orig: Some(l.lang.clone()), lang: l.lang, source: l.source }
    }
    fn is_builtin(&self) -> bool {
        self.source == UdlSource::Embedded
    }
}

enum FileOp {
    Replace(String, UserLang),
    Remove(String),
}

/// A Notepad++ UDL document holding `langs`.
pub fn document_xml(langs: &[UserLang]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<NotepadPlus>\n");
    for l in langs {
        l.write_user_lang(&mut out, "    ");
    }
    out.push_str("</NotepadPlus>\n");
    out
}

/// A file name for a language: its name with characters unsafe in file
/// names replaced.
fn file_stem_for(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_.()+".contains(c) { c } else { '_' })
        .collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() {
        "udl".to_string()
    } else {
        s
    }
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let stem = file_stem_for(name);
    let mut p = dir.join(format!("{stem}.xml"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem} ({n}).xml"));
        n += 1;
    }
    p
}

/// Write the dialog's changes to disk: changed languages loaded from a user
/// file are rewritten in that file; changed built-in samples and new
/// languages get a new file in `dir`; removed languages are taken out of
/// their file (a file left empty is deleted). Returns the files written or
/// deleted.
pub fn save_changes(entries: &[UdlEdit], removed: &[UdlEdit], dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<(PathBuf, Vec<FileOp>)> = Vec::new();
    let mut push = |p: &PathBuf, op: FileOp| match files.iter_mut().find(|(q, _)| q == p) {
        Some(e) => e.1.push(op),
        None => files.push((p.clone(), vec![op])),
    };
    for r in removed {
        if let (UdlSource::File(p), Some(o)) = (&r.source, &r.orig) {
            push(p, FileOp::Remove(o.name.clone()));
        }
    }
    let mut new_langs: Vec<&UserLang> = Vec::new();
    for e in entries {
        if e.orig.as_ref() == Some(&e.lang) {
            continue;
        }
        match (&e.source, &e.orig) {
            (UdlSource::File(p), Some(o)) => push(p, FileOp::Replace(o.name.clone(), e.lang.clone())),
            _ => new_langs.push(&e.lang),
        }
    }

    let mut touched = Vec::new();
    for (p, ops) in files {
        let mut langs = read_udl_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        for op in ops {
            match op {
                FileOp::Replace(name, l) => match langs.iter().rposition(|x| x.name == name) {
                    Some(i) => langs[i] = l,
                    None => langs.push(l),
                },
                FileOp::Remove(name) => langs.retain(|x| x.name != name),
            }
        }
        if langs.is_empty() {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        } else {
            std::fs::write(&p, document_xml(&langs)).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        touched.push(p);
    }
    if !new_langs.is_empty() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for l in new_langs {
        let p = unique_path(dir, &l.name);
        std::fs::write(&p, l.to_xml()).map_err(|e| format!("{}: {e}", p.display()))?;
        touched.push(p);
    }
    Ok(touched)
}

/// (old name, new name) of the languages renamed in the dialog.
pub fn renames_of(entries: &[UdlEdit]) -> Vec<(String, String)> {
    entries
        .iter()
        .filter_map(|e| e.orig.as_ref().filter(|o| o.name != e.lang.name).map(|o| (o.name.clone(), e.lang.name.clone())))
        .collect()
}

// ---- App integration -------------------------------------------------------------

impl App {
    /// Load the built-in and user UDLs into `self.udls` and re-apply them to
    /// the open documents that use one.
    pub(crate) fn reload_udls(&mut self) {
        self.reload_udls_renamed(&[]);
    }

    fn reload_udls_renamed(&mut self, renames: &[(String, String)]) {
        let single = single_file();
        let dir = user_dir();
        self.udls = load_with_sources(Some(&single), Some(&dir)).into_iter().map(|l| l.lang).collect();
        self.reapply_udl_docs_in_view(renames);
        self.with_other_pane(|a| a.reapply_udl_docs_in_view(renames));
        if !self.docs.is_empty() {
            self.refresh_chrome();
        }
    }

    /// After the UDL set changed: follow renames, drop UDLs that no longer
    /// exist and re-attach the lexer of every UDL document of the active
    /// view (the shown one now, the others when they are next shown).
    fn reapply_udl_docs_in_view(&mut self, renames: &[(String, String)]) {
        if self.docs.is_empty() {
            return;
        }
        let udls = &self.udls;
        for d in self.docs.iter_mut() {
            let Some(name) = d.udl.clone() else { continue };
            let name = renames.iter().find(|(o, _)| *o == name).map(|(_, n)| n.clone()).unwrap_or(name);
            if udl::find_by_name(udls, &name).is_some() {
                d.udl = Some(name);
            } else {
                d.udl = None;
                d.lang = "normal".into();
            }
            d.lexer_set = false;
        }
        if !self.docs[self.cur].lexer_set {
            self.apply_language();
        }
    }

    /// The UDL branch of `apply_language` (`defineDocType` for L_USER):
    /// returns false when the current document has no (existing) UDL.
    pub(crate) fn apply_udl_language(&mut self) -> bool {
        let cur = self.cur;
        let Some(name) = self.docs[cur].udl.clone() else { return false };
        let Some(u) = udl::find_by_name(&self.udls, &name) else {
            let d = &mut self.docs[cur];
            d.udl = None;
            if d.lang == "udf" {
                d.lang = "normal".into();
            }
            return false;
        };
        u.apply(&self.sci);
        let d = &mut self.docs[cur];
        d.lang = "udf".into();
        d.lexer_set = true;
        self.apply_styles();
        self.sci.send(SCI_COLOURISE, 0, -1);
        true
    }

    /// UDL of the current document's file name (light/dark variant chosen by
    /// the current theme).
    pub(crate) fn detect_language_of(&self, path: &Path) -> (Option<String>, Option<String>) {
        detect_language(&self.langs, &self.udls, path, self.theme.is_dark())
    }

    /// Language ▸ User Defined Language ▸ <name>.
    pub(crate) fn set_udl_by_index(&mut self, i: usize) {
        let Some(name) = self.udls.get(i).map(|u| u.name.clone()) else { return };
        if self.docs.is_empty() {
            return;
        }
        let d = &mut self.docs[self.cur];
        d.udl = Some(name);
        d.lang = "udf".into();
        self.apply_language();
        self.refresh_chrome();
    }

    /// Language ▸ User Defined Language submenu.
    pub(crate) fn fill_udl_menu(&self, menu: &NSMenu) {
        let mtm = self.mtm;
        menu.removeAllItems();
        menu.addItem(&crate::menu::make_item(mtm, "Define your language…", cmd::SETTINGS_UDL, "", Default::default()));
        menu.addItem(&crate::menu::make_item(mtm, "Open User Defined Language folder…", cmd::LANG_UDL_FOLDER, "", Default::default()));
        if !self.udls.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        let cur = self.docs.get(self.cur).and_then(|d| d.udl.clone());
        for (i, u) in self.udls.iter().enumerate() {
            let item = crate::menu::make_item(mtm, &u.name, cmd::LANG_UDL_BASE + i as isize, "", Default::default());
            if cur.as_deref() == Some(u.name.as_str()) {
                item.setState(1);
            }
            menu.addItem(&item);
        }
    }

    /// Settings ▸ User Defined Language… (Notepad++ `UserDefineDialog`).
    pub(crate) fn show_udl_dialog(&mut self) {
        let mtm = self.mtm;
        let (def_fg, def_bg) = theme_default_colors(&self.theme);
        let loaded = load_with_sources(Some(&single_file()), Some(&user_dir()));
        let cur_name = if self.docs.is_empty() { None } else { self.docs[self.cur].udl.clone() };
        let cur = cur_name.and_then(|n| loaded.iter().position(|l| l.lang.name == n)).unwrap_or(0);
        let st = Rc::new(RefCell::new(DlgState {
            entries: loaded.into_iter().map(UdlEdit::loaded).collect(),
            removed: Vec::new(),
            cur,
            kw: udl::SCE_USER_KWLIST_KEYWORDS1,
            style: udl::SCE_USER_STYLE_DEFAULT,
            loaded_fg: None,
            loaded_bg: None,
        }));
        let mut imported = false;

        let accepted = loop {
            let (form, ctl) = build_udl_form(mtm, &st);
            let r = form.run(&["OK", "Cancel", "Manage…"]);
            {
                let mut s = st.borrow_mut();
                ctl.commit_all(&mut s);
            }
            ctl.fg.deactivate();
            ctl.bg.deactivate();
            drop(form);
            match r {
                0 => break true,
                2 => {
                    if self.udl_manage(&st, def_fg, def_bg) {
                        imported = true;
                    }
                }
                _ => break false,
            }
        };

        if accepted {
            let s = st.borrow();
            match save_changes(&s.entries, &s.removed, &user_dir()) {
                Ok(_) => {
                    let renames = renames_of(&s.entries);
                    drop(s);
                    self.reload_udls_renamed(&renames);
                }
                Err(e) => {
                    drop(s);
                    dialogs::info(mtm, "User Defined Language", &format!("Could not save the languages:\n\n{e}"));
                    self.reload_udls();
                }
            }
        } else if imported {
            self.reload_udls();
        } else {
            return;
        }
        self.build_dynamic_main_menus();
        if !self.docs.is_empty() {
            self.refresh_chrome();
        }
    }

    /// The "Manage…" actions: Create New, Save As, Rename, Remove, Import,
    /// Export. Returns true if files were imported into the user folder.
    fn udl_manage(&mut self, st: &Rc<RefCell<DlgState>>, def_fg: u32, def_bg: u32) -> bool {
        let mtm = self.mtm;
        let title = "User Defined Language";
        let cur_name = {
            let s = st.borrow();
            s.entries.get(s.cur).map(|e| e.lang.name.clone())
        };
        let text = match &cur_name {
            Some(n) => format!("Current language: {n}"),
            None => "No language defined.".to_string(),
        };
        let r = dialogs::alert(mtm, title, &text, &["Create New…", "Save As…", "Rename…", "Remove", "Import…", "Export…", "Back"], false);
        let name_ok = |s: &DlgState, name: &str, except: Option<usize>| -> Result<String, String> {
            let name = name.trim();
            if name.is_empty() {
                return Err("The name cannot be empty.".into());
            }
            if s.entries.iter().enumerate().any(|(i, e)| Some(i) != except && e.lang.name == name) {
                return Err("This name is used by another language,\nplease give another one.".into());
            }
            Ok(name.to_string())
        };
        match r {
            // Create New / Save As
            0 | 1 => {
                if r == 1 && cur_name.is_none() {
                    return false;
                }
                let Some(name) = dialogs::prompt(mtm, if r == 0 { "Create New Language" } else { "Save Current Language As" }, "Name:", "") else {
                    return false;
                };
                let mut s = st.borrow_mut();
                match name_ok(&s, &name, None) {
                    Ok(name) => {
                        let lang = if r == 0 {
                            let mut l = UserLang::new_empty(&name);
                            l.start_at_theme(def_fg, def_bg);
                            l
                        } else {
                            let mut l = s.entries[s.cur].lang.clone();
                            l.name = name;
                            l
                        };
                        s.entries.push(UdlEdit { lang, source: UdlSource::New, orig: None });
                        s.cur = s.entries.len() - 1;
                    }
                    Err(e) => {
                        drop(s);
                        dialogs::info(mtm, title, &e);
                    }
                }
            }
            // Rename
            2 => {
                let Some(old) = cur_name else { return false };
                let Some(name) = dialogs::prompt(mtm, "Rename Current Language", "New name:", &old) else { return false };
                let mut s = st.borrow_mut();
                let cur = s.cur;
                match name_ok(&s, &name, Some(cur)) {
                    Ok(name) => s.entries[cur].lang.name = name,
                    Err(e) => {
                        drop(s);
                        dialogs::info(mtm, title, &e);
                    }
                }
            }
            // Remove
            3 => {
                let Some(name) = cur_name else { return false };
                let builtin = {
                    let s = st.borrow();
                    s.entries[s.cur].is_builtin()
                };
                if builtin {
                    dialogs::info(mtm, title, &format!("\"{name}\" is a built-in language and cannot be removed."));
                    return false;
                }
                let msg = format!("Are you sure you want to remove \"{name}\"?");
                if dialogs::alert(mtm, "Remove the current language", &msg, &["Remove", "Cancel"], true) == 0 {
                    let mut s = st.borrow_mut();
                    let cur = s.cur;
                    let e = s.entries.remove(cur);
                    s.removed.push(e);
                    s.cur = 0;
                }
            }
            // Import
            4 => return self.udl_import(st),
            // Export
            5 => {
                let Some(lang) = ({
                    let s = st.borrow();
                    s.entries.get(s.cur).map(|e| e.lang.clone())
                }) else {
                    return false;
                };
                if let Some(p) = dialogs::save_file(mtm, &format!("{}.xml", file_stem_for(&lang.name)), None) {
                    match std::fs::write(&p, lang.to_xml()) {
                        Ok(()) => dialogs::info(mtm, title, "Export successful"),
                        Err(e) => dialogs::info(mtm, title, &format!("Fail to export\n\n{e}")),
                    }
                }
            }
            _ => {}
        }
        false
    }

    /// Import: copy UDL files into the user folder and add their languages
    /// to the dialog.
    fn udl_import(&mut self, st: &Rc<RefCell<DlgState>>) -> bool {
        let mtm = self.mtm;
        let files = dialogs::open_files(mtm, None);
        let dir = user_dir();
        let mut any = false;
        let mut errors = Vec::new();
        for f in files {
            let langs = match read_udl_file(&f) {
                Ok(l) if !l.is_empty() => l,
                Ok(_) => {
                    errors.push(format!("{}: no language found", f.display()));
                    continue;
                }
                Err(e) => {
                    errors.push(format!("{}: {e}", f.display()));
                    continue;
                }
            };
            if std::fs::create_dir_all(&dir).is_err() {
                errors.push(format!("{}: cannot create folder", dir.display()));
                break;
            }
            let stem = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "udl".into());
            let dest = unique_path(&dir, &stem);
            if let Err(e) = std::fs::copy(&f, &dest) {
                errors.push(format!("{}: {e}", f.display()));
                continue;
            }
            any = true;
            let mut s = st.borrow_mut();
            for l in langs {
                let e = UdlEdit { orig: Some(l.clone()), lang: l, source: UdlSource::File(dest.clone()) };
                match s.entries.iter().position(|x| x.lang.name == e.lang.name) {
                    Some(i) => {
                        s.entries[i] = e;
                        s.cur = i;
                    }
                    None => {
                        s.entries.push(e);
                        s.cur = s.entries.len() - 1;
                    }
                }
            }
        }
        let title = "Import User Defined Language";
        if !errors.is_empty() {
            dialogs::info(mtm, title, &format!("Fail to import:\n\n{}", errors.join("\n")));
        } else if any {
            dialogs::info(mtm, title, "Import successful.");
        }
        any
    }
}

// ---- the dialog ------------------------------------------------------------------

struct DlgState {
    entries: Vec<UdlEdit>,
    removed: Vec<UdlEdit>,
    /// Selected language, keyword list and style.
    cur: usize,
    kw: usize,
    style: usize,
    /// Colours of the wells as loaded: a style colour only changes when its
    /// well was changed.
    loaded_fg: Option<u32>,
    loaded_bg: Option<u32>,
}

struct Ctl {
    lang: Retained<NSPopUpButton>,
    ext: Retained<NSTextField>,
    case_ignored: Retained<NSButton>,
    fold_comments: Retained<NSButton>,
    fold_compact: Retained<NSButton>,
    dark: Retained<NSButton>,
    pure_lc: Retained<NSPopUpButton>,
    dec_sep: Retained<NSPopUpButton>,
    kw_list: Retained<NSPopUpButton>,
    prefix: Retained<NSButton>,
    kw_text: Retained<NSTextView>,
    style: Retained<NSPopUpButton>,
    fg: Retained<NSColorWell>,
    bg: Retained<NSColorWell>,
    fg_transparent: Retained<NSButton>,
    bg_transparent: Retained<NSButton>,
    bold: Retained<NSButton>,
    italic: Retained<NSButton>,
    underline: Retained<NSButton>,
    font_name: Retained<NSTextField>,
    font_size: Retained<NSTextField>,
}

fn is_on(b: &NSButton) -> bool {
    b.state() == NSControlStateValueOn
}

fn set_on(b: &NSButton, on: bool) {
    b.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
}

fn popup_index(p: &NSPopUpButton) -> usize {
    p.indexOfSelectedItem().max(0) as usize
}

fn is_keyword_group(kw: usize) -> bool {
    (udl::SCE_USER_KWLIST_KEYWORDS1..=udl::SCE_USER_KWLIST_KEYWORDS8).contains(&kw)
}

impl Ctl {
    fn load_globals(&self, l: &UserLang) {
        self.ext.setStringValue(&NSString::from_str(&l.ext_string()));
        set_on(&self.case_ignored, l.case_ignored);
        set_on(&self.fold_comments, l.allow_fold_of_comments);
        set_on(&self.fold_compact, l.fold_compact);
        set_on(&self.dark, l.dark_mode_theme);
        self.pure_lc.selectItemAtIndex(l.force_pure_lc.clamp(0, 2) as isize);
        self.dec_sep.selectItemAtIndex(l.decimal_separator.clamp(0, 2) as isize);
    }

    fn commit_globals(&self, l: &mut UserLang) {
        let ext = self.ext.stringValue().to_string();
        if ext.split_whitespace().ne(l.extensions.iter().map(String::as_str)) {
            l.set_ext_string(&ext);
        }
        l.case_ignored = is_on(&self.case_ignored);
        l.allow_fold_of_comments = is_on(&self.fold_comments);
        l.fold_compact = is_on(&self.fold_compact);
        l.dark_mode_theme = is_on(&self.dark);
        l.force_pure_lc = popup_index(&self.pure_lc) as i32;
        l.decimal_separator = popup_index(&self.dec_sep) as i32;
    }

    fn load_kw(&self, l: &UserLang, kw: usize) {
        self.kw_text.setString(&NSString::from_str(&l.keyword_lists[kw]));
        let group = is_keyword_group(kw);
        self.prefix.setEnabled(group);
        set_on(&self.prefix, group && l.is_prefix[kw - udl::SCE_USER_KWLIST_KEYWORDS1]);
    }

    fn commit_kw(&self, l: &mut UserLang, kw: usize) {
        let text = self.kw_text.string().to_string().replace("\r\n", "\n");
        if text != l.keyword_lists[kw] {
            l.keyword_lists[kw] = text;
        }
        if is_keyword_group(kw) {
            l.is_prefix[kw - udl::SCE_USER_KWLIST_KEYWORDS1] = is_on(&self.prefix);
        }
    }

    /// Show a style; returns the colours of the wells as they read back.
    fn load_style(&self, sty: &UdlStyle) -> (Option<u32>, Option<u32>) {
        self.fg.setColor(&ns_color(sty.fg.unwrap_or(0x000000)));
        self.bg.setColor(&ns_color(sty.bg.unwrap_or(0xFFFFFF)));
        set_on(&self.fg_transparent, sty.color_style & udl::COLORSTYLE_FOREGROUND == 0);
        set_on(&self.bg_transparent, sty.color_style & udl::COLORSTYLE_BACKGROUND == 0);
        let fs = sty.font_style.unwrap_or(0);
        set_on(&self.bold, fs & udl::FONTSTYLE_BOLD != 0);
        set_on(&self.italic, fs & udl::FONTSTYLE_ITALIC != 0);
        set_on(&self.underline, fs & udl::FONTSTYLE_UNDERLINE != 0);
        self.font_name.setStringValue(&NSString::from_str(&sty.font_name));
        let size = sty.font_size.filter(|n| *n > 0).map(|n| n.to_string()).unwrap_or_default();
        self.font_size.setStringValue(&NSString::from_str(&size));
        (color_from_ns(&self.fg.color()), color_from_ns(&self.bg.color()))
    }

    fn commit_style(&self, sty: &mut UdlStyle, loaded_fg: Option<u32>, loaded_bg: Option<u32>) {
        let fg = color_from_ns(&self.fg.color());
        if fg.is_some() && fg != loaded_fg {
            sty.fg = fg;
        }
        let bg = color_from_ns(&self.bg.color());
        if bg.is_some() && bg != loaded_bg {
            sty.bg = bg;
        }
        let mut cs = 0;
        if !is_on(&self.fg_transparent) {
            cs |= udl::COLORSTYLE_FOREGROUND;
        }
        if !is_on(&self.bg_transparent) {
            cs |= udl::COLORSTYLE_BACKGROUND;
        }
        sty.color_style = cs;
        let mut fs = 0;
        if is_on(&self.bold) {
            fs |= udl::FONTSTYLE_BOLD;
        }
        if is_on(&self.italic) {
            fs |= udl::FONTSTYLE_ITALIC;
        }
        if is_on(&self.underline) {
            fs |= udl::FONTSTYLE_UNDERLINE;
        }
        if fs != 0 || sty.font_style.is_some() {
            sty.font_style = Some(fs);
        }
        sty.font_name = self.font_name.stringValue().to_string().trim().to_string();
        let size = self.font_size.stringValue().to_string();
        let size = size.trim();
        if size.is_empty() {
            if sty.font_size.map(|n| n > 0).unwrap_or(false) {
                sty.font_size = None;
            }
        } else if let Ok(n) = size.parse::<u32>() {
            sty.font_size = Some(n);
        }
    }

    fn load_all(&self, s: &mut DlgState) {
        let Some(e) = s.entries.get(s.cur) else { return };
        let l = &e.lang;
        self.load_globals(l);
        self.load_kw(l, s.kw);
        let (fg, bg) = match l.style(s.style) {
            Some(sty) => self.load_style(sty),
            None => self.load_style(&UdlStyle::new(s.style)),
        };
        s.loaded_fg = fg;
        s.loaded_bg = bg;
    }

    fn commit_all(&self, s: &mut DlgState) {
        let (cur, kw, style, lf, lb) = (s.cur, s.kw, s.style, s.loaded_fg, s.loaded_bg);
        let Some(e) = s.entries.get_mut(cur) else { return };
        let l = &mut e.lang;
        self.commit_globals(l);
        self.commit_kw(l, kw);
        if l.style(style).is_none() {
            l.styles.push(UdlStyle::new(style));
        }
        if let Some(sty) = l.style_mut(style) {
            self.commit_style(sty, lf, lb);
        }
    }
}

/// Build the dialog for the current state (a fresh NSAlert each time the
/// dialog is shown).
fn build_udl_form(mtm: objc2_foundation::MainThreadMarker, st: &Rc<RefCell<DlgState>>) -> (Form, Rc<Ctl>) {
    let s = st.borrow();
    let names: Vec<String> = s.entries.iter().map(|e| e.lang.name.clone()).collect();
    let mut f = Form::new(
        mtm,
        "User Defined Language",
        "Choose a language to edit. Use Manage… to create, save as, rename, remove, import or export languages.",
        580.0,
    );
    f.set_label_width(140.0);
    let lang = f.popup("User language:", &names, s.cur);
    let ext = f.field("Ext.:", "", 300.0);
    let checks = f.checks_row(&[("Ignore case", false), ("Fold comments", false), ("Fold compact", false), ("Dark mode", false)]);
    let pure_lc = f.popup(
        "Line comment position:",
        &["Allow anywhere".to_string(), "Force at beginning of line".to_string(), "Allow preceding whitespace".to_string()],
        0,
    );
    let dec_sep = f.popup("Decimal separator:", &["Dot".to_string(), "Comma".to_string(), "Both".to_string()], 0);
    let kw_names: Vec<String> = KEYWORD_LIST_NAMES.iter().map(|n| n.to_string()).collect();
    let kw_list = f.popup("Keyword list:", &kw_names, s.kw);
    let prefix = f.check("Prefix mode (keywords match the start of words)", false);
    let kw_text = f.area("Space separated words; quote multi-part keywords (\"else if\"):", "", 100.0);
    let style_names: Vec<String> = STYLE_NAMES.iter().map(|n| n.to_string()).collect();
    let style = f.popup("Style:", &style_names, s.style);
    let colors = f.colors_row(&[("Foreground:", None), ("Background:", None)]);
    let transparent = f.checks_row(&[("Transparent foreground", false), ("Transparent background", false)]);
    let font = f.checks_row(&[("Bold", false), ("Italic", false), ("Underline", false)]);
    let font_name = f.field("Font name:", "", 240.0);
    let font_size = f.field("Font size:", "", 60.0);
    drop(s);

    let ctl = Rc::new(Ctl {
        lang: f.popup_ref(lang),
        ext: f.field_ref(ext),
        case_ignored: f.check_ref(checks[0]),
        fold_comments: f.check_ref(checks[1]),
        fold_compact: f.check_ref(checks[2]),
        dark: f.check_ref(checks[3]),
        pure_lc: f.popup_ref(pure_lc),
        dec_sep: f.popup_ref(dec_sep),
        kw_list: f.popup_ref(kw_list),
        prefix: f.check_ref(prefix),
        kw_text: f.area_ref(kw_text),
        style: f.popup_ref(style),
        fg: f.color_ref(colors[0]),
        bg: f.color_ref(colors[1]),
        fg_transparent: f.check_ref(transparent[0]),
        bg_transparent: f.check_ref(transparent[1]),
        bold: f.check_ref(font[0]),
        italic: f.check_ref(font[1]),
        underline: f.check_ref(font[2]),
        font_name: f.field_ref(font_name),
        font_size: f.field_ref(font_size),
    });
    ctl.load_all(&mut st.borrow_mut());
    let has_langs = !names.is_empty();
    let fields: [&objc2_app_kit::NSControl; 3] = [&ctl.ext, &ctl.font_name, &ctl.font_size];
    for c in fields {
        c.setEnabled(has_langs);
    }

    // Choosing another language: keep the edits of the previous one.
    {
        let (ctl2, st2) = (Rc::clone(&ctl), Rc::clone(st));
        f.on_change(lang, move || {
            let Ok(mut s) = st2.try_borrow_mut() else { return };
            ctl2.commit_all(&mut s);
            s.cur = popup_index(&ctl2.lang).min(s.entries.len().saturating_sub(1));
            ctl2.load_all(&mut s);
        });
    }
    {
        let (ctl2, st2) = (Rc::clone(&ctl), Rc::clone(st));
        f.on_change(kw_list, move || {
            let Ok(mut s) = st2.try_borrow_mut() else { return };
            let (cur, kw) = (s.cur, s.kw);
            if let Some(e) = s.entries.get_mut(cur) {
                ctl2.commit_kw(&mut e.lang, kw);
            }
            s.kw = popup_index(&ctl2.kw_list).min(udl::SCE_USER_KWLIST_TOTAL - 1);
            let kw = s.kw;
            if let Some(e) = s.entries.get(cur) {
                ctl2.load_kw(&e.lang, kw);
            }
        });
    }
    {
        let (ctl2, st2) = (Rc::clone(&ctl), Rc::clone(st));
        f.on_change(style, move || {
            let Ok(mut s) = st2.try_borrow_mut() else { return };
            ctl2.commit_all(&mut s);
            s.style = popup_index(&ctl2.style).min(udl::SCE_USER_STYLE_TOTAL_STYLES - 1);
            ctl2.load_all(&mut s);
        });
    }
    (f, ctl)
}

// ---- tests -------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("udl_ui_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(v: &[LoadedUdl]) -> Vec<&str> {
        v.iter().map(|l| l.lang.name.as_str()).collect()
    }

    #[test]
    fn udl_detection_precedes_builtin_languages() {
        let langs = Langs::load();
        let mut py = UserLang::new_empty("My Python");
        py.set_ext_string("py");
        let udls = vec![py];
        // Built-in detection alone gives python...
        assert_eq!(detect_language(&langs, &[], Path::new("/x/a.py"), false), (Some("python".into()), None));
        // ...but a UDL claiming the extension wins (Buffer::setFileName).
        assert_eq!(detect_language(&langs, &udls, Path::new("/x/a.PY"), false), (Some("udf".into()), Some("My Python".into())));
        assert_eq!(detect_language(&langs, &udls, Path::new("/x/a.rs"), false), (Some("rust".into()), None));
        // Embedded markdown samples: light/dark variant by theme.
        let all: Vec<UserLang> = load_with_sources(None, None).into_iter().map(|l| l.lang).collect();
        assert_eq!(detect_udl(&all, Path::new("README.md"), false).as_deref(), Some("Markdown (preinstalled)"));
        assert_eq!(detect_udl(&all, Path::new("README.md"), true).as_deref(), Some("Markdown (preinstalled dark mode)"));
        assert_eq!(detect_udl(&all, Path::new("README"), false), None);
        // A whole file name listed as an "extension".
        let mut cfg = UserLang::new_empty("Cfg");
        cfg.set_ext_string("app.conf");
        assert_eq!(detect_udl(&[cfg], Path::new("/etc/app.conf"), false).as_deref(), Some("Cfg"));
    }

    #[test]
    fn udl_load_order_and_override() {
        let base = tmp_dir("order");
        let dir = base.join("userDefineLangs");
        std::fs::create_dir_all(&dir).unwrap();
        let single = base.join("userDefineLang.xml");
        let mut a = UserLang::new_empty("Alpha");
        a.set_ext_string("single");
        let mut md = UserLang::new_empty("Markdown (preinstalled)");
        md.set_ext_string("from-single");
        std::fs::write(&single, document_xml(&[a.clone(), md])).unwrap();
        let mut md2 = UserLang::new_empty("Markdown (preinstalled)");
        md2.set_ext_string("from-dir");
        let mut a2 = a.clone();
        a2.set_ext_string("dir");
        std::fs::write(dir.join("b.xml"), md2.to_xml()).unwrap();
        std::fs::write(dir.join("a.xml"), document_xml(&[UserLang::new_empty("Zeta"), a2])).unwrap();
        std::fs::write(dir.join("c.XML"), "broken").unwrap();

        let v = load_with_sources(Some(&single), Some(&dir));
        assert_eq!(names(&v), vec!["Markdown (preinstalled)", "Markdown (preinstalled dark mode)", "Alpha", "Zeta"]);
        assert_eq!(v[0].lang.extensions, vec!["from-dir"]);
        assert_eq!(v[0].source, UdlSource::File(dir.join("b.xml")));
        assert_eq!(v[1].source, UdlSource::Embedded);
        assert_eq!(v[2].lang.extensions, vec!["dir"]);
        assert_eq!(v[2].source, UdlSource::File(dir.join("a.xml")));
        // Same result every time.
        assert_eq!(names(&load_with_sources(Some(&single), Some(&dir))), names(&v));
        // Missing folder / file: only the embedded samples.
        assert_eq!(load_with_sources(Some(&base.join("nope.xml")), Some(&base.join("nope"))).len(), 2);
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn udl_edit_save_reload_round_trip() {
        let base = tmp_dir("save");
        let dir = base.join("userDefineLangs");
        std::fs::create_dir_all(&dir).unwrap();
        // A user file with two languages.
        let shared = dir.join("shared.xml");
        std::fs::write(&shared, document_xml(&[UserLang::new_empty("One"), UserLang::new_empty("Two")])).unwrap();
        let loaded = load_with_sources(None, Some(&dir));
        let mut entries: Vec<UdlEdit> = loaded.into_iter().map(UdlEdit::loaded).collect();
        let pos = |e: &[UdlEdit], n: &str| e.iter().position(|x| x.lang.name == n).unwrap();

        // Edit the built-in light markdown: keywords, a style, extensions.
        let i = pos(&entries, "Markdown (preinstalled)");
        entries[i].lang.set_keywords("Keywords8", "TODO FIXME");
        entries[i].lang.set_ext_string("md mkd");
        {
            let st = entries[i].lang.style_mut(udl::SCE_USER_STYLE_KEYWORD1 + 7).unwrap();
            st.fg = Some(0x123456);
            st.font_style = Some(udl::FONTSTYLE_BOLD | udl::FONTSTYLE_UNDERLINE);
        }
        let edited_md = entries[i].lang.clone();
        // Rename "One" (stays in shared.xml), remove "Two".
        let one = pos(&entries, "One");
        entries[one].lang.name = "Uno".into();
        entries[one].lang.case_ignored = true;
        let two = pos(&entries, "Two");
        let removed = vec![entries.remove(two)];
        // A new language.
        let mut nl = UserLang::new_empty("New/Lang");
        nl.start_at_theme(0x111111, 0x222222);
        nl.set_ext_string("nl");
        entries.push(UdlEdit { lang: nl.clone(), source: UdlSource::New, orig: None });

        let renames = renames_of(&entries);
        assert_eq!(renames, vec![("One".to_string(), "Uno".to_string())]);
        save_changes(&entries, &removed, &dir).unwrap();

        let back = load_with_sources(None, Some(&dir));
        let get = |n: &str| back.iter().find(|l| l.lang.name == n).unwrap_or_else(|| panic!("{n} missing"));
        // The edited sample overrides the embedded one, from its own file.
        let md = get("Markdown (preinstalled)");
        assert_eq!(md.lang, edited_md);
        assert!(matches!(&md.source, UdlSource::File(p) if p.parent() == Some(dir.as_path())));
        assert_eq!(get("Markdown (preinstalled dark mode)").source, UdlSource::Embedded);
        // Rename/remove happened inside shared.xml.
        assert_eq!(get("Uno").source, UdlSource::File(shared.clone()));
        assert!(get("Uno").lang.case_ignored);
        assert!(back.iter().all(|l| l.lang.name != "One" && l.lang.name != "Two"));
        let new = get("New/Lang");
        assert_eq!(new.lang.keyword_lists, nl.keyword_lists);
        assert_eq!(new.lang.extensions, vec!["nl"]);
        assert_eq!(new.lang.styles[3].fg, Some(0x111111));
        assert_eq!(new.source, UdlSource::File(dir.join("New_Lang.xml")));
        // Menu order is stable: embedded first, then user files.
        assert_eq!(back[0].lang.name, "Markdown (preinstalled)");

        // Saving again without changes writes nothing.
        let entries2: Vec<UdlEdit> = back.into_iter().map(UdlEdit::loaded).collect();
        assert!(save_changes(&entries2, &[], &dir).unwrap().is_empty());

        // Removing the last language of a file deletes the file.
        let mut entries3 = entries2.clone();
        let u = pos(&entries3, "Uno");
        let removed = vec![entries3.remove(u)];
        save_changes(&entries3, &removed, &dir).unwrap();
        assert!(!shared.exists());
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn udl_file_names() {
        assert_eq!(file_stem_for("Markdown (preinstalled)"), "Markdown (preinstalled)");
        assert_eq!(file_stem_for("a/b:c"), "a_b_c");
        assert_eq!(file_stem_for("../x"), "_x");
        assert_eq!(file_stem_for(""), "udl");
        let d = tmp_dir("names");
        std::fs::write(d.join("X.xml"), "").unwrap();
        assert_eq!(unique_path(&d, "X"), d.join("X (2).xml"));
        std::fs::remove_dir_all(&d).ok();
    }
}
