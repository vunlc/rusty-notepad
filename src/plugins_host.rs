//! The app side of the plugin interface (Notepad++'s PluginsManager +
//! NppBigSwitch's NPPM_* handling): loads the plugins, builds the Plugins
//! menu, answers plugin messages and delivers notifications.
//!
//! Plugins are never called while the application state is borrowed:
//! plugin commands run from `dispatch` before `with_app`, and notifications
//! raised inside App methods are queued and delivered right after.

use crate::app::{self, with_app, App};
use crate::cmd;
use crate::plugins::{self, nppm::*, PluginManager, Target};
use crate::sci::{SCNotification, Sci};
use crate::scintilla_consts::*;
use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSString};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static PLUGINS: RefCell<Option<PluginManager>> = const { RefCell::new(None) };
    /// Scintilla views by pane (0 = main, 1 = second); fixed for the app's life.
    static PANE_SCI: RefCell<Vec<Sci>> = const { RefCell::new(Vec::new()) };
    static QUEUE: RefCell<Vec<(u32, usize)>> = const { RefCell::new(Vec::new()) };
    static ITEMS: RefCell<HashMap<i32, Retained<NSMenuItem>>> = RefCell::new(HashMap::new());
}

fn with_plugins<R>(f: impl FnOnce(&PluginManager) -> R) -> Option<R> {
    PLUGINS.with(|p| p.try_borrow().ok().and_then(|p| p.as_ref().map(f)))
}

/// Load the plugins and install the message handler. `main`/`second` are
/// the two editor views.
pub fn init(main: &Sci, second: &Sci, plugins_dir: Option<std::path::PathBuf>) -> Vec<String> {
    PANE_SCI.with(|v| *v.borrow_mut() = vec![main.clone(), second.clone()]);
    plugins::set_shared_message_handler(Rc::new(handle_message));
    let (pm, errors) = match plugins_dir {
        Some(d) => PluginManager::load_dir(&d),
        None => PluginManager::load_default(),
    };
    PLUGINS.with(|p| *p.borrow_mut() = Some(pm));
    errors
}

pub fn names() -> Vec<String> {
    with_plugins(|p| p.plugins().iter().map(|x| x.name.clone()).collect()).unwrap_or_default()
}

pub fn count() -> usize {
    with_plugins(|p| p.plugins().len()).unwrap_or(0)
}

/// Plugins menu items (Notepad++ "Plugins" menu: one submenu per plugin).
pub fn build_menu(mtm: MainThreadMarker, menu: &NSMenu) {
    with_plugins(|pm| {
        for (pi, p) in pm.plugins().iter().enumerate() {
            let sub = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&p.name));
            for (ci, c) in p.commands.iter().enumerate() {
                if c.separator {
                    sub.addItem(&NSMenuItem::separatorItem(mtm));
                    continue;
                }
                let (key, mods) = c.shortcut.as_ref().map(shortcut_to_key).unwrap_or_default();
                let item = crate::menu::make_item(mtm, &c.name, cmd::PLUGIN_BASE + (pi * 100 + ci) as isize, &key, crate::menu::Mods(mods));
                if c.init_checked {
                    item.setState(1);
                }
                ITEMS.with(|m| m.borrow_mut().insert(c.cmd_id, item.clone()));
                sub.addItem(&item);
            }
            let it = NSMenuItem::new(mtm);
            it.setTitle(&NSString::from_str(&p.name));
            it.setSubmenu(Some(&sub));
            menu.addItem(&it);
        }
    });
}

