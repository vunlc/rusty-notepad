//! Command execution — the counterpart of Notepad++'s
//! `Notepad_plus::command()` (NppCommands.cpp).

use crate::app::{indic_mark_style, App, MacroStep, APP_NAME, INDIC_FOUND, MACRO, MARK_BOOKMARK};
use crate::cmd::*;
use crate::config::{self, npp_date_format_to_chrono, Session};
use crate::dialogs::{self, ColumnInsert};
use crate::encoding::{Eol, TextEncoding};
use crate::langs;
use crate::scintilla_consts::*;
use crate::search::{Matcher, SearchOptions};
use crate::styles::{theme_names, Theme};
use crate::textops::{self, CaseOp, LineOp, SortMode};
use objc2_foundation::{NSFileManager, NSString, NSURL};
use std::path::PathBuf;

impl App {
    pub fn run_command(&mut self, id: isize) {
        let mtm = self.mtm;
        match id {
            // ---------------- File ----------------
            FILE_NEW => {
                self.new_doc();
            }
            FILE_OPEN => {
                let dir = self.current_doc().path.as_ref().and_then(|p| p.parent().map(|x| x.to_path_buf()));
                let files = dialogs::open_files(mtm, dir.as_deref());
                self.open_paths(&files);
            }
            FILE_RELOAD => self.reload_current(true, None),
            FILE_SAVE => {
                self.save_doc(self.cur);
            }
            FILE_SAVEAS => {
                self.save_doc_as(self.cur, false);
            }
            FILE_SAVECOPYAS => {
                self.save_doc_as(self.cur, true);
            }
            FILE_SAVEALL => self.save_all(),
            FILE_RENAME => self.rename_current(),
            FILE_DELETE => self.trash_current(),
            FILE_CLOSE => {
                self.close_doc(self.cur);
            }
            FILE_CLOSEALL => {
                let ids = self.docs.iter().map(|d| d.id).collect();
                self.close_docs(ids);
            }
            FILE_CLOSEALL_BUT_CURRENT => {
                let cur = self.current_doc().id;
                let ids = self.docs.iter().map(|d| d.id).filter(|&i| i != cur).collect();
                self.close_docs(ids);
            }
            FILE_CLOSEALL_TOLEFT => {
                let ids = self.docs[..self.cur].iter().map(|d| d.id).collect();
                self.close_docs(ids);
            }
            FILE_CLOSEALL_TORIGHT => {
                let ids = self.docs[self.cur + 1..].iter().map(|d| d.id).collect();
                self.close_docs(ids);
            }
            FILE_CLOSEALL_UNCHANGED => {
                let ids = (0..self.docs.len()).filter(|&i| !self.is_dirty(i)).map(|i| self.docs[i].id).collect();
                self.close_docs(ids);
            }
            FILE_RESTORE_CLOSED => {
                if let Some(p) = self.closed.pop() {
                    self.open_paths(&[p]);
                }
            }
            FILE_OPEN_ALL_RECENT => {
                let list: Vec<PathBuf> = self.settings.recent_files.iter().map(PathBuf::from).filter(|p| p.exists()).collect();
                self.open_paths(&list);
            }
            FILE_CLEAR_RECENT => self.settings.recent_files.clear(),
            FILE_REVEAL_IN_FINDER => {
                if let Some(p) = self.current_doc().path.clone() {
                    self.reveal_in_finder(&p);
                }
            }
            FILE_OPEN_FOLDER_TERMINAL => {
                if let Some(dir) = self.current_doc().path.as_ref().and_then(|p| p.parent()) {
                    let _ = std::process::Command::new("open").arg("-a").arg("Terminal").arg(dir).spawn();
                }
            }
            FILE_SAVE_SESSION => {
                if let Some(p) = dialogs::save_file(mtm, "session.json", None) {
                    let session = self.build_session(false);
                    let st = self.current_doc().state;
                    self.sci.set_sel(st.anchor, st.caret);
                    match serde_json::to_vec_pretty(&session) {
                        Ok(bytes) => {
                            if let Err(e) = std::fs::write(&p, bytes) {
                                dialogs::info(mtm, "Save Session", &e.to_string());
                            }
                        }
                        Err(e) => dialogs::info(mtm, "Save Session", &e.to_string()),
                    }
                }
            }
            FILE_LOAD_SESSION => {
                let files = dialogs::open_files(mtm, None);
                if let Some(p) = files.first() {
                    match std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Session>(&b).ok()) {
                        Some(s) => self.restore_session(&s, false),
                        None => dialogs::info(mtm, "Load Session", "This is not a valid session file."),
                    }
                }
            }
            _ if (RECENT_BASE..RECENT_BASE + 100).contains(&id) => {
                if let Some(p) = self.settings.recent_files.get((id - RECENT_BASE) as usize).cloned() {
                    let path = PathBuf::from(&p);
                    if path.exists() {
                        self.open_paths(&[path]);
                    } else if dialogs::alert(mtm, "Recent file", &format!("\"{p}\" doesn't exist anymore.\nRemove it from the list?"), &["Remove", "Keep"], true) == 0 {
                        self.settings.recent_files.retain(|x| *x != p);
                    }
                }
            }

            // ---------------- Edit: lines ----------------
            EDIT_DELETE_LINE => {
                self.sci.call(SCI_LINEDELETE);
            }
            EDIT_DUP_LINE => {
                self.sci.call(SCI_LINEDUPLICATE);
            }
            EDIT_DUP_SELECTION => {
                self.sci.call(SCI_SELECTIONDUPLICATE);
            }
            EDIT_MOVE_UP => {
                self.sci.call(SCI_MOVESELECTEDLINESUP);
            }
            EDIT_MOVE_DOWN => {
                self.sci.call(SCI_MOVESELECTEDLINESDOWN);
            }
            EDIT_TRANSPOSE => {
                self.sci.call(SCI_LINETRANSPOSE);
            }
            EDIT_JOIN_LINES => self.transform_lines(|lines, _| vec![textops::join_lines(&lines)], false),
            EDIT_SPLIT_LINES => {
                let s = &self.sci;
                s.call(SCI_TARGETFROMSELECTION);
                let width = if self.settings.edge_column > 0 {
                    s.send_str(SCI_TEXTWIDTH, STYLE_DEFAULT as usize, &"m".repeat(self.settings.edge_column as usize)) as usize
                } else {
                    0
                };
                s.call(SCI_BEGINUNDOACTION);
                s.send(SCI_LINESSPLIT, width, 0);
                s.call(SCI_ENDUNDOACTION);
            }
            EDIT_BLANK_ABOVE | EDIT_BLANK_BELOW => {
                let s = &self.sci;
                let eol = self.current_doc().eol.as_str();
                let line = s.line_from_pos(s.current_pos());
                if id == EDIT_BLANK_ABOVE {
                    let pos = s.line_start(line);
                    s.send_str(SCI_INSERTTEXT, pos, eol);
                    s.goto_pos(pos);
                } else {
                    let pos = s.line_end(line);
                    s.send_str(SCI_INSERTTEXT, pos, eol);
                    s.goto_pos(pos + eol.len());
                }
            }
            EDIT_REMOVE_DUP => self.line_op(LineOp::RemoveDuplicates),
            EDIT_REMOVE_CONSEC_DUP => self.line_op(LineOp::RemoveConsecutiveDuplicates),
            EDIT_REMOVE_EMPTY => self.line_op(LineOp::RemoveEmpty),
            EDIT_REMOVE_EMPTY_BLANK => self.line_op(LineOp::RemoveEmptyWithBlanks),
            EDIT_SORT_LEX_ASC => self.line_op(LineOp::Sort(SortMode::LexAsc)),
            EDIT_SORT_LEX_DESC => self.line_op(LineOp::Sort(SortMode::LexDesc)),
            EDIT_SORT_LEXCI_ASC => self.line_op(LineOp::Sort(SortMode::LexAscCaseInsensitive)),
            EDIT_SORT_LEXCI_DESC => self.line_op(LineOp::Sort(SortMode::LexDescCaseInsensitive)),
            EDIT_SORT_INT_ASC => self.line_op(LineOp::Sort(SortMode::IntAsc)),
            EDIT_SORT_INT_DESC => self.line_op(LineOp::Sort(SortMode::IntDesc)),
            EDIT_SORT_DECDOT_ASC => self.line_op(LineOp::Sort(SortMode::DecimalDotAsc)),
            EDIT_SORT_DECDOT_DESC => self.line_op(LineOp::Sort(SortMode::DecimalDotDesc)),
            EDIT_SORT_DECCOMMA_ASC => self.line_op(LineOp::Sort(SortMode::DecimalCommaAsc)),
            EDIT_SORT_DECCOMMA_DESC => self.line_op(LineOp::Sort(SortMode::DecimalCommaDesc)),
            EDIT_SORT_REVERSE => self.line_op(LineOp::Sort(SortMode::Reverse)),
            EDIT_SORT_RANDOM => self.line_op(LineOp::Sort(SortMode::Random)),
            EDIT_SORT_LOCALE_ASC => self.line_op(LineOp::Sort(SortMode::LocaleAsc)),
            EDIT_SORT_LOCALE_DESC => self.line_op(LineOp::Sort(SortMode::LocaleDesc)),
            EDIT_SORT_LEN_ASC => self.line_op(LineOp::Sort(SortMode::LengthAsc)),
            EDIT_SORT_LEN_DESC => self.line_op(LineOp::Sort(SortMode::LengthDesc)),

            // ---------------- Edit: case ----------------
            EDIT_UPPER => self.convert_case(CaseOp::Upper),
            EDIT_LOWER => self.convert_case(CaseOp::Lower),
            EDIT_PROPER => self.convert_case(CaseOp::Proper),
            EDIT_PROPER_BLEND => self.convert_case(CaseOp::ProperBlend),
            EDIT_SENTENCE => self.convert_case(CaseOp::Sentence),
            EDIT_SENTENCE_BLEND => self.convert_case(CaseOp::SentenceBlend),
            EDIT_INVERT => self.convert_case(CaseOp::Invert),
            EDIT_RANDOM_CASE => self.convert_case(CaseOp::Random),

            // ---------------- Edit: comments ----------------
            EDIT_TOGGLE_COMMENT | EDIT_COMMENT | EDIT_UNCOMMENT => self.line_comment(id),
            EDIT_BLOCK_COMMENT => self.block_comment(true),
            EDIT_BLOCK_UNCOMMENT => self.block_comment(false),

            // ---------------- Edit: blanks ----------------
            EDIT_TRIM_TRAILING => self.line_op(LineOp::TrimTrailing),
            EDIT_TRIM_LEADING => self.line_op(LineOp::TrimLeading),
            EDIT_TRIM_BOTH => self.line_op(LineOp::TrimBoth),
            EDIT_EOL_TO_SPACE => self.transform_lines(|lines, _| vec![lines.join(" ")], true),
            EDIT_TRIM_ALL_EOL_TO_SPACE => self.transform_lines(
                |lines, _| vec![lines.iter().map(|l| l.trim_matches(|c| c == ' ' || c == '\t')).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")],
                true,
            ),
            EDIT_TAB_TO_SPACE => self.line_op(LineOp::TabsToSpaces),
            EDIT_SPACE_TO_TAB_ALL => self.line_op(LineOp::AllSpacesToTabs),
            EDIT_SPACE_TO_TAB_LEADING => self.line_op(LineOp::LeadingSpacesToTabs),

            // ---------------- Edit: EOL ----------------
            EDIT_EOL_CRLF => self.convert_eol(Eol::CrLf),
            EDIT_EOL_LF => self.convert_eol(Eol::Lf),
            EDIT_EOL_CR => self.convert_eol(Eol::Cr),

            // ---------------- Edit: misc ----------------
            EDIT_INDENT => {
                self.sci.call(SCI_TAB);
            }
            EDIT_UNINDENT => {
                self.sci.call(SCI_BACKTAB);
            }
            EDIT_INSERT_DATETIME_SHORT | EDIT_INSERT_DATETIME_LONG | EDIT_INSERT_DATETIME_CUSTOM => {
                let now = chrono::Local::now();
                let text = match id {
                    EDIT_INSERT_DATETIME_SHORT => now.format("%H:%M %Y-%m-%d").to_string(),
                    EDIT_INSERT_DATETIME_LONG => now.format("%H:%M %A, %B %-d, %Y").to_string(),
                    _ => now.format(&npp_date_format_to_chrono(&self.settings.date_time_format)).to_string(),
                };
                self.sci.replace_sel(&text);
            }
            EDIT_COPY_FULLPATH | EDIT_COPY_FILENAME | EDIT_COPY_DIRPATH => {
                let d = self.current_doc();
                let text = match (&d.path, id) {
                    (Some(p), EDIT_COPY_FULLPATH) => p.to_string_lossy().to_string(),
                    (Some(p), EDIT_COPY_DIRPATH) => p.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
                    (_, _) => d.display_name(),
                };
                self.copy_to_clipboard(&text);
            }
            EDIT_COLUMN_EDITOR => self.column_editor(),
            EDIT_SET_READONLY => {
                let ro = !self.current_doc().read_only;
                self.docs[self.cur].read_only = ro;
                self.sci.send(SCI_SETREADONLY, ro as usize, 0);
            }
            EDIT_WORD_COMPLETION => self.autocomplete_command(id),
            EDIT_SEARCH_ON_INTERNET => {
                let q = self.selection_or_word();
                if !q.is_empty() {
                    let url = self.settings.search_engine.replace("$(CURRENT_WORD)", &url_encode(&q));
                    self.open_url(&url);
                }
            }
            EDIT_OPEN_SELECTED_FILE => {
                let sel = self.sci.selected_text();
                let sel = sel.trim();
                if !sel.is_empty() {
                    let mut p = PathBuf::from(sel);
                    if p.is_relative() {
                        if let Some(dir) = self.current_doc().path.as_ref().and_then(|x| x.parent()) {
                            p = dir.join(p);
                        }
                    }
                    self.open_paths(&[p]);
                }
            }
            EDIT_SELECT_BETWEEN_BRACES => {
                let s = &self.sci;
                let caret = s.current_pos();
                let mut b = s.send(SCI_BRACEMATCH, caret, 0);
                let mut a = caret as isize;
                if b < 0 && caret > 0 {
                    a = caret as isize - 1;
                    b = s.send(SCI_BRACEMATCH, a as usize, 0);
                }
                if b >= 0 {
                    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                    s.set_sel((lo + 1) as usize, hi as usize);
                }
            }

            // ---------------- Search ----------------
            SEARCH_FIND => self.show_find(crate::find::FindTab::Find),
            SEARCH_REPLACE => self.show_find(crate::find::FindTab::Replace),
            SEARCH_FIND_IN_FILES => self.show_find(crate::find::FindTab::Files),
            SEARCH_MARK => self.show_find(crate::find::FindTab::Mark),
            SEARCH_FIND_NEXT => {
                self.find_next(true);
            }
            SEARCH_FIND_PREV => {
                self.find_next(false);
            }
            SEARCH_SELECT_FIND_NEXT | SEARCH_SELECT_FIND_PREV => {
                let w = self.selection_or_word();
                if !w.is_empty() {
                    self.set_find_pattern(&w);
                    self.find_next(id == SEARCH_SELECT_FIND_NEXT);
                }
            }
            SEARCH_GOTO => {
                let s = &self.sci;
                let cur = s.line_from_pos(s.current_pos()) + 1;
                if let Some(line) = dialogs::goto_line(mtm, cur, s.line_count()) {
                    s.send(SCI_ENSUREVISIBLE, line - 1, 0);
                    s.send(SCI_GOTOLINE, line - 1, 0);
                    s.send(SCI_VERTICALCENTRECARET, 0, 0);
                }
            }
            SEARCH_GOTO_BRACE => {
                let s = &self.sci;
                let caret = s.current_pos();
                let mut b = s.send(SCI_BRACEMATCH, caret, 0);
                if b < 0 && caret > 0 {
                    b = s.send(SCI_BRACEMATCH, caret - 1, 0);
                }
                if b >= 0 {
                    s.goto_pos(b as usize);
                }
            }
            SEARCH_TOGGLE_RESULTS => {
                self.results_visible = !self.results_visible;
                self.layout();
            }
            SEARCH_NEXT_RESULT => self.step_result(true),
            SEARCH_PREV_RESULT => self.step_result(false),
            SEARCH_BOOKMARK_TOGGLE => {
                let line = self.sci.line_from_pos(self.sci.current_pos());
                self.toggle_bookmark(line);
            }
            SEARCH_BOOKMARK_NEXT | SEARCH_BOOKMARK_PREV => self.goto_bookmark(id == SEARCH_BOOKMARK_NEXT),
            SEARCH_BOOKMARK_CLEAR => {
                self.sci.send(SCI_MARKERDELETEALL, MARK_BOOKMARK, 0);
            }
            SEARCH_BOOKMARK_CUT | SEARCH_BOOKMARK_COPY | SEARCH_BOOKMARK_REMOVE | SEARCH_BOOKMARK_REMOVE_UNMARKED => {
                self.bookmarked_lines_op(id)
            }
            SEARCH_BOOKMARK_INVERSE => {
                let s = &self.sci;
                for l in 0..s.line_count() {
                    self.toggle_bookmark(l);
                }
            }
            SEARCH_CLEAR_ALL_MARKS => {
                let len = self.sci.length() as isize;
                for ind in [INDIC_FOUND, 21, 22, 23, 24, 25] {
                    self.sci.send(SCI_SETINDICATORCURRENT, ind, 0);
                    self.sci.send(SCI_INDICATORCLEARRANGE, 0, len);
                }
            }
            _ if (SEARCH_MARK_STYLE_BASE + 1..=SEARCH_MARK_STYLE_BASE + 5).contains(&id) => {
                self.style_token((id - SEARCH_MARK_STYLE_BASE) as usize)
            }
            _ if (SEARCH_CLEAR_STYLE_BASE..=SEARCH_CLEAR_STYLE_BASE + 5).contains(&id) => {
                let n = (id - SEARCH_CLEAR_STYLE_BASE) as usize;
                let len = self.sci.length() as isize;
                let which: Vec<usize> = if n == 0 { (1..=5).collect() } else { vec![n] };
                for k in which {
                    self.sci.send(SCI_SETINDICATORCURRENT, indic_mark_style(k), 0);
                    self.sci.send(SCI_INDICATORCLEARRANGE, 0, len);
                }
            }

            // ---------------- View ----------------
            VIEW_ALWAYS_ON_TOP => {
                let on = !self.always_on_top;
                self.set_always_on_top(on);
            }
            VIEW_FULLSCREEN => self.window.toggleFullScreen(None),
            VIEW_WRAP => self.toggle_setting(|s| &mut s.word_wrap),
            VIEW_SHOW_WS => self.toggle_setting(|s| &mut s.show_whitespace),
            VIEW_SHOW_EOL => self.toggle_setting(|s| &mut s.show_eol),
            VIEW_SHOW_ALL => {
                let on = !(self.settings.show_whitespace && self.settings.show_eol);
                self.settings.show_whitespace = on;
                self.settings.show_eol = on;
                self.apply_view_settings();
            }
            VIEW_INDENT_GUIDE => self.toggle_setting(|s| &mut s.show_indent_guides),
            VIEW_LINE_NUMBERS => self.toggle_setting(|s| &mut s.show_line_numbers),
            VIEW_BOOKMARK_MARGIN => self.toggle_setting(|s| &mut s.show_bookmark_margin),
            VIEW_FOLD_MARGIN => self.toggle_setting(|s| &mut s.show_fold_margin),
            VIEW_CHANGE_HISTORY => self.toggle_setting(|s| &mut s.show_change_history),
            VIEW_CURRENT_LINE => self.toggle_setting(|s| &mut s.highlight_current_line),
            VIEW_SMART_HIGHLIGHT => self.toggle_setting(|s| &mut s.smart_highlight),
            VIEW_STATUS_BAR => {
                self.settings.show_status_bar = !self.settings.show_status_bar;
                self.layout();
            }
            VIEW_TAB_BAR => {
                self.settings.show_tab_bar = !self.settings.show_tab_bar;
                self.layout();
            }
            VIEW_ZOOM_IN => {
                self.sci.call(SCI_ZOOMIN);
            }
            VIEW_ZOOM_OUT => {
                self.sci.call(SCI_ZOOMOUT);
            }
            VIEW_ZOOM_RESTORE => {
                self.sci.send(SCI_SETZOOM, 0, 0);
            }
            VIEW_FOLD_ALL => {
                self.sci.send(SCI_FOLDALL, SC_FOLDACTION_CONTRACT as usize, 0);
            }
            VIEW_UNFOLD_ALL => {
                self.sci.send(SCI_FOLDALL, SC_FOLDACTION_EXPAND as usize, 0);
            }
            VIEW_FOLD_CURRENT | VIEW_UNFOLD_CURRENT => {
                let s = &self.sci;
                let mut line = s.line_from_pos(s.current_pos()) as isize;
                if s.send(SCI_GETFOLDLEVEL, line as usize, 0) & SC_FOLDLEVELHEADERFLAG as isize == 0 {
                    line = s.send(SCI_GETFOLDPARENT, line as usize, 0);
                }
                if line >= 0 {
                    let action = if id == VIEW_FOLD_CURRENT { SC_FOLDACTION_CONTRACT } else { SC_FOLDACTION_EXPAND };
                    s.send(SCI_FOLDLINE, line as usize, action as isize);
                }
            }
            _ if (VIEW_FOLD_LEVEL_BASE + 1..=VIEW_FOLD_LEVEL_BASE + 8).contains(&id) => {
                self.fold_level((id - VIEW_FOLD_LEVEL_BASE) as isize, true)
            }
            _ if (VIEW_UNFOLD_LEVEL_BASE + 1..=VIEW_UNFOLD_LEVEL_BASE + 8).contains(&id) => {
                self.fold_level((id - VIEW_UNFOLD_LEVEL_BASE) as isize, false)
            }
            VIEW_SUMMARY => self.summary(),
            VIEW_NEXT_TAB => {
                if !self.docs.is_empty() {
                    let n = (self.cur + 1) % self.docs.len();
                    self.switch_to(n);
                }
            }
            VIEW_PREV_TAB => {
                if !self.docs.is_empty() {
                    let n = (self.cur + self.docs.len() - 1) % self.docs.len();
                    self.switch_to(n);
                }
            }
            VIEW_MOVE_TAB_FORWARD => {
                if self.cur + 1 < self.docs.len() {
                    self.move_tab(self.cur, self.cur + 1);
                }
            }
            VIEW_MOVE_TAB_BACKWARD => {
                if self.cur > 0 {
                    self.move_tab(self.cur, self.cur - 1);
                }
            }
            VIEW_EDGE => {
                if let Some(v) = dialogs::prompt(mtm, "Vertical Edge", "Column number (0 to disable):", &self.settings.edge_column.to_string()) {
                    self.settings.edge_column = v.trim().parse().unwrap_or(0);
                    self.apply_view_settings();
                }
            }
            _ if (TAB_BASE..TAB_BASE + 1000).contains(&id) => self.switch_to((id - TAB_BASE) as usize),

            // ---------------- Encoding ----------------
            ENC_ANSI => self.encode_in(TextEncoding::Legacy(encoding_rs::WINDOWS_1252)),
            ENC_UTF8 => self.encode_in(TextEncoding::Utf8),
            ENC_UTF8_BOM => self.encode_in(TextEncoding::Utf8Bom),
            ENC_UTF16BE => self.encode_in(TextEncoding::Utf16BeBom),
            ENC_UTF16LE => self.encode_in(TextEncoding::Utf16LeBom),
            ENC_CONV_ANSI => self.convert_to(TextEncoding::Legacy(encoding_rs::WINDOWS_1252)),
            ENC_CONV_UTF8 => self.convert_to(TextEncoding::Utf8),
            ENC_CONV_UTF8_BOM => self.convert_to(TextEncoding::Utf8Bom),
            ENC_CONV_UTF16BE => self.convert_to(TextEncoding::Utf16BeBom),
            ENC_CONV_UTF16LE => self.convert_to(TextEncoding::Utf16LeBom),
            _ if (CHARSET_BASE..CHARSET_BASE + 1000).contains(&id) => {
                if let Some(e) = crate::menu::charset_by_index((id - CHARSET_BASE) as usize) {
                    self.encode_in(TextEncoding::Legacy(e));
                }
            }
            _ if (CHARSET_CONV_BASE..CHARSET_CONV_BASE + 1000).contains(&id) => {
                if let Some(e) = crate::menu::charset_by_index((id - CHARSET_CONV_BASE) as usize) {
                    self.convert_to(TextEncoding::Legacy(e));
                }
            }

            // ---------------- Language / themes ----------------
            LANG_NONE => self.set_language("normal"),
            _ if (LANG_BASE..LANG_BASE + 1000).contains(&id) => {
                if let Some(l) = langs::menu_langs().get((id - LANG_BASE) as usize) {
                    self.set_language(l.name);
                }
            }
            _ if (THEME_BASE..THEME_BASE + 1000).contains(&id) => {
                let name = if id == THEME_BASE { "Default".to_string() } else { theme_names().get((id - THEME_BASE - 1) as usize).map(|s| s.to_string()).unwrap_or_default() };
                if !name.is_empty() {
                    self.theme = if name == "Default" { Theme::default_theme() } else { Theme::load(&name) };
                    self.settings.theme = name;
                    self.apply_styles();
                    self.apply_theme_chrome();
                }
            }

            // ---------------- Settings ----------------
            SETTINGS_PREFERENCES => {
                let mut st = self.settings.clone();
                if dialogs::preferences(mtm, &mut st) {
                    let lang_changed = st.ui_language != self.settings.ui_language;
                    self.settings = st;
                    if lang_changed {
                        self.apply_ui_language();
                    }
                    let _ = self.settings.save();
                    self.apply_view_settings();
                    for i in 0..self.docs.len() {
                        if i == self.cur {
                            continue;
                        }
                    }
                    let cur = self.cur;
                    self.switch_to(cur);
                    self.sci.send(SCI_SETTABWIDTH, self.settings.tab_width as usize, 0);
                    self.sci.send(SCI_SETUSETABS, (!self.settings.use_spaces) as usize, 0);
                    self.apply_styles();
                    self.apply_theme_chrome();
                }
            }
            SETTINGS_OPEN_CONFIG_DIR => {
                let dir = config::config_dir();
                let _ = std::fs::create_dir_all(&dir);
                let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
                objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url);
            }

            // ---------------- Macro ----------------
            MACRO_START => {
                MACRO.with(|m| {
                    let mut m = m.borrow_mut();
                    m.recording = true;
                    m.steps.clear();
                });
                self.sci.call(SCI_STARTRECORD);
                self.set_status_message("Recording macro…");
            }
            MACRO_STOP => {
                self.sci.call(SCI_STOPRECORD);
                MACRO.with(|m| m.borrow_mut().recording = false);
                self.update_status();
            }
            MACRO_PLAY => self.play_macro(1),
            MACRO_RUN_MULTI => {
                if let Some(v) = dialogs::prompt(mtm, "Run a Macro Multiple Times", "Number of times to run the macro (or \"e\" to run until the end of the file):", "1") {
                    let v = v.trim();
                    if v.eq_ignore_ascii_case("e") {
                        self.play_macro(usize::MAX);
                    } else if let Ok(n) = v.parse::<usize>() {
                        self.play_macro(n);
                    }
                }
            }

            // ---------------- Help ----------------
            HELP_ABOUT => dialogs::info(
                mtm,
                APP_NAME,
                &format!(
                    "{APP_NAME} {}\n\nA macOS port of Notepad++ (8.9.9.1) written in Rust.\n\n\
                     Notepad++ © Don Ho and contributors — GNU General Public License v3.\n\
                     Scintilla {} and Lexilla {} © Neil Hodgson — Historical Permission Notice and Disclaimer.\n\n\
                     This program is free software; you can redistribute it and/or modify it under the terms of the GNU GPL v3 or later.",
                    env!("CARGO_PKG_VERSION"),
                    dotted(include_str!("../vendor/scintilla/version.txt")),
                    dotted(include_str!("../vendor/lexilla/version.txt"))
                ),
            ),
            _ if (900..1000).contains(&id) => self.find_button(id),
            HELP_HOMEPAGE => self.open_url("https://github.com/vunlc/rusty-notepad"),
            HELP_NPP_HOME => self.open_url("https://notepad-plus-plus.org/"),
            _ => self.run_command_ext(id),
        }
        self.refresh_chrome();
    }

    fn toggle_setting(&mut self, f: impl Fn(&mut crate::config::Settings) -> &mut bool) {
        let v = f(&mut self.settings);
        *v = !*v;
        let ch = self.settings.show_change_history;
        self.apply_view_settings();
        if !ch {
            self.sci.send(SCI_SETCHANGEHISTORY, 0, 0);
        }
        self.on_update_ui(true);
    }

    pub fn set_language(&mut self, name: &str) {
        self.docs[self.cur].lang = name.to_string();
        self.apply_language();
        self.plugin_notify(crate::plugins::nppm::NPPN_LANGCHANGED);
    }

    // ---------------------------------------------------------------
    // Line-based transformations
    // ---------------------------------------------------------------

    /// Lines affected by a line operation: the selected lines, or the
    /// whole document (excluding a final empty line) when nothing is
    /// selected.
    fn target_lines(&self) -> (usize, usize, bool) {
        let s = &self.sci;
        let (ss, se) = s.selection();
        if se > ss {
            let first = s.line_from_pos(ss);
            let mut last = s.line_from_pos(se);
            if last > first && s.line_start(last) == se {
                last -= 1;
            }
            (first, last, true)
        } else {
            let mut last = s.line_count().saturating_sub(1);
            if last > 0 && s.line_start(last) == s.line_end(last) {
                last -= 1;
            }
            (0, last, false)
        }
    }

    pub fn transform_lines(&mut self, f: impl FnOnce(Vec<String>, usize) -> Vec<String>, _eol_join: bool) {
        let (first, last, had_sel) = self.target_lines();
        let s = &self.sci;
        let start = s.line_start(first);
        let end = s.line_end(last);
        let text = s.text_range(start, end);
        let lines: Vec<String> = split_lines(&text);
        let new = f(lines, self.settings.tab_width as usize);
        let eol = self.current_doc().eol.as_str();
        let joined = new.join(eol);
        if joined != text {
            s.call(SCI_BEGINUNDOACTION);
            s.replace_range(start, end, &joined);
            s.call(SCI_ENDUNDOACTION);
        }
        if had_sel {
            s.set_sel(start, start + joined.len());
        }
    }

    pub fn line_op(&mut self, op: LineOp) {
        self.transform_lines(|lines, tw| textops::apply_line_op(lines, op, tw), false);
    }

    fn convert_case(&mut self, op: CaseOp) {
        let s = &self.sci;
        let n = s.call(SCI_GETSELECTIONS) as usize;
        s.call(SCI_BEGINUNDOACTION);
        for i in (0..n).rev() {
            let a = s.send(SCI_GETSELECTIONNSTART, i, 0) as usize;
            let b = s.send(SCI_GETSELECTIONNEND, i, 0) as usize;
            if b > a {
                let t = s.text_range(a, b);
                let c = textops::convert_case(&t, op);
                if c != t {
                    s.replace_range(a, b, &c);
                    if n == 1 {
                        s.set_sel(a, a + c.len());
                    }
                }
            }
        }
        s.call(SCI_ENDUNDOACTION);
    }

    fn line_comment(&mut self, id: isize) {
        let lang = self.current_doc().lang.clone();
        let Some(token) = self.langs.get(&lang).and_then(|d| d.comment_line.clone()) else {
            if id == EDIT_TOGGLE_COMMENT || id == EDIT_COMMENT {
                self.block_comment(id != EDIT_UNCOMMENT);
            }
            return;
        };
        let s = &self.sci;
        let (ss, se) = s.selection();
        let first = s.line_from_pos(ss);
        let mut last = s.line_from_pos(se);
        if last > first && s.line_start(last) == se {
            last -= 1;
        }
        let start = s.line_start(first);
        let end = s.line_end(last);
        let lines = split_lines(&s.text_range(start, end));
        let new = match id {
            EDIT_COMMENT => textops::comment_lines(&lines, &token),
            EDIT_UNCOMMENT => textops::uncomment_lines(&lines, &token),
            _ => textops::toggle_line_comment(&lines, &token),
        };
        let joined = new.join(self.current_doc().eol.as_str());
        s.call(SCI_BEGINUNDOACTION);
        s.replace_range(start, end, &joined);
        s.call(SCI_ENDUNDOACTION);
        if se > ss {
            s.set_sel(start, start + joined.len());
        }
    }

    fn block_comment(&mut self, comment: bool) {
        let lang = self.current_doc().lang.clone();
        let def = self.langs.get(&lang);
        let (Some(open), Some(close)) = (def.and_then(|d| d.comment_start.clone()), def.and_then(|d| d.comment_end.clone())) else {
            self.set_status_message("Block comment is not available for this language");
            return;
        };
        let s = &self.sci;
        let (mut ss, mut se) = s.selection();
        if ss == se {
            let line = s.line_from_pos(ss);
            ss = s.line_start(line);
            se = s.line_end(line);
        }
        let text = s.text_range(ss, se);
        s.call(SCI_BEGINUNDOACTION);
        if comment {
            let new = format!("{open}{text}{close}");
            s.replace_range(ss, se, &new);
            s.set_sel(ss, ss + new.len());
        } else {
            let t = text.trim();
            if t.starts_with(&open) && t.ends_with(&close) && t.len() >= open.len() + close.len() {
                let lead = text.len() - text.trim_start().len();
                let inner = &t[open.len()..t.len() - close.len()];
                let new = format!("{}{}{}", &text[..lead], inner, &text[lead + t.len()..]);
                s.replace_range(ss, se, &new);
                s.set_sel(ss, ss + new.len());
            }
        }
        s.call(SCI_ENDUNDOACTION);
    }

    fn convert_eol(&mut self, eol: Eol) {
        self.sci.send(SCI_CONVERTEOLS, eol.sci_mode(), 0);
        self.sci.send(SCI_SETEOLMODE, eol.sci_mode(), 0);
        let d = &mut self.docs[self.cur];
        if d.eol != eol {
            d.eol = eol;
            d.force_dirty = true;
        }
    }

    // ---------------------------------------------------------------
    // Encoding
    // ---------------------------------------------------------------

    /// "Encode in …": reinterpret the file's bytes.
    fn encode_in(&mut self, enc: TextEncoding) {
        let d = self.current_doc();
        if d.encoding == enc {
            return;
        }
        match d.path.clone() {
            Some(p) if p.exists() => {
                if self.is_dirty(self.cur)
                    && dialogs::alert(
                        self.mtm,
                        "Change encoding",
                        "You should save the current modification.\nAll the saved modifications can not be undone.\n\nContinue (and lose the unsaved changes)?",
                        &["Continue", "Cancel"],
                        true,
                    ) != 0
                {
                    return;
                }
                self.reload_current(false, Some(enc));
            }
            _ => {
                // Unsaved document: reinterpret its current bytes.
                let text = self.sci.text();
                let (bytes, _) = crate::encoding::encode(&text, self.current_doc().encoding);
                let decoded = crate::encoding::decode_as(&bytes, enc);
                if decoded.text != text {
                    self.sci.set_text(&decoded.text);
                }
                self.docs[self.cur].encoding = enc;
            }
        }
    }

    /// "Convert to …": keep the text, change the encoding used to save.
    fn convert_to(&mut self, enc: TextEncoding) {
        let d = &mut self.docs[self.cur];
        if d.encoding != enc {
            d.encoding = enc;
            d.force_dirty = true;
        }
    }

    // ---------------------------------------------------------------
    // Misc helpers
    // ---------------------------------------------------------------

    pub fn selection_or_word(&self) -> String {
        let s = &self.sci;
        let (a, b) = s.selection();
        if b > a {
            return s.text_range(a, b);
        }
        let pos = s.current_pos();
        let ws = s.send(SCI_WORDSTARTPOSITION, pos, 1) as usize;
        let we = s.send(SCI_WORDENDPOSITION, pos, 1) as usize;
        if we > ws {
            s.set_sel(ws, we);
            s.text_range(ws, we)
        } else {
            String::new()
        }
    }

    fn column_editor(&mut self) {
        let Some(what) = dialogs::column_editor(self.mtm) else { return };
        let s = &self.sci;
        // Lines and column: rectangular / multi selection, or from the caret
        // line to the end of the document.
        let nsel = s.call(SCI_GETSELECTIONS) as usize;
        let mut targets: Vec<(usize, usize)> = Vec::new(); // (line, column)
        if nsel > 1 || s.call(SCI_GETSELECTIONMODE) == SC_SEL_RECTANGLE as isize {
            let mut col = usize::MAX;
            let mut lines = Vec::new();
            for i in 0..nsel {
                let p = s.send(SCI_GETSELECTIONNSTART, i, 0) as usize;
                let v = s.send(SCI_GETSELECTIONNSTARTVIRTUALSPACE, i, 0) as usize;
                col = col.min(s.send(SCI_GETCOLUMN, p, 0) as usize + v);
                lines.push(s.line_from_pos(p));
            }
            lines.sort_unstable();
            lines.dedup();
            targets = lines.into_iter().map(|l| (l, col)).collect();
        } else {
            let pos = s.current_pos();
            let col = s.send(SCI_GETCOLUMN, pos, 0) as usize;
            let first = s.line_from_pos(pos);
            let mut last = s.line_count().saturating_sub(1);
            if last > first && s.line_start(last) == s.line_end(last) {
                last -= 1;
            }
            for l in first..=last {
                targets.push((l, col));
            }
        }
        let texts: Vec<String> = match what {
            ColumnInsert::Text(t) => vec![t; targets.len()],
            ColumnInsert::Numbers { initial, increment, repeat, leading_zeros, radix } => {
                textops::number_sequence(targets.len(), initial, increment, repeat, radix, leading_zeros)
            }
        };
        s.call(SCI_BEGINUNDOACTION);
        for ((line, col), text) in targets.iter().zip(texts.iter()).rev() {
            let pos = s.send(SCI_FINDCOLUMN, *line, *col as isize) as usize;
            let actual = s.send(SCI_GETCOLUMN, pos, 0) as usize;
            let pad = " ".repeat(col.saturating_sub(actual));
            s.send_str(SCI_INSERTTEXT, pos, &format!("{pad}{text}"));
        }
        s.call(SCI_ENDUNDOACTION);
    }

    fn word_completion(&mut self) {
        let s = &self.sci;
        let pos = s.current_pos();
        let start = s.send(SCI_WORDSTARTPOSITION, pos, 1) as usize;
        if start >= pos {
            return;
        }
        let prefix = s.text_range(start, pos);
        let lower = prefix.to_lowercase();
        let text = s.text();
        let mut words: Vec<String> = text
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| w.len() > prefix.len() && w.to_lowercase().starts_with(&lower))
            .map(|w| w.to_string())
            .collect();
        let lang = self.current_doc().lang.clone();
        if let Some(def) = self.langs.get(&lang) {
            for (_, kws) in &def.keywords {
                words.extend(kws.split_whitespace().filter(|w| w.len() > prefix.len() && w.to_lowercase().starts_with(&lower)).map(|w| w.to_string()));
            }
        }
        words.sort_by_key(|w| w.to_lowercase());
        words.dedup();
        if words.is_empty() {
            return;
        }
        s.send(SCI_AUTOCSETSEPARATOR, '\n' as usize, 0);
        s.send_str(SCI_AUTOCSHOW, prefix.len(), &words.join("\n"));
    }

    fn goto_bookmark(&mut self, next: bool) {
        let s = &self.sci;
        let line = s.line_from_pos(s.current_pos());
        let mask = 1isize << MARK_BOOKMARK;
        let mut target = if next { s.send(SCI_MARKERNEXT, line + 1, mask) } else if line > 0 { s.send(SCI_MARKERPREVIOUS, line - 1, mask) } else { -1 };
        if target < 0 {
            target = if next { s.send(SCI_MARKERNEXT, 0, mask) } else { s.send(SCI_MARKERPREVIOUS, s.line_count(), mask) };
        }
        if target >= 0 {
            s.send(SCI_ENSUREVISIBLEENFORCEPOLICY, target as usize, 0);
            s.send(SCI_GOTOLINE, target as usize, 0);
        }
    }

    fn bookmarked_lines_op(&mut self, id: isize) {
        let s = &self.sci;
        let mask = 1isize << MARK_BOOKMARK;
        let count = s.line_count();
        let is_marked = |l: usize| s.send(SCI_MARKERGET, l, 0) & mask != 0;
        let eol = self.current_doc().eol.as_str().to_string();
        let mut copied = String::new();
        let want_marked = id != SEARCH_BOOKMARK_REMOVE_UNMARKED;
        let lines: Vec<usize> = (0..count).filter(|&l| is_marked(l) == want_marked).collect();
        for &l in &lines {
            copied.push_str(&s.line_text(l));
            copied.push_str(&eol);
        }
        if id == SEARCH_BOOKMARK_COPY || id == SEARCH_BOOKMARK_CUT {
            self.copy_to_clipboard(&copied);
        }
        if id == SEARCH_BOOKMARK_COPY {
            return;
        }
        s.call(SCI_BEGINUNDOACTION);
        for &l in lines.iter().rev() {
            // Drop the marker first so it isn't merged into the next line.
            s.send(SCI_MARKERDELETE, l, MARK_BOOKMARK as isize);
            let start = s.line_start(l);
            let end = if l + 1 < s.line_count() { s.line_start(l + 1) } else { s.line_end(l) };
            s.replace_range(start, end, "");
        }
        s.call(SCI_ENDUNDOACTION);
    }

    fn style_token(&mut self, n: usize) {
        let token = self.selection_or_word();
        if token.is_empty() {
            return;
        }
        let s = &self.sci;
        let text = s.text();
        let opts = SearchOptions { match_case: true, ..Default::default() };
        if let Ok(m) = Matcher::new(&token, &opts) {
            s.send(SCI_SETINDICATORCURRENT, indic_mark_style(n), 0);
            for hit in m.iter(&text, 0, text.len()) {
                s.send(SCI_INDICATORFILLRANGE, hit.start, (hit.end - hit.start) as isize);
            }
        }
    }

    fn fold_level(&mut self, level: isize, fold: bool) {
        let s = &self.sci;
        s.call(SCI_COLOURISE);
        for line in 0..s.line_count() {
            let lv = s.send(SCI_GETFOLDLEVEL, line, 0);
            if lv & SC_FOLDLEVELHEADERFLAG as isize != 0 {
                let depth = (lv & SC_FOLDLEVELNUMBERMASK as isize) - SC_FOLDLEVELBASE as isize;
                if depth == level - 1 {
                    let action = if fold { SC_FOLDACTION_CONTRACT } else { SC_FOLDACTION_EXPAND };
                    s.send(SCI_FOLDLINE, line, action as isize);
                }
            }
        }
    }

    fn summary(&mut self) {
        let d = self.current_doc();
        let s = &self.sci;
        let text = s.text();
        let chars = text.chars().filter(|c| *c != '\r' && *c != '\n').count();
        let words = text.split_whitespace().count();
        let (ss, se) = s.selection();
        let mut info = String::new();
        if let Some(p) = &d.path {
            info.push_str(&format!("Full file path: {}\n", p.display()));
            if let Ok(m) = std::fs::metadata(p) {
                let fmt = |t: std::io::Result<std::time::SystemTime>| {
                    t.ok().map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default()
                };
                info.push_str(&format!("Created: {}\nModified: {}\n", fmt(m.created()), fmt(m.modified())));
            }
            info.push('\n');
        }
        info.push_str(&format!(
            "Characters (without line endings): {}\nWords: {}\nLines: {}\nDocument length: {}\n{} selected characters ({} bytes) in {} ranges",
            chars,
            words,
            s.line_count(),
            s.length(),
            s.send(SCI_COUNTCHARACTERS, ss, se as isize),
            se - ss,
            s.call(SCI_GETSELECTIONS)
        ));
        dialogs::info(self.mtm, "Summary", &info);
    }

    fn rename_current(&mut self) {
        let d = self.current_doc();
        match d.path.clone() {
            None => {
                if let Some(n) = dialogs::prompt(self.mtm, "Rename", "New name:", &d.untitled) {
                    if !n.trim().is_empty() {
                        self.docs[self.cur].untitled = n.trim().to_string();
                    }
                }
            }
            Some(p) => {
                let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                if let Some(n) = dialogs::prompt(self.mtm, "Rename", "New file name:", &name) {
                    let n = n.trim();
                    if n.is_empty() || n == name {
                        return;
                    }
                    let new_path = p.with_file_name(n);
                    if new_path.exists() {
                        dialogs::info(self.mtm, "Rename", "A file with this name already exists.");
                        return;
                    }
                    match std::fs::rename(&p, &new_path) {
                        Ok(()) => {
                            self.docs[self.cur].path = Some(new_path.clone());
                            self.settings.push_recent(&new_path.to_string_lossy());
                        }
                        Err(e) => dialogs::info(self.mtm, "Rename failed", &e.to_string()),
                    }
                }
            }
        }
    }

    fn trash_current(&mut self) {
        let Some(p) = self.current_doc().path.clone() else { return };
        if dialogs::alert(self.mtm, "Move to Trash", &format!("Move \"{}\" to the Trash?", p.display()), &["Move to Trash", "Cancel"], true) != 0 {
            return;
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
        let ok = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, None).is_ok();
        if ok {
            self.sci.call(SCI_SETSAVEPOINT);
            self.docs[self.cur].force_dirty = false;
            let cur = self.cur;
            self.close_doc(cur);
        } else {
            dialogs::info(self.mtm, "Move to Trash", "The file could not be moved to the Trash.");
        }
    }

    fn play_macro(&mut self, times: usize) {
        let steps = MACRO.with(|m| m.borrow().steps.clone());
        self.play_steps(&steps, times);
    }

    /// Replay macro steps `times` times (usize::MAX = until end of file).
    pub(crate) fn play_steps(&mut self, steps: &[MacroStep], times: usize) {
        if steps.is_empty() {
            return;
        }
        self.sci.call(SCI_BEGINUNDOACTION);
        let mut n = 0;
        while n < times {
            let before_pos = self.sci.current_pos();
            let before_len = self.sci.length();
            for step in steps {
                match step {
                    MacroStep::Sci { msg, w, l, text } => {
                        if let Some(t) = text {
                            self.sci.send_str(*msg, *w, t);
                        } else {
                            self.sci.send(*msg, *w, *l);
                        }
                    }
                    MacroStep::Cmd(id) => self.run_command(*id),
                }
            }
            n += 1;
            if times == usize::MAX {
                // "Run until the end of file": stop when nothing moves anymore.
                let pos = self.sci.current_pos();
                if pos >= self.sci.length() || (pos == before_pos && self.sci.length() == before_len) {
                    break;
                }
            }
        }
        self.sci.call(SCI_ENDUNDOACTION);
    }
}

pub fn split_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
            }
            '\n' => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// "569" → "5.6.9" (Scintilla/Lexilla version.txt format).
fn dotted(v: &str) -> String {
    v.trim().chars().map(|c| c.to_string()).collect::<Vec<_>>().join(".")
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_mixed_eols() {
        assert_eq!(split_lines("a\r\nb\nc\rd"), vec!["a", "b", "c", "d"]);
        assert_eq!(split_lines("a\n"), vec!["a", ""]);
        assert_eq!(split_lines(""), vec![""]);
    }

    #[test]
    fn encodes_urls() {
        assert_eq!(url_encode("a b&c"), "a+b%26c");
    }
}
