//! End-to-end self test, run with `rusty-notepad --selftest <dir>`.
//!
//! Drives the real application (Scintilla view, documents, commands) without
//! user interaction and reports every check on stderr. Exits with status 0
//! when everything passed.

use crate::app::{App, MacroStep, MACRO, MARK_BOOKMARK};
use crate::cmd::*;
use crate::encoding::{Eol, TextEncoding};
use crate::scintilla_consts::*;
use std::path::{Path, PathBuf};

struct T {
    failures: Vec<String>,
    passed: usize,
}

impl T {
    fn check(&mut self, name: &str, ok: bool, detail: impl FnOnce() -> String) {
        if ok {
            self.passed += 1;
            eprintln!("  ok   {name}");
        } else {
            let d = detail();
            eprintln!("  FAIL {name}: {d}");
            self.failures.push(format!("{name}: {d}"));
        }
    }
}

fn set_doc_text(app: &mut App, text: &str) {
    app.sci.set_text(text);
}

pub fn run(app: &mut App, dir: &Path) -> i32 {
    let mut t = T { failures: vec![], passed: 0 };
    let _ = std::fs::create_dir_all(dir);
    eprintln!("Rusty Notepad self test in {}", dir.display());

    // --- editor scroll views -----------------------------------------------
    // Rubber-band overscroll is off: with it, Scintilla's line snapping during
    // an elastic snap-back aborts in AppKit (see Sci::new).
    let elasticity = |v: &objc2_app_kit::NSView| -> (isize, isize) {
        use objc2::msg_send;
        use objc2::runtime::AnyObject;
        let sv: *mut AnyObject = unsafe { msg_send![v, scrollView] };
        if sv.is_null() {
            return (-1, -1);
        }
        unsafe { (msg_send![sv, verticalScrollElasticity], msg_send![sv, horizontalScrollElasticity]) }
    };
    let (main_v, main_h) = elasticity(&app.sci.view);
    let (other_v, other_h) = elasticity(&app.other.sci.view);
    t.check("editor scroll views don't rubber-band", [main_v, main_h, other_v, other_h] == [1; 4], || {
        format!("main {main_v}/{main_h}, other {other_v}/{other_h} (1 = NSScrollElasticityNone)")
    });

    // --- line operations -------------------------------------------------
    app.new_doc();
    set_doc_text(app, "pear\napple\nfig\napple\n");
    app.sci.set_sel(0, 0);
    app.run_command(EDIT_SORT_LEX_ASC);
    t.check("sort lines ascending", app.sci.text() == "apple\napple\nfig\npear\n", || format!("{:?}", app.sci.text()));
    app.run_command(EDIT_REMOVE_DUP);
    t.check("remove duplicate lines", app.sci.text() == "apple\nfig\npear\n", || format!("{:?}", app.sci.text()));
    app.run_command(EDIT_SORT_REVERSE);
    t.check("reverse line order", app.sci.text() == "pear\nfig\napple\n", || format!("{:?}", app.sci.text()));
    set_doc_text(app, "a  \n\tb\t\n");
    app.sci.set_sel(0, 0);
    app.run_command(EDIT_TRIM_TRAILING);
    t.check("trim trailing space", app.sci.text() == "a\n\tb\n", || format!("{:?}", app.sci.text()));
    app.run_command(EDIT_TAB_TO_SPACE);
    t.check("tab to space", app.sci.text() == "a\n    b\n", || format!("{:?}", app.sci.text()));
    app.sci.set_sel(0, app.sci.length());
    app.run_command(EDIT_UPPER);
    t.check("uppercase selection", app.sci.text() == "A\n    B\n", || format!("{:?}", app.sci.text()));
    app.sci.goto_pos(0);
    app.run_command(EDIT_DUP_LINE);
    t.check("duplicate line", app.sci.text().starts_with("A\nA\n"), || format!("{:?}", app.sci.text()));
    app.run_command(EDIT_EOL_CRLF);
    t.check("EOL conversion to CRLF", app.sci.text().contains("\r\n") && app.current_doc().eol == Eol::CrLf, || format!("{:?}", app.sci.text()));
    app.run_command(EDIT_EOL_LF);

    // --- find / replace --------------------------------------------------
    set_doc_text(app, "one two three two one\n");
    app.sci.goto_pos(0);
    app.set_find_pattern("two");
    let found = app.find_next(true);
    t.check("find next", found && app.sci.selection() == (4, 7), || format!("{:?}", app.sci.selection()));
    app.find_next(true);
    t.check("find next again", app.sci.selection() == (14, 17), || format!("{:?}", app.sci.selection()));
    app.find_next(true);
    t.check("find wraps around", app.sci.selection() == (4, 7), || format!("{:?}", app.sci.selection()));
    app.find_next(false);
    t.check("find previous wraps", app.sci.selection() == (14, 17), || format!("{:?}", app.sci.selection()));
    crate::config::Settings::push_history(&mut app.settings.replace_history, "2");
    app.sci.set_sel(0, 0);
    let n = app.replace_all_current(false);
    t.check("replace all", n == 2 && app.sci.text() == "one 2 three 2 one\n", || format!("{n} {:?}", app.sci.text()));
    app.sci.call(SCI_UNDO);
    t.check("replace all is one undo step", app.sci.text() == "one two three two one\n", || format!("{:?}", app.sci.text()));
    // Regex with groups.
    app.settings.search.mode = crate::search::SearchMode::Regex;
    app.set_find_pattern(r"(\w+) (\w+)");
    crate::config::Settings::push_history(&mut app.settings.replace_history, "$2 $1");
    let n = app.replace_all_current(false);
    t.check("regex replace with groups", n == 2 && app.sci.text() == "two one two three one\n", || format!("{n} {:?}", app.sci.text()));
    app.settings.search.mode = crate::search::SearchMode::Normal;
    app.set_find_pattern("one");
    app.find_all(false);
    let results = app.results.text();
    t.check(
        "find all → results panel",
        results.contains("Search \"one\" (2 hits in 1 file of 1 searched)") && results.contains("\tLine 1: "),
        || format!("{results:?}"),
    );
    app.goto_result_line(2);
    t.check("double-click result selects hit", app.sci.selected_text() == "one", || format!("{:?}", app.sci.selection()));
    app.mark_all();
    app.sci.send(SCI_SETINDICATORCURRENT, crate::app::INDIC_FOUND, 0);
    let marked = app.sci.send(SCI_INDICATORVALUEAT, crate::app::INDIC_FOUND, 4);
    t.check("mark all sets indicator", marked != 0, || "no indicator at 4".into());

    // --- bookmarks -------------------------------------------------------
    set_doc_text(app, "l0\nl1\nl2\nl3\n");
    app.toggle_bookmark(1);
    app.toggle_bookmark(3);
    app.sci.goto_pos(0);
    app.run_command(SEARCH_BOOKMARK_NEXT);
    t.check("next bookmark", app.sci.line_from_pos(app.sci.current_pos()) == 1, || format!("line {}", app.sci.line_from_pos(app.sci.current_pos())));
    app.run_command(SEARCH_BOOKMARK_REMOVE);
    t.check("remove bookmarked lines", app.sci.text() == "l0\nl2\n", || format!("{:?}", app.sci.text()));
    t.check("bookmarks gone", app.sci.send(SCI_MARKERNEXT, 0, 1 << MARK_BOOKMARK) < 0, || "marker left".into());

    // --- files, encodings, languages ------------------------------------
    let latin = dir.join("latin1.txt");
    std::fs::write(&latin, b"caf\xE9 cr\xE8me br\xFBl\xE9e\r\nna\xEFve\r\n").unwrap();
    match app.open_file(&latin) {
        Ok(_) => {
            t.check("legacy encoding decoded", app.sci.text() == "café crème brûlée\r\nnaïve\r\n", || format!("{:?}", app.sci.text()));
            t.check("legacy encoding detected", matches!(app.current_doc().encoding, TextEncoding::Legacy(_)), || app.current_doc().encoding.display_name());
            t.check("CRLF detected", app.current_doc().eol == Eol::CrLf, || format!("{:?}", app.current_doc().eol));
            app.run_command(ENC_CONV_UTF16LE);
            t.check("convert marks dirty", app.is_dirty(app.cur), || "not dirty".into());
            let ok = app.save_doc(app.cur);
            let bytes = std::fs::read(&latin).unwrap_or_default();
            let expect: Vec<u8> = [0xFFu8, 0xFE].into_iter().chain("café crème brûlée\r\nnaïve\r\n".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
            t.check("saved as UTF-16 LE BOM", ok && bytes == expect, || format!("{} bytes", bytes.len()));
            t.check("clean after save", !app.is_dirty(app.cur), || "still dirty".into());
            app.run_command(FILE_CLOSE);
        }
        Err(e) => t.check("open latin1 file", false, || e),
    }

    let py = dir.join("script.py");
    std::fs::write(&py, "def main():\n    return 1\n").unwrap();
    match app.open_file(&py) {
        Ok(_) => {
            t.check("python detected", app.current_doc().lang == "python", || app.current_doc().lang.clone());
            app.sci.send(SCI_COLOURISE, 0, -1);
            let style = app.sci.send(SCI_GETSTYLEAT, 0, 0);
            t.check("keyword styled by lexer", style == SCE_P_WORD as isize, || format!("style {style}"));
            let fold = app.sci.send(SCI_GETFOLDLEVEL, 0, 0);
            t.check("fold header on def", fold & SC_FOLDLEVELHEADERFLAG as isize != 0, || format!("{fold:#x}"));
            app.sci.set_sel(0, 0);
            app.run_command(EDIT_TOGGLE_COMMENT);
            t.check("toggle comment", app.sci.text().starts_with("# def main():"), || format!("{:?}", app.sci.text()));
            app.run_command(EDIT_TOGGLE_COMMENT);
            t.check("toggle uncomment", app.sci.text().starts_with("def main():"), || format!("{:?}", app.sci.text()));
            // Auto-indent after ':'
            let end = app.sci.line_end(0);
            app.sci.goto_pos(end);
            app.sci.replace_sel("\n");
            app.handle_char_added_for_test('\n' as i32);
            let ind = app.sci.send(SCI_GETLINEINDENTATION, 1, 0);
            t.check("auto-indent after ':'", ind == app.settings.tab_width as isize, || format!("{ind} {:?}", app.sci.line_text(1)));
            app.sci.call(SCI_UNDO);
        }
        Err(e) => t.check("open python file", false, || e),
    }

    // --- user defined languages ------------------------------------------
    udl_checks(app, &mut t, dir);

    // --- folding in a Markdown (UDL) document -------------------------------
    markdown_fold_checks(app, &mut t, dir);

    // --- Markdown Preview -------------------------------------------------
    markdown_preview_checks(app, &mut t, dir);

    // --- Tools ▸ JSON / YAML -----------------------------------------------
    json_yaml_checks(app, &mut t);
    xml_checks(app, &mut t);

    // --- large files ---------------------------------------------------------
    large_file_checks(app, &mut t, dir);

    // --- hex editor ------------------------------------------------------------
    hex_checks(app, &mut t, dir);

    // --- tabs keep their own text and state ------------------------------
    let a = dir.join("a.txt");
    let b = dir.join("b.txt");
    std::fs::write(&a, "AAA").unwrap();
    std::fs::write(&b, "BBB").unwrap();
    let ia = app.open_file(&a).unwrap_or(0);
    let ib = app.open_file(&b).unwrap_or(0);
    app.switch_to(ia);
    t.check("tab a text", app.sci.text() == "AAA", || app.sci.text());
    app.sci.goto_pos(3);
    app.sci.replace_sel("!");
    app.switch_to(ib);
    t.check("tab b text", app.sci.text() == "BBB", || app.sci.text());
    t.check("a is dirty, b clean", app.is_dirty(ia) && !app.is_dirty(ib), || format!("{} {}", app.is_dirty(ia), app.is_dirty(ib)));
    app.switch_to(ia);
    t.check("caret restored", app.sci.current_pos() == 4, || app.sci.current_pos().to_string());

    // --- macro -----------------------------------------------------------
    let idx = app.new_doc();
    let _ = idx;
    app.run_command(MACRO_START);
    app.sci.replace_sel("ab");
    app.run_command(MACRO_STOP);
    let steps = MACRO.with(|m| m.borrow().steps.len());
    t.check("macro recorded", steps > 0, || "no steps".into());
    app.run_command(MACRO_PLAY);
    t.check("macro playback", app.sci.text() == "abab", || format!("{:?} {:?}", app.sci.text(), MACRO.with(|m| m.borrow().steps.clone())));
    let _ = MacroStep::Cmd(0);

    // --- session snapshot -----------------------------------------------
    set_doc_text(app, "unsaved work");
    let session = app.build_session(true);
    let has_backup = session.files.iter().any(|f| f.path.is_none() && f.backup.as_ref().map(|b| std::fs::read_to_string(b).ok() == Some("unsaved work".into())).unwrap_or(false));
    t.check("session snapshot of untitled doc", has_backup, || format!("{session:?}"));
    let dirty_a = session.files.iter().any(|f| f.path.as_deref() == Some(&*a.to_string_lossy()) && f.backup.is_some());
    t.check("session snapshot of modified file", dirty_a, || format!("{session:?}"));
    // Close everything and restore.
    while app.docs.len() > 1 {
        app.close_doc_silently(0);
    }
    // An imported session must not read snapshot files or bind documents to
    // paths that don't exist.
    let mut evil = session.clone();
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    evil.files = vec![crate::config::SessionFile {
        path: Some(dir.join("nonexistent/target.txt").to_string_lossy().to_string()),
        backup: Some(secret.to_string_lossy().to_string()),
        ..Default::default()
    }];
    let before = app.docs.len();
    app.restore_session(&evil, false);
    let leaked = (0..app.docs.len()).any(|i| {
        app.switch_to(i);
        app.sci.text() == "secret"
    });
    t.check("imported session cannot read arbitrary files", !leaked && app.docs.len() == before, || format!("{} docs", app.docs.len()));
    // Even the trusted session ignores snapshots outside the backup folder.
    let mut outside = session.clone();
    outside.files = vec![crate::config::SessionFile { backup: Some(secret.to_string_lossy().to_string()), untitled_name: Some("x".into()), ..Default::default() }];
    app.restore_session(&outside, true);
    let leaked = (0..app.docs.len()).any(|i| {
        app.switch_to(i);
        app.sci.text() == "secret"
    });
    t.check("snapshot paths outside backup folder rejected", !leaked, || "read outside backup dir".into());
    app.restore_session(&session, true);
    let restored = (0..app.docs.len()).any(|i| {
        app.switch_to(i);
        app.sci.text() == "unsaved work"
    });
    t.check("session restore brings back unsaved text", restored, || format!("{} docs", app.docs.len()));
    if let Some(i) = app.find_doc_by_path(&a) {
        app.switch_to(i);
        t.check("restored modified file content", app.sci.text() == "AAA!" && app.is_dirty(i), || app.sci.text());
    }

    // --- remaining Notepad++ features ---------------------------------
    app.new_doc();
    set_doc_text(app, "ccc\na\nbb\n");
    app.sci.set_sel(0, 0);
    app.run_command(EDIT_SORT_LEN_ASC);
    t.check("sort lines by length", app.sci.text() == "a\nbb\nccc\n", || format!("{:?}", app.sci.text()));
    t.check("MD5 digest", crate::extras::hash_hex(0, b"abc") == "900150983cd24fb0d6963f7d28e17f72", || crate::extras::hash_hex(0, b"abc"));
    t.check(
        "SHA-256 digest",
        crate::extras::hash_hex(2, b"abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        || crate::extras::hash_hex(2, b"abc"),
    );
    set_doc_text(app, "foo bar Foo baz foo\n");
    app.sci.set_sel(0, 3);
    app.run_command(EDIT_MULTISEL_ALL_BASE + 1);
    let n = app.sci.call(SCI_GETSELECTIONS);
    t.check("multi-select all (match case)", n == 2, || format!("{n} selections"));
    app.sci.call(SCI_CLEARSELECTIONS);
    set_doc_text(app, "l0\nl1\nl2\nl3\n");
    app.sci.set_sel(app.sci.line_start(1), app.sci.line_end(2));
    app.run_command(VIEW_HIDE_LINES);
    let hidden = app.sci.send(SCI_GETLINEVISIBLE, 1, 0) == 0 && app.sci.send(SCI_GETLINEVISIBLE, 2, 0) == 0;
    t.check("hide lines", hidden, || "lines still visible".into());
    let shown = app.show_hidden_after(0) && app.sci.send(SCI_GETLINEVISIBLE, 1, 0) != 0;
    t.check("click marker shows hidden lines", shown, || "still hidden".into());
    set_doc_text(app, "alpha beta alpha\n");
    app.show_incremental_search();
    if let Some(b) = &app.incsearch {
        b.field.setStringValue(&objc2_foundation::NSString::from_str("alpha"));
    }
    app.sci.set_sel(0, 0);
    app.incremental_search(true, false);
    let first = app.sci.selection();
    app.incremental_search(true, true);
    let second = app.sci.selection();
    t.check("incremental search", first == (0, 5) && second == (11, 16), || format!("{first:?} {second:?}"));
    app.hide_incremental_search();

    // Function List
    set_doc_text(app, "def foo():\n    pass\n\nclass Bar:\n    def baz(self):\n        pass\n");
    app.set_language("python");
    let names: Vec<String> = app.function_entries().unwrap_or_default().into_iter().map(|e| e.0).collect();
    t.check("function list parses python", names.iter().any(|n| n.starts_with("foo")) && names.iter().any(|n| n.starts_with("baz")), || format!("{names:?}"));
    app.run_command(VIEW_PANEL_BASE);
    t.check("function list panel opens", app.panel_open(crate::panels::PANEL_IDS[0]), || "not open".into());
    app.run_command(VIEW_PANEL_BASE);
    t.check("function list panel closes", !app.panel_open(crate::panels::PANEL_IDS[0]), || "still open".into());

    // Split view: clone to the other view, edit, close.
    set_doc_text(app, "shared text");
    let before = app.docs.len();
    app.run_command(VIEW_CLONE_OTHER);
    t.check("clone to other view", app.is_split() && app.docs.len() == 1 && app.other.docs.len() == before, || {
        format!("split {} docs {} other {}", app.is_split(), app.docs.len(), app.other.docs.len())
    });
    app.sci.goto_pos(app.sci.length());
    app.sci.send_str(SCI_REPLACESEL, 0, "!");
    t.check("clones share the document", app.other.sci.text() == "shared text!" || app.with_other_pane(|a| a.sci.text()).as_deref() == Some("shared text!"), || {
        app.other.sci.text()
    });
    app.run_command(VIEW_FOCUS_OTHER);
    t.check("focus other view", app.docs.len() == before, || format!("{} docs", app.docs.len()));
    app.run_command(VIEW_FOCUS_OTHER);
    let cur = app.cur;
    app.close_doc_silently(cur);
    t.check("closing the last clone unsplits", !app.is_split(), || "still split".into());

    // Pin keeps tabs at the front; Window ▸ Sort By keeps pinned first.
    app.new_doc();
    let last = app.docs.len() - 1;
    app.switch_to(last);
    let pinned_id = app.docs[last].id;
    app.run_command(VIEW_TAB_PIN);
    t.check("pinned tab moves to front", app.docs[0].id == pinned_id && app.docs[0].pinned, || format!("cur {}", app.cur));
    app.run_command(WINDOW_SORT_BASE + 1);
    t.check("sort tabs keeps pinned first", app.docs[0].id == pinned_id, || "pinned moved".into());
    app.run_command(VIEW_TAB_PIN);

    // --- themes ----------------------------------------------------------
    let theme_idx = crate::styles::theme_names().iter().position(|n| *n == "Monokai").unwrap_or(0);
    app.run_command(THEME_BASE + 1 + theme_idx as isize);
    let bg = app.sci.send(SCI_STYLEGETBACK, STYLE_DEFAULT as usize, 0);
    t.check("theme applied (dark background)", app.theme.is_dark() && bg != 0xFFFFFF, || format!("{bg:#x}"));
    app.run_command(THEME_BASE);

    // --- shortcut mapper overrides --------------------------------------
    fn find_tag(menu: &objc2_app_kit::NSMenu, tag: isize) -> Option<objc2::rc::Retained<objc2_app_kit::NSMenuItem>> {
        (0..menu.numberOfItems()).filter_map(|i| menu.itemAtIndex(i)).find_map(|it| match it.submenu() {
            Some(sub) => find_tag(&sub, tag),
            None if it.tag() == tag => Some(it),
            None => None,
        })
    }
    let key_of = |app: &App| {
        find_tag(&app.menus.bar, FILE_NEW).map(|it| (it.keyEquivalent().to_string(), crate::shortcuts::mods_from_flags(it.keyEquivalentModifierMask())))
    };
    let before = key_of(app);
    app.settings.shortcuts.insert(FILE_NEW, "Ctrl+Alt+F9".into());
    app.apply_shortcuts();
    let after = key_of(app);
    t.check("shortcut override applied to menu", after == Some(("\u{F70C}".into(), crate::menu::CTRL | crate::menu::OPT)), || format!("{after:?}"));
    app.settings.shortcuts.insert(FILE_NEW, String::new());
    app.apply_shortcuts();
    let removed = key_of(app);
    t.check("shortcut removed", removed.as_ref().is_some_and(|k| k.0.is_empty()), || format!("{removed:?}"));
    app.settings.shortcuts.remove(&FILE_NEW);
    app.apply_shortcuts();
    t.check("original shortcut restored", key_of(app) == before && before.as_ref().is_some_and(|k| k.0 == "n"), || format!("{:?}", key_of(app)));

    // --- editor context menu (contextMenu.xml) ----------------------------
    let p = crate::context_menu::ensure_user_file();
    t.check("contextMenu.xml created", std::fs::read_to_string(&p).is_ok_and(|s| s == crate::context_menu::DEFAULT_XML), || p.display().to_string());
    match app.build_context_menu() {
        Some(m) => {
            let titles: Vec<String> = (0..m.numberOfItems()).filter_map(|i| m.itemAtIndex(i)).map(|i| i.title().to_string()).collect();
            let has_cmd = find_tag(&m, EDIT_UPPER).is_some() && find_tag(&m, SEARCH_MARK_ONE_BASE + 5).is_some() && find_tag(&m, VIEW_MDPREVIEW).is_some()
                && find_tag(&m, TOOL_JSON_FORMAT).is_some()
                && find_tag(&m, TOOL_JSON_SCHEMA_VALIDATE).is_some()
                && find_tag(&m, TOOL_YAML_TO_JSON).is_some()
                && find_tag(&m, TOOL_XML_VALIDATE).is_some()
                && find_tag(&m, TOOL_XML_TO_JSON).is_some();
            let folder = (0..m.numberOfItems()).filter_map(|i| m.itemAtIndex(i)).find_map(|i| i.submenu().filter(|s| s.title().to_string() == "Style all occurrences of token"));
            t.check(
                "context menu built from default XML",
                titles.first().map(String::as_str) == Some("Cut") && titles.iter().any(|t| t == "Hide Lines") && has_cmd && folder.is_some_and(|f| f.numberOfItems() == 5),
                || format!("{titles:?}"),
            );
        }
        None => t.check("context menu built from default XML", false, || "no menu".into()),
    }
    std::fs::write(&p, r#"<NotepadPlus><ScintillaContextMenu><Item id="0"/><Item FolderName="Mine" MenuEntryName="edit" MenuItemName="lowercase" ItemNameAs="lower it"/><Item id="41001"/></ScintillaContextMenu></NotepadPlus>"#).unwrap();
    let custom = app.build_context_menu().map(|m| {
        (0..m.numberOfItems()).filter_map(|i| m.itemAtIndex(i)).map(|i| (i.title().to_string(), i.submenu().and_then(|s| s.itemAtIndex(0)).map(|x| x.title().to_string()))).collect::<Vec<_>>()
    });
    t.check(
        "user contextMenu.xml re-read (folder, ItemNameAs, id)",
        custom == Some(vec![("Mine".into(), Some("lower it".into())), ("New".into(), None)]),
        || format!("{custom:?}"),
    );
    let _ = std::fs::remove_file(&p);

    // --- Style Configurator overrides --------------------------------------
    app.set_language("cpp");
    let ov = crate::style_config::StyleOverride { fg: Some(0x123456), font_style: Some(crate::styles::FONT_ITALIC), ..Default::default() };
    app.settings.style_overrides.entry("Default".into()).or_default().insert(crate::style_config::lexer_key("cpp", 5), ov);
    app.apply_styles();
    let fore = app.sci.send(SCI_STYLEGETFORE, 5, 0);
    let italic = app.sci.send(SCI_STYLEGETITALIC, 5, 0);
    t.check("style override applied", fore == 0x563412 && italic == 1, || format!("{fore:#x} italic={italic}"));
    app.settings.style_overrides.clear();
    app.apply_styles();
    let fore = app.sci.send(SCI_STYLEGETFORE, 5, 0);
    t.check("style override removed", fore != 0x563412, || format!("{fore:#x}"));

    eprintln!("{} passed, {} failed", t.passed, t.failures.len());
    if t.failures.is_empty() {
        0
    } else {
        1
    }
}

fn lexer_name(app: &App) -> String {
    let n = app.sci.send(SCI_GETLEXERLANGUAGE, 0, 0).max(0) as usize;
    let mut buf = vec![0u8; n + 1];
    app.sci.send(SCI_GETLEXERLANGUAGE, 0, buf.as_mut_ptr() as isize);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// View ▸ Fold All / Unfold All / Collapse / Uncollapse on a Markdown
/// document (user defined language lexer).
/// Large file restriction, streamed loading and saving, snapshots that
/// skip unchanged documents.
fn large_file_checks(app: &mut App, t: &mut T, dir: &Path) {
    let saved = (app.settings.large_file_restriction, app.settings.large_file_size_mb, app.settings.word_wrap);
    app.settings.large_file_restriction = true;
    app.settings.large_file_size_mb = 1;
    app.settings.word_wrap = true;

    // A 2 MB JSON file (CRLF) opens under the restriction.
    let big = dir.join("large.json");
    let mut body = String::from("[\r\n");
    while body.len() < 2 << 20 {
        body.push_str("  {\"id\": 1, \"name\": \"café\"},\r\n");
    }
    body.push_str("  {}\r\n]\r\n");
    std::fs::write(&big, &body).unwrap();
    match app.open_file(&big) {
        Ok(i) => {
            let d = &app.docs[i];
            t.check("large file opened under the restriction", d.large_file, || "not large".into());
            t.check("large file: not lexed as JSON", lexer_name(app) != "json" && app.current_doc().lang == "normal", || lexer_name(app));
            t.check("large file: no word wrap", app.sci.call(SCI_GETWRAPMODE) == 0, || app.sci.call(SCI_GETWRAPMODE).to_string());
            t.check("large file: text and EOL", app.sci.length() == body.len() && app.current_doc().eol == Eol::CrLf, || {
                format!("{} vs {} {:?}", app.sci.length(), body.len(), app.current_doc().eol)
            });
            t.check("large file: no Function List parse", app.function_entries().is_none(), || "parsed".into());
            let n = app.sci.line_count();
            app.sci.goto_pos(app.sci.line_start(n / 2));
            app.sci.replace_sel("x");
            app.sci.call(SCI_UNDO);
            t.check("large file: saves byte-identical", app.save_doc(i) && std::fs::read(&big).ok().as_deref() == Some(body.as_bytes()), || "differs".into());

            // Session snapshot: written once, then skipped while the text
            // doesn't change, rewritten after an edit.
            app.sci.goto_pos(0);
            app.sci.replace_sel("y");
            let snap = |app: &mut App| {
                let s = app.build_session(true);
                s.files.iter().find(|f| f.path.as_deref() == Some(&*big.to_string_lossy())).and_then(|f| f.backup.clone()).map(PathBuf::from)
            };
            let first = snap(app);
            let ok = first.as_ref().is_some_and(|b| std::fs::read(b).map(|x| x.len()).unwrap_or(0) == body.len() + 1);
            t.check("snapshot of a modified large file", ok, || format!("{first:?}"));
            if let Some(b) = &first {
                std::fs::write(b, "marker").unwrap();
                let again = snap(app);
                t.check("unchanged document: snapshot not rewritten", std::fs::read_to_string(b).ok().as_deref() == Some("marker") && again.as_ref() == Some(b), || {
                    "rewritten".into()
                });
                app.sci.replace_sel("z");
                snap(app);
                t.check("edited document: snapshot rewritten", std::fs::read(b).map(|x| x.len()).unwrap_or(0) == body.len() + 2, || "stale".into());
            }
            app.sci.call(SCI_UNDO);
            app.sci.call(SCI_UNDO);
            let i = app.find_doc_by_path(&big).unwrap_or(app.cur);
            app.close_doc_silently(i);
        }
        Err(e) => t.check("open large file", false, || e),
    }
    app.settings.large_file_size_mb = 1000;

    // Over 4 MB of ASCII, then Windows-1252: the streamed load starts as
    // UTF-8 and has to start again in the detected code page.
    let legacy = dir.join("legacy-late.txt");
    let mut bytes = b"plain ascii line\n".repeat((5 << 20) / 17);
    bytes.extend_from_slice(&encoding_rs::WINDOWS_1252.encode("café crème brûlée à la carte\n").0.repeat(20));
    std::fs::write(&legacy, &bytes).unwrap();
    match app.open_file(&legacy) {
        Ok(i) => {
            let enc = app.current_doc().encoding;
            let want = "café crème brûlée à la carte\n";
            let tail = app.sci.text_range(app.sci.length() - want.len(), app.sci.length());
            t.check("late non-UTF-8 bytes: code page detected", enc == TextEncoding::Legacy(encoding_rs::WINDOWS_1252) && tail == want, || {
                format!("{enc:?} {tail:?}")
            });
            t.check("legacy file not opened as large", !app.docs[i].large_file, || "large".into());
            let copy = dir.join("legacy-copy.txt");
            t.check("legacy file saves byte-identical", app.write_doc(i, &copy).is_ok() && std::fs::read(&copy).ok() == Some(bytes.clone()), || "differs".into());
            app.close_doc_silently(i);
        }
        Err(e) => t.check("open legacy file", false, || e),
    }
    (app.settings.large_file_restriction, app.settings.large_file_size_mb, app.settings.word_wrap) = saved;
    app.apply_view_settings();
}

/// View ▸ Hex Editor: binary files, editing and saving bytes, switching a
/// text document to hex and back, session snapshots of unsaved bytes.
fn hex_checks(app: &mut App, t: &mut T, dir: &Path) {
    let bin = dir.join("data.bin");
    let original: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    std::fs::write(&bin, &original).unwrap();
    let i = match app.open_file(&bin) {
        Ok(i) => i,
        Err(e) => return t.check("open binary file", false, || e),
    };
    let h = app.docs[i].hex.clone();
    t.check("binary file opens in the hex editor", h.is_some() && !app.docs[i].text_loaded && app.sci.length() == 0, || {
        format!("hex {} text {}", h.is_some(), app.sci.length())
    });
    let Some(h) = h else { return };
    t.check("hex view shown instead of the text", !app.hex_view.isHidden() && app.sci.view.isHidden(), || "views".into());
    t.check("text commands are off in hex", app.hex_command(EDIT_UPPER) && crate::hexcmd::hex_refuses(EDIT_SORT_LEX_ASC), || "allowed".into());

    // Overwrite two digits, save: the file changes in that byte only.
    {
        let mut d = h.borrow_mut();
        d.move_to(0x10, false);
        d.type_nibble(0xA);
        d.type_nibble(0xB);
    }
    t.check("hex edit marks the document modified", app.is_dirty(i), || "clean".into());
    let mut want = original.clone();
    want[0x10] = 0xAB;
    let saved = app.save_doc(i);
    t.check("hex save writes the bytes exactly", saved && std::fs::read(&bin).ok() == Some(want.clone()) && !app.is_dirty(i), || {
        format!("saved {saved} dirty {}", app.is_dirty(i))
    });
    h.borrow_mut().undo();
    t.check("undo after save: modified again", app.is_dirty(i) && h.borrow().bytes == original, || "state".into());
    app.reload_current(false, None);
    t.check("reload in hex reads the file's bytes", h.borrow().bytes == want && !app.is_dirty(i), || "reloaded".into());

    // Find bytes (wrapping) and the status bar.
    h.borrow_mut().last_search = vec![0xFE, 0xFF, 0x00];
    h.borrow_mut().move_to(0, false);
    app.hex_command(SEARCH_FIND_NEXT);
    t.check("find bytes selects the match", h.borrow().selection() == (0xFE, 0x101), || format!("{:?}", h.borrow().selection()));
    app.update_status();
    let pos = app.status.pos.stringValue().to_string();
    t.check("status bar shows the selection in bytes", pos.contains("0xFE") && pos.contains("3 bytes"), || pos);

    // Unsaved bytes survive a session snapshot and restore.
    h.borrow_mut().move_to(0, false);
    h.borrow_mut().type_byte(b'Z');
    let session = app.build_session(true);
    let rec = session.files.iter().find(|f| f.path.as_deref() == Some(&*bin.to_string_lossy())).cloned();
    t.check("session records the hex document and its bytes", rec.as_ref().is_some_and(|f| f.hex && f.backup.is_some()), || format!("{rec:?}"));
    let i = app.find_doc_by_path(&bin).unwrap_or(app.cur);
    app.close_doc_silently(i);
    if let Some(rec) = rec {
        let one = crate::config::Session { files: vec![rec], ..Default::default() };
        app.restore_session(&one, true);
    }
    let restored = app.find_doc_by_path(&bin).and_then(|i| {
        app.switch_to(i);
        app.docs[i].hex.clone().map(|h| (h.borrow().bytes.first().copied(), app.is_dirty(i)))
    });
    t.check("restored hex document has its unsaved bytes", restored == Some((Some(b'Z'), true)), || format!("{restored:?}"));
    if let Some(i) = app.find_doc_by_path(&bin) {
        app.close_doc_silently(i);
    }

    // A UTF-8 text file: to hex (the file's bytes, caret kept), edit a
    // byte, back to text.
    let txt = dir.join("hex-text.txt");
    std::fs::write(&txt, "héllo\n").unwrap();
    if let Ok(i) = app.open_file(&txt) {
        app.sci.goto_pos(3); // after "hé"
        app.run_command(VIEW_HEX);
        let h = app.docs[i].hex.clone();
        let ok = h.as_ref().is_some_and(|h| h.borrow().bytes == "héllo\n".as_bytes() && h.borrow().cursor == 3);
        t.check("text document to hex: file bytes, same caret", ok, || format!("{:?}", h.as_ref().map(|h| (h.borrow().bytes.clone(), h.borrow().cursor))));
        if let Some(h) = h {
            let mut d = h.borrow_mut();
            d.move_to(0, false);
            d.type_nibble(0x4);
            d.type_nibble(0x8);
        }
        app.run_command(VIEW_HEX);
        t.check("back to text shows the edited bytes", app.docs[i].hex.is_none() && app.sci.text() == "Héllo\n" && app.is_dirty(i), || {
            format!("{:?} dirty {}", app.sci.text(), app.is_dirty(i))
        });
        t.check("text view shown again", app.hex_view.isHidden() && !app.sci.view.isHidden(), || "views".into());
        let saved = app.save_doc(i);
        t.check("saved as text", saved && std::fs::read_to_string(&txt).ok().as_deref() == Some("Héllo\n"), || "differs".into());
        app.close_doc_silently(i);
    }
}

fn markdown_fold_checks(app: &mut App, t: &mut T, dir: &Path) {
    let md = dir.join("fold.md");
    let body = "# Title\n\nintro\n\n## Part one\n\ntext\n\n```rust\nfn a() {\n}\n```\n\n## Part two\n\n- item\n  - nested\n\n> quote\n";
    std::fs::write(&md, body).unwrap();
    if let Err(e) = app.open_file(&md) {
        return t.check("open markdown for folding", false, || e);
    }
    for (name, id) in [
        ("Fold All", VIEW_FOLD_ALL),
        ("Unfold All", VIEW_UNFOLD_ALL),
        ("Collapse Current Level", VIEW_FOLD_CURRENT),
        ("Uncollapse Current Level", VIEW_UNFOLD_CURRENT),
        ("Collapse Level 1", VIEW_FOLD_LEVEL_BASE + 1),
        ("Uncollapse Level 1", VIEW_UNFOLD_LEVEL_BASE + 1),
        ("Collapse Level 2", VIEW_FOLD_LEVEL_BASE + 2),
        ("Uncollapse Level 2", VIEW_UNFOLD_LEVEL_BASE + 2),
    ] {
        eprintln!("  .. {name}");
        app.sci.goto_pos(app.sci.line_start(6));
        app.run_command(id);
    }
    app.run_command(VIEW_UNFOLD_ALL);
    t.check("fold commands on a Markdown document", app.sci.text() == body, || "text changed".into());
    if let Some(i) = app.find_doc_by_path(&md) {
        app.close_doc_silently(i);
    }
}

/// Tools ▸ JSON and Tools ▸ YAML on a scratch document (commands that
/// don't open dialogs).
fn json_yaml_checks(app: &mut App, t: &mut T) {
    app.new_doc();
    app.sci.send(SCI_SETUSETABS, 0, 0);
    app.sci.send(SCI_SETINDENT, 2, 0);
    set_doc_text(app, "{\"b\":1.50,\"a\":[1,{\"x\":\"y\"}]}\n");
    app.run_command(TOOL_JSON_FORMAT);
    let text = app.sci.text();
    t.check("JSON format", text == "{\n  \"b\": 1.50,\n  \"a\": [\n    1,\n    {\n      \"x\": \"y\"\n    }\n  ]\n}\n", || text.clone());
    app.sci.call(SCI_UNDO);
    t.check("JSON format is one undo step", app.sci.text() == "{\"b\":1.50,\"a\":[1,{\"x\":\"y\"}]}\n", || app.sci.text());
    app.run_command(TOOL_JSON_SORT);
    app.run_command(TOOL_JSON_COMPRESS);
    let text = app.sci.text();
    t.check("JSON sort keys + compress", text == "{\"a\":[1,{\"x\":\"y\"}],\"b\":1.50}\n", || text.clone());

    // Only the selection is changed when there is one.
    set_doc_text(app, "data = {\"k\": [1, 2]};");
    app.sci.set_sel(7, 20);
    app.run_command(TOOL_JSON_ESCAPE);
    let text = app.sci.text();
    t.check("escape selection as JSON string", text == "data = \"{\\\"k\\\": [1, 2]}\";", || text.clone());
    let (a, b) = app.sci.selection();
    app.sci.set_sel(a, b);
    app.run_command(TOOL_JSON_UNESCAPE);
    t.check("unescape JSON string", app.sci.text() == "data = {\"k\": [1, 2]};", || app.sci.text());

    // Conversions and schema generation open new documents.
    set_doc_text(app, "{\"name\": \"demo\", \"ports\": [80, 443]}");
    let docs = app.docs.len();
    app.run_command(TOOL_JSON_TO_YAML);
    let yaml = app.sci.text();
    t.check("JSON to YAML opens a YAML document", app.docs.len() == docs + 1 && app.current_doc().lang == "yaml" && yaml == "name: demo\nports:\n  - 80\n  - 443\n", || format!("{} {yaml:?}", app.current_doc().lang));
    app.run_command(TOOL_YAML_TO_JSON);
    let json = app.sci.text();
    t.check("YAML to JSON", app.current_doc().lang == "json" && crate::jsontools::json_value(&json).ok() == Some(serde_json::json!({"name": "demo", "ports": [80, 443]})), || json.clone());
    app.run_command(TOOL_JSON_SCHEMA_GENERATE);
    let schema_text = app.sci.text();
    let schema = crate::jsontools::json_value(&schema_text).unwrap_or_default();
    t.check("generate JSON schema", schema["properties"]["ports"]["items"]["type"] == "integer" && schema["required"] == serde_json::json!(["name", "ports"]), || schema_text.clone());
    for _ in 0..3 {
        let i = app.cur;
        app.close_doc_silently(i);
    }

    // Schema problems go to the results panel and select the bad value.
    app.new_doc();
    set_doc_text(app, "{\n  \"name\": \"demo\",\n  \"ports\": [80, \"x\"]\n}\n");
    let n = app.json_schema_check_for_test(false, &schema);
    let sel = app.sci.selected_text();
    let report = app.results.text();
    t.check("schema validation reports problems", n == Ok(1) && sel == "\"x\"" && report.contains("Line 3: $.ports[1]:"), || format!("{n:?} {sel:?} {report:?}"));
    set_doc_text(app, "name: demo\nports:\n  - 80\n  - 443\n");
    let n = app.json_schema_check_for_test(true, &schema);
    t.check("YAML valid against schema", n == Ok(0), || format!("{n:?}"));
    set_doc_text(app, "name: demo\nports:\n  - 80\n  - nope\n");
    let n = app.json_schema_check_for_test(true, &schema);
    let sel = app.sci.selected_text();
    t.check("YAML schema problem located", n == Ok(1) && sel == "nope", || format!("{n:?} {sel:?}"));

    // YAML formatting.
    set_doc_text(app, "b:   [p,  q]\na: {x: 1}\n");
    app.run_command(TOOL_YAML_SORT);
    let text = app.sci.text();
    t.check("YAML sort keys", text == "a:\n  x: 1\nb:\n  - p\n  - q\n", || text.clone());
    let i = app.cur;
    app.close_doc_silently(i);
}

fn xml_checks(app: &mut App, t: &mut T) {
    app.new_doc();
    app.sci.send(SCI_SETUSETABS, 0, 0);
    app.sci.send(SCI_SETINDENT, 2, 0);
    let src = "<?xml version=\"1.0\"?>\n<lib><book id=\"1\"><t>A</t></book><book id=\"2\"><t>B &amp; C</t><!-- x --></book></lib>\n";
    set_doc_text(app, src);
    app.run_command(TOOL_XML_FORMAT);
    let text = app.sci.text();
    let want = "<?xml version=\"1.0\"?>\n<lib>\n  <book id=\"1\">\n    <t>A</t>\n  </book>\n  <book id=\"2\">\n    <t>B &amp; C</t>\n    <!-- x -->\n  </book>\n</lib>\n";
    t.check("XML format", text == want, || text.clone());
    app.sci.call(SCI_UNDO);
    t.check("XML format is one undo step", app.sci.text() == src, || app.sci.text());
    app.run_command(TOOL_XML_FORMAT);
    app.run_command(TOOL_XML_LINEARIZE);
    let text = app.sci.text();
    t.check("XML linearize", text == src.replacen("?>\n", "?>", 1), || text.clone());

    // Copy XPath at the caret (inside the second <t>).
    let at = src.find("B &amp;").unwrap_or(0);
    app.sci.goto_pos(at);
    // (Not through the command: the self test leaves the clipboard alone.)
    let path = crate::xmltools::xpath_at(&app.sci.text(), app.sci.current_pos()).unwrap_or_default();
    t.check("XPath at the caret", path == "/lib/book[2]/t", || path.clone());

    // XPath evaluation through libxml2.
    let r = app.xml_xpath_for_test("count(//book)");
    t.check("XPath value", matches!(&r, Ok(crate::xmllib::XPathResult::Value(v)) if v == "2"), || format!("{r:?}"));
    let r = app.xml_xpath_for_test("//book[@id='2']/t");
    t.check("XPath nodes", matches!(&r, Ok(crate::xmllib::XPathResult::Nodes(n)) if n.len() == 1 && n[0].value == "B & C"), || format!("{r:?}"));

    // Schema validation: an XSD that wants numeric ids.
    let xsd = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="lib"><xs:complexType><xs:sequence>
    <xs:element name="book" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:element name="t" type="xs:string"/>
    </xs:sequence><xs:attribute name="id" type="xs:integer" use="required"/></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#;
    set_doc_text(app, "<lib>\n  <book id=\"1\"><t>A</t></book>\n</lib>\n");
    let n = app.xml_schema_check_for_test(xsd);
    t.check("XML valid against XSD", n == Ok(0), || format!("{n:?}"));
    set_doc_text(app, "<lib>\n  <book id=\"1\"><t>A</t></book>\n  <book id=\"two\"><t>B</t></book>\n</lib>\n");
    let n = app.xml_schema_check_for_test(xsd);
    let line = app.sci.line_from_pos(app.sci.selection().0);
    let report = app.results.text();
    t.check("XSD problem located", n == Ok(1) && line == 2 && report.contains("Line 3:") && report.contains("two"), || format!("{n:?} {line} {report:?}"));

    // Escaping and conversion.
    set_doc_text(app, "a < b & \"c\"");
    app.run_command(TOOL_XML_ESCAPE);
    let text = app.sci.text();
    t.check("escape XML entities", text == "a &lt; b &amp; &quot;c&quot;", || text.clone());
    app.run_command(TOOL_XML_UNESCAPE);
    t.check("unescape XML entities", app.sci.text() == "a < b & \"c\"", || app.sci.text());
    set_doc_text(app, src);
    let docs = app.docs.len();
    app.run_command(TOOL_XML_TO_JSON);
    let json = app.sci.text();
    let v = crate::jsontools::json_value(&json).unwrap_or_default();
    t.check("XML to JSON opens a JSON document", app.docs.len() == docs + 1 && app.current_doc().lang == "json" && v["lib"]["book"][1]["t"] == "B & C" && v["lib"]["book"][0]["@id"] == "1", || json.clone());
    for _ in 0..2 {
        let i = app.cur;
        app.close_doc_silently(i);
    }
}

/// View ▸ Markdown Preview renders the current Markdown document (with
/// Mermaid blocks handed to the page) and explains other documents.
fn markdown_preview_checks(app: &mut App, t: &mut T, dir: &Path) {
    use crate::panels::MDPREVIEW;
    let md = dir.join("preview.md");
    std::fs::write(&md, "# Preview\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```mermaid\ngraph TD\n  A-->B\n```\n\n<script>alert(1)</script>\n").unwrap();
    if let Err(e) = app.open_file(&md) {
        return t.check("open markdown for preview", false, || e);
    }
    let id = VIEW_PANEL_BASE + crate::panels::PANEL_IDS.iter().position(|p| *p == MDPREVIEW).unwrap() as isize;
    app.run_command(id);
    t.check("markdown preview panel opens", app.panel_open(MDPREVIEW) && app.panels.md.is_some(), || "not open".into());
    // No run loop here, so the page never reports "loaded": render directly.
    app.md_force_loaded();
    app.md_refresh();
    let html = app.md_last_html().unwrap_or_default();
    t.check(
        "markdown preview renders tables and mermaid",
        html.contains("<h1 id=\"preview\">") && html.contains("<table>") && html.contains("<pre class=\"mermaid\">graph TD\n  A--&gt;B\n</pre>"),
        || html.clone(),
    );
    t.check("markdown preview strips script", !html.contains("<script"), || html.clone());
    app.sci.goto_pos(app.sci.length());
    app.sci.send_str(SCI_REPLACESEL, 0, "\nmore *text*\n");
    // What SCN_UPDATEUI (SC_UPDATE_CONTENT) does once the editor repaints.
    app.panels_content_changed();
    let pending = app.md_last_html().map(|h| !h.contains("<em>")).unwrap_or(false);
    t.check("markdown preview waits for a typing pause", pending, || "rendered immediately".into());
    app.md_tick();
    let html = app.md_last_html().unwrap_or_default();
    t.check("markdown preview follows edits", html.contains("<em>text</em>"), || html.clone());
    app.new_doc();
    app.md_tick();
    let html = app.md_last_html().unwrap_or_default();
    t.check("markdown preview explains non-markdown docs", html.contains("not Markdown"), || html.clone());
    let i = app.cur;
    app.close_doc_silently(i);
    app.run_command(id);
    t.check("markdown preview panel closes", !app.panel_open(MDPREVIEW) && app.panels.md.is_none(), || "still open".into());
    if let Some(i) = app.find_doc_by_path(&md) {
        app.close_doc_silently(i);
    }
}

/// Opening a file whose extension belongs to a built-in UDL sample selects
/// the UDL ("user" lexer, UDL styles); switching tabs, the Language menu,
/// the UDL menu and sessions keep / change it.
fn udl_checks(app: &mut App, t: &mut T, dir: &Path) {
    const MD: &str = "Markdown (preinstalled)";
    t.check("built-in UDL samples loaded", crate::udl::find_by_name(&app.udls, MD).is_some(), || format!("{} UDLs", app.udls.len()));
    let md = dir.join("notes.md");
    std::fs::write(&md, "# Title\nsome text\n").unwrap();
    let plain = dir.join("plain.txt");
    std::fs::write(&plain, "plain\n").unwrap();
    if let Err(e) = app.open_file(&md) {
        return t.check("open markdown file", false, || e);
    }
    let udl = app.current_doc().udl.clone();
    t.check("UDL detected from extension", udl.as_deref() == Some(MD), || format!("{udl:?} / {}", app.current_doc().lang));
    t.check("UDL doc language is udf", app.current_doc().lang == "udf", || app.current_doc().lang.clone());
    t.check("UDL selects the user lexer", lexer_name(app) == "user", || lexer_name(app));
    app.sci.send(SCI_COLOURISE, 0, -1);
    let style = app.sci.send(SCI_GETSTYLEAT, 0, 0) as usize;
    t.check("UDL lexer styles a line comment", style == crate::udl::SCE_USER_STYLE_COMMENTLINE, || format!("style {style}"));
    let comment_fg = |app: &App| app.sci.send(SCI_STYLEGETFORE, crate::udl::SCE_USER_STYLE_COMMENT, 0);
    t.check("UDL styles applied", comment_fg(app) == 0x808080, || format!("{:#x}", comment_fg(app)));
    app.update_status();
    let status = app.status.lang.stringValue().to_string();
    t.check("status bar names the UDL", status == format!("User Defined language file - {MD}"), || status.clone());

    // Another tab and back: lexer stays with the document, styles come back.
    let _ = app.open_file(&plain);
    t.check("plain file has no UDL", app.current_doc().udl.is_none() && lexer_name(app) != "user", || lexer_name(app));
    if let Some(i) = app.find_doc_by_path(&md) {
        app.switch_to(i);
    }
    t.check("UDL kept after switching tabs", lexer_name(app) == "user" && comment_fg(app) == 0x808080, || format!("{} {:#x}", lexer_name(app), comment_fg(app)));

    // Session save keeps the UDL name.
    let session = app.build_session(false);
    let saved = session.files.iter().find(|f| f.path.as_deref() == Some(&*md.to_string_lossy())).and_then(|f| f.udl.clone());
    t.check("session stores the UDL", saved.as_deref() == Some(MD), || format!("{saved:?}"));

    // A normal language from the Language menu clears the UDL...
    app.run_command(LANG_NONE);
    t.check("Language menu clears the UDL", app.current_doc().udl.is_none() && lexer_name(app) != "user", || format!("{:?} {}", app.current_doc().udl, lexer_name(app)));
    // ...and the UDL menu sets it again.
    let ui = app.udls.iter().position(|u| u.name == MD).unwrap_or(0);
    app.run_command(LANG_UDL_BASE + ui as isize);
    t.check("UDL menu applies the UDL", app.current_doc().udl.as_deref() == Some(MD) && lexer_name(app) == "user", || format!("{:?} {}", app.current_doc().udl, lexer_name(app)));

    // Session restore applies the stored UDL even to a file it doesn't match.
    if let Some(i) = app.find_doc_by_path(&plain) {
        app.close_doc_silently(i);
    }
    let restore = crate::config::Session {
        files: vec![crate::config::SessionFile {
            path: Some(plain.to_string_lossy().to_string()),
            lang: "udf".into(),
            udl: Some(MD.into()),
            ..Default::default()
        }],
        ..Default::default()
    };
    app.restore_session(&restore, false);
    let ok = app.find_doc_by_path(&plain).map(|i| {
        app.switch_to(i);
        app.current_doc().udl.as_deref() == Some(MD) && lexer_name(app) == "user"
    });
    t.check("session restore applies the UDL", ok == Some(true), || format!("{ok:?}"));
    for p in [&plain, &md] {
        if let Some(i) = app.find_doc_by_path(p) {
            app.close_doc_silently(i);
        }
    }
}

pub fn selftest_dir() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--selftest" {
            return Some(args.next().map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("rusty-notepad-selftest")));
        }
    }
    None
}