/// Windows virtual-key shortcut → macOS key equivalent (Ctrl → ⌘, Alt → ⌥).
fn shortcut_to_key(s: &plugins::Shortcut) -> (String, u8) {
    use crate::menu::{CMD, OPT, SHIFT};
    let key = match s.key {
        b'A'..=b'Z' => ((s.key as char).to_ascii_lowercase()).to_string(),
        b'0'..=b'9' => (s.key as char).to_string(),
        0x70..=0x7B => char::from_u32(0xF704 + (s.key - 0x70) as u32).map(|c| c.to_string()).unwrap_or_default(),
        0x0D => "\r".into(),
        0x09 => "\t".into(),
        0x20 => " ".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xDB => "[".into(),
        0xDD => "]".into(),
        _ => String::new(),
    };
    if key.is_empty() {
        return (key, 0);
    }
    let mut m = 0;
    if s.ctrl {
        m |= CMD;
    }
    if s.alt {
        m |= OPT;
    }
    if s.shift {
        m |= SHIFT;
    }
    (key, m)
}

/// Run a Plugins menu command (called outside `with_app`).
pub fn run(id: isize) {
    let n = (id - cmd::PLUGIN_BASE) as usize;
    with_plugins(|pm| pm.run_command(n / 100, n % 100));
    flush();
}

/// Queue a notification; delivered by `flush` after the app is released.
pub fn notify(code: u32, buffer_id: usize) {
    QUEUE.with(|q| q.borrow_mut().push((code, buffer_id)));
}

/// Deliver queued notifications (called after every `with_app`).
pub fn flush() {
    for _ in 0..8 {
        let q: Vec<(u32, usize)> = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        if q.is_empty() {
            break;
        }
        for (code, id) in q {
            with_plugins(|pm| pm.notify(code, id));
        }
    }
}

/// Scintilla notifications from the editor views go to every plugin.
pub fn forward_sci(which: u8, n: &SCNotification) {
    let target = match which {
        0 => Target::SciMain,
        2 => Target::SciSecond,
        _ => return,
    };
    with_plugins(|pm| pm.forward_sci_notification_from(target, n));
}

pub fn shutdown(_app: &mut App) {
    notify(NPPN_BEFORESHUTDOWN, 0);
    notify(NPPN_SHUTDOWN, 0);
}

pub fn plugins_dir() -> std::path::PathBuf {
    with_plugins(|pm| pm.plugins_dir().to_path_buf()).or_else(plugins::default_plugins_dir).unwrap_or_default()
}

fn handle_message(target: Target, msg: u32, w: usize, l: isize) -> isize {
    match target {
        Target::SciMain | Target::SciSecond => {
            let i = if target == Target::SciMain { 0 } else { 1 };
            PANE_SCI.with(|v| v.borrow().get(i).map(|s| s.send(msg as i64, w, l))).unwrap_or(0)
        }
        Target::Npp => {
            if let Some(Some(r)) = with_plugins(|pm| pm.handle_manager_message(msg, w, l)) {
                return r;
            }
            if msg == NPPM_SETMENUITEMCHECK {
                ITEMS.with(|m| {
                    if let Some(it) = m.borrow().get(&(w as i32)) {
                        it.setState(if l != 0 { 1 } else { 0 });
                    }
                });
                return 1;
            }
            if msg == RNPPM_MESSAGEBOX {
                return message_box(l);
            }
            with_app(|a| a.npp_message(msg, w, l)).unwrap_or(0)
        }
    }
}

fn message_box(l: isize) -> isize {
    let Some((text, caption, kind)) = (unsafe { plugins::read_message_box(l) }) else { return 0 };
    let Some(mtm) = MainThreadMarker::new() else { return 0 };
    // MB_OK 0, MB_OKCANCEL 1, MB_YESNOCANCEL 3, MB_YESNO 4
    let (buttons, results): (&[&str], &[u32]) = match kind & 0xF {
        1 => (&["OK", "Cancel"], &[IDOK, IDCANCEL]),
        3 => (&["Yes", "No", "Cancel"], &[IDYES, IDNO, IDCANCEL]),
        4 => (&["Yes", "No"], &[IDYES, IDNO]),
        _ => (&["OK"], &[IDOK]),
    };
    let r = crate::dialogs::alert(mtm, &caption, &text, buttons, false);
    results.get(r).copied().unwrap_or(IDOK) as isize
}

/// Notepad++ LangType of a language (index in `_langNameInfoArray`).
pub fn lang_type(name: &str) -> i32 {
    crate::lang_table::LANGS.iter().position(|l| l.name == name).map(|i| i as i32).unwrap_or(0)
}

impl App {
    /// The current buffer id (the Scintilla document, shared by clones like
    /// Notepad++'s Buffer).
    pub fn buffer_id(&self) -> usize {
        self.docs.get(self.cur).map(|d| d.sci_doc as usize).unwrap_or(0)
    }

    fn pane_docs(&self, pane: u8) -> &Vec<crate::app::Doc> {
        if pane == self.active_pane {
            &self.docs
        } else {
            &self.other.docs
        }
    }

    fn find_buffer(&self, id: usize) -> Option<(u8, usize)> {
        for pane in [0u8, 1] {
            if let Some(i) = self.pane_docs(pane).iter().position(|d| d.sci_doc as usize == id) {
                return Some((pane, i));
            }
        }
        None
    }

    fn doc_by_buffer(&self, id: usize) -> Option<&crate::app::Doc> {
        self.find_buffer(id).map(|(p, i)| &self.pane_docs(p)[i])
    }

    /// Make the document with this buffer id current (activating its view).
    fn activate_buffer(&mut self, id: usize) -> bool {
        match self.find_buffer(id) {
            Some((p, i)) => {
                self.activate_pane(p);
                self.switch_to(i);
                true
            }
            None => false,
        }
    }

    /// NPPM_* messages (NppBigSwitch.cpp).
    pub fn npp_message(&mut self, msg: u32, w: usize, l: isize) -> isize {
        let put_int = |l: isize, v: i32| {
            if l != 0 {
                unsafe { *(l as *mut i32) = v };
            }
        };
        let cur_path = self.docs.get(self.cur).map(|d| d.full_name()).unwrap_or_default();
        let path = self.docs.get(self.cur).and_then(|d| d.path.clone());
        match msg {
            NPPM_GETCURRENTSCINTILLA => {
                put_int(l, self.active_pane as i32);
                1
            }
            NPPM_GETCURRENTVIEW => self.active_pane as isize,
            NPPM_GETCURRENTLANGTYPE => {
                put_int(l, lang_type(&self.docs[self.cur].lang));
                1
            }
            NPPM_SETCURRENTLANGTYPE => {
                if let Some(li) = crate::lang_table::LANGS.get(l as usize) {
                    self.set_language(li.name);
                }
                1
            }
            NPPM_GETNBOPENFILES => match l as u32 {
                PRIMARY_VIEW => self.pane_docs(0).len() as isize,
                SECOND_VIEW => self.pane_docs(1).len() as isize,
                _ => (self.docs.len() + self.other.docs.len()) as isize,
            },
            NPPM_GETCURRENTDOCINDEX => {
                let pane = l as u8;
                if pane == self.active_pane {
                    self.cur as isize
                } else if self.other.docs.is_empty() {
                    -1
                } else {
                    self.other.cur as isize
                }
            }
            NPPM_SETSTATUSBAR => {
                if let Some(t) = unsafe { plugins::read_c_string(l) } {
                    self.set_status_message(&t);
                }
                1
            }
            NPPM_ACTIVATEDOC => {
                self.activate_pane(w as u8);
                if (l as usize) < self.docs.len() {
                    self.switch_to(l as usize);
                }
                1
            }
            NPPM_RELOADFILE | NPPM_SWITCHTOFILE | NPPM_DOOPEN => {
                let Some(p) = (unsafe { plugins::read_c_string(l) }) else { return 0 };
                let p = std::path::PathBuf::from(p);
                if msg == NPPM_DOOPEN {
                    return self.open_file(&p).is_ok() as isize;
                }
                let found = self.find_doc_by_path(&p);
                match found {
                    Some(i) => {
                        self.switch_to(i);
                        if msg == NPPM_RELOADFILE {
                            self.reload_current(w != 0, None);
                        }
                        1
                    }
                    None => 0,
                }
            }
            NPPM_SAVECURRENTFILE => self.save_doc(self.cur) as isize,
            NPPM_SAVEALLFILES => {
                self.save_all();
                1
            }
            NPPM_SAVECURRENTFILEAS | NPPM_SAVEFILE => {
                let Some(p) = (unsafe { plugins::read_c_string(l) }) else { return 0 };
                let p = std::path::PathBuf::from(p);
                let ok = self.write_doc(self.cur, &p).is_ok();
                if ok && msg == NPPM_SAVECURRENTFILEAS && w == 0 {
                    self.docs[self.cur].path = Some(p);
                    self.sci.call(SCI_SETSAVEPOINT);
                    self.refresh_chrome();
                }
                ok as isize
            }
            NPPM_GETWINDOWSVERSION => 0,
            NPPM_MAKECURRENTBUFFERDIRTY => {
                self.docs[self.cur].force_dirty = true;
                self.refresh_chrome();
                1
            }
            NPPM_MENUCOMMAND => {
                let ours = crate::localization::CMD_TO_NPP.iter().find(|(_, n)| *n as isize == l).map(|(o, _)| *o);
                if let Some(id) = ours {
                    self.run_command(id);
                }
                1
            }
            NPPM_GETNPPVERSION => ((8 << 16) | 991) as isize,
            NPPM_GETPOSFROMBUFFERID => match self.find_buffer(w) {
                Some((p, i)) => (((p as isize) << 30) | i as isize),
                None => -1,
            },
            NPPM_GETFULLPATHFROMBUFFERID => match self.doc_by_buffer(w).map(|d| d.full_name()) {
                Some(n) => unsafe { plugins::answer_string_len(&n, plugins::UNSIZED_BUFFER_CAP, l) },
                None => -1,
            },
            NPPM_GETBUFFERIDFROMPOS => self.pane_docs(l as u8).get(w).map(|d| d.sci_doc as isize).unwrap_or(0),
            NPPM_GETCURRENTBUFFERID => self.buffer_id() as isize,
            NPPM_RELOADBUFFERID => {
                if self.activate_buffer(w) {
                    self.reload_current(l != 0, None);
                    1
                } else {
                    0
                }
            }
            NPPM_GETBUFFERLANGTYPE => self.doc_by_buffer(w).map(|d| lang_type(&d.lang) as isize).unwrap_or(-1),
            NPPM_SETBUFFERLANGTYPE => {
                if let Some(li) = crate::lang_table::LANGS.get(l as usize) {
                    if self.activate_buffer(w) {
                        self.set_language(li.name);
                        return 1;
                    }
                }
                0
            }
            NPPM_GETBUFFERENCODING => self.doc_by_buffer(w).map(|d| uni_mode(d.encoding)).unwrap_or(-1),
            NPPM_GETBUFFERFORMAT => self
                .doc_by_buffer(w)
                .map(|d| match d.eol {
                    crate::encoding::Eol::CrLf => 0,
                    crate::encoding::Eol::Cr => 1,
                    crate::encoding::Eol::Lf => 2,
                })
                .unwrap_or(-1),
            NPPM_SETBUFFERFORMAT => {
                if self.activate_buffer(w) {
                    let id = match l {
                        0 => cmd::EDIT_EOL_CRLF,
                        1 => cmd::EDIT_EOL_CR,
                        _ => cmd::EDIT_EOL_LF,
                    };
                    self.run_command(id);
                    1
                } else {
                    0
                }
            }
            NPPM_GETLANGUAGENAME | NPPM_GETLANGUAGEDESC => {
                let Some(li) = crate::lang_table::LANGS.get(w) else { return 0 };
                let s = if msg == NPPM_GETLANGUAGENAME { li.short } else { li.long };
                unsafe { plugins::answer_string_len(s, plugins::UNSIZED_BUFFER_CAP, l) }
            }
            NPPM_GETEDITORDEFAULTFOREGROUNDCOLOR | NPPM_GETEDITORDEFAULTBACKGROUNDCOLOR => {
                let st = if msg == NPPM_GETEDITORDEFAULTFOREGROUNDCOLOR { SCI_STYLEGETFORE } else { SCI_STYLEGETBACK };
                self.sci.send(st, STYLE_DEFAULT as usize, 0)
            }
            NPPM_ISAUTOINDENTON => self.settings.auto_indent as isize,
            NPPM_GETCURRENTMACROSTATUS => {
                let (rec, has) = app::MACRO.with(|m| {
                    let m = m.borrow();
                    (m.recording, !m.steps.is_empty())
                });
                if rec {
                    1
                } else if has {
                    2
                } else {
                    0
                }
            }
            NPPM_ISDARKMODEENABLED => self.theme.is_dark() as isize,
            NPPM_GETNPPSETTINGSDIRPATH => unsafe { plugins::answer_string_len(&crate::config::config_dir().to_string_lossy(), w, l) },
            NPPM_GETFULLCURRENTPATH => unsafe { plugins::answer_string_bool(&cur_path, w, l) },
            NPPM_GETCURRENTDIRECTORY => {
                let d = path.as_ref().and_then(|p| p.parent()).map(|p| p.display().to_string()).unwrap_or_default();
                unsafe { plugins::answer_string_bool(&d, w, l) }
            }
            NPPM_GETFILENAME => {
                let n = self.docs[self.cur].display_name();
                unsafe { plugins::answer_string_bool(&n, w, l) }
            }
            NPPM_GETNAMEPART | NPPM_GETEXTPART => {
                let n = self.docs[self.cur].display_name();
                let (stem, ext) = match n.rfind('.') {
                    Some(i) if i > 0 => (n[..i].to_string(), n[i..].to_string()),
                    _ => (n.clone(), String::new()),
                };
                let s = if msg == NPPM_GETNAMEPART { stem } else { ext };
                unsafe { plugins::answer_string_bool(&s, w, l) }
            }
            NPPM_GETCURRENTWORD => {
                let s = self.selection_or_word();
                unsafe { plugins::answer_string_bool(&s, w, l) }
            }
            NPPM_GETFILENAMEATCURSOR => {
                let s = self.filename_at_cursor();
                unsafe { plugins::answer_string_bool(&s, w, l) }
            }
            NPPM_GETCURRENTLINESTR => {
                let line = self.sci.line_from_pos(self.sci.current_pos());
                let s = self.sci.line_text(line);
                unsafe { plugins::answer_string_bool(s.trim_end_matches(['\r', '\n']), w, l) }
            }
            NPPM_GETNPPDIRECTORY | NPPM_GETNPPFULLFILEPATH => {
                let exe = std::env::current_exe().unwrap_or_default();
                let s = if msg == NPPM_GETNPPDIRECTORY { exe.parent().map(|p| p.display().to_string()).unwrap_or_default() } else { exe.display().to_string() };
                unsafe { plugins::answer_string_bool(&s, w, l) }
            }
            NPPM_GETCURRENTLINE => self.sci.line_from_pos(self.sci.current_pos()) as isize,
            NPPM_GETCURRENTCOLUMN => self.sci.send(SCI_GETCOLUMN, self.sci.current_pos(), 0),
            _ => 0,
        }
    }

    /// Notepad++ notifications raised from App code.
    pub(crate) fn plugin_notify(&self, code: u32) {
        notify(code, self.buffer_id());
    }
}

/// Notepad++ UniMode of an encoding.
fn uni_mode(e: crate::encoding::TextEncoding) -> isize {
    use crate::encoding::TextEncoding::*;
    match e {
        Legacy(_) => 0,
        Utf8Bom => 1,
        Utf16BeBom => 2,
        Utf16LeBom => 3,
        Utf8 => 4,
    }
}
