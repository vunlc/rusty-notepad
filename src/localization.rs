//! Menu translation from Notepad++ nativeLang files — the Rust counterpart
//! of the menu part of PowerEditor/src/localization.cpp
//! (`NativeLangSpeaker::changeMenuLang`, `getNativeLangMenuString`,
//! `getSubMenuEntryName`, `purifyMenuString`).
//!
//! Notepad++ identifies menu items by their IDM_* command number, top-level
//! menus by a `menuId` and submenus by a `subMenuId` (resolved through fixed
//! menu positions). Our macOS menus use our own command ids (src/cmd.rs) and a
//! different layout, so:
//! * commands are mapped through [`CMD_TO_NPP`] (our id → IDM number), plus a
//!   few [`CMD_TO_XML`] fallbacks to other strings of the translation file for
//!   commands that Notepad++ only exposes in its Preferences/Find dialogs;
//! * standard responder-chain items (Undo, Cut, …) are recognised by their
//!   action selector ([`SEL_TO_NPP`]);
//! * top-level menus and submenus are recognised by their original English
//!   item title ([`TOP_MENUS`], [`SUB_MENUS`]).
//!
//! Translated strings are cleaned for macOS: Windows accelerator markers are
//! removed (`&` dropped, `&&` → `&`, CJK-style `(&F)` dropped), `\t…` shortcut
//! suffixes and "(Ctrl+…)" hints are removed, and the trailing ellipsis follows
//! our English title. macOS key equivalents are never touched.
#![allow(dead_code)]

use crate::cmd::*;
use objc2::rc::Weak;
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::NSString;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Our command id → Notepad++ command number (menuCmdID.h IDM_* / resource
/// ids used in nativeLang `<Commands>`). Matched by meaning, not by name.
pub static CMD_TO_NPP: &[(isize, u32)] = &[
    // --- File -----------------------------------------------------------
    (FILE_NEW, 41001),                  // IDM_FILE_NEW
    (FILE_OPEN, 41002),                 // IDM_FILE_OPEN
    (FILE_RELOAD, 41014),               // IDM_FILE_RELOAD
    (FILE_SAVE, 41006),                 // IDM_FILE_SAVE
    (FILE_SAVEAS, 41008),               // IDM_FILE_SAVEAS
    (FILE_SAVECOPYAS, 41015),           // IDM_FILE_SAVECOPYAS
    (FILE_SAVEALL, 41007),              // IDM_FILE_SAVEALL
    (FILE_RENAME, 41017),               // IDM_FILE_RENAME
    (FILE_CLOSE, 41003),                // IDM_FILE_CLOSE
    (FILE_CLOSEALL, 41004),             // IDM_FILE_CLOSEALL
    (FILE_CLOSEALL_BUT_CURRENT, 41005), // IDM_FILE_CLOSEALL_BUT_CURRENT
    (FILE_CLOSEALL_TOLEFT, 41009),      // IDM_FILE_CLOSEALL_TOLEFT
    (FILE_CLOSEALL_TORIGHT, 41018),     // IDM_FILE_CLOSEALL_TORIGHT
    (FILE_CLOSEALL_UNCHANGED, 41024),   // IDM_FILE_CLOSEALL_UNCHANGED
    (FILE_RESTORE_CLOSED, 41021),       // IDM_FILE_RESTORELASTCLOSEDFILE
    (FILE_OPEN_ALL_RECENT, 42040),      // IDM_OPEN_ALL_RECENT_FILE
    (FILE_CLEAR_RECENT, 42041),         // IDM_CLEAN_RECENT_FILE_LIST
    (FILE_REVEAL_IN_FINDER, 41019),     // IDM_FILE_OPEN_FOLDER ("Explorer" — not retitled, see WINDOWS_ONLY_LABELS)
    (FILE_LOAD_SESSION, 41012),         // IDM_FILE_LOADSESSION
    (FILE_SAVE_SESSION, 41013),         // IDM_FILE_SAVESESSION
    (FILE_DELETE, 41016),               // IDM_FILE_DELETE ("Move to Recycle Bin")
    (FILE_OPEN_FOLDER_TERMINAL, 41020), // IDM_FILE_OPEN_CMD ("cmd" — not retitled, see WINDOWS_ONLY_LABELS)
    // --- Edit -----------------------------------------------------------
    (EDIT_DUP_LINE, 42010),              // IDM_EDIT_DUP_LINE
    (EDIT_MOVE_UP, 42014),               // IDM_EDIT_LINE_UP
    (EDIT_MOVE_DOWN, 42015),             // IDM_EDIT_LINE_DOWN
    (EDIT_JOIN_LINES, 42013),            // IDM_EDIT_JOIN_LINES
    (EDIT_SPLIT_LINES, 42012),           // IDM_EDIT_SPLIT_LINES
    (EDIT_TRANSPOSE, 42011),             // IDM_EDIT_TRANSPOSE_LINE (no menu entry in Notepad++)
    (EDIT_BLANK_ABOVE, 42057),           // IDM_EDIT_BLANKLINEABOVECURRENT
    (EDIT_BLANK_BELOW, 42058),           // IDM_EDIT_BLANKLINEBELOWCURRENT
    (EDIT_REMOVE_DUP, 42079),            // IDM_EDIT_REMOVE_ANY_DUP_LINES
    (EDIT_REMOVE_CONSEC_DUP, 42077),     // IDM_EDIT_REMOVE_CONSECUTIVE_DUP_LINES
    (EDIT_REMOVE_EMPTY, 42055),          // IDM_EDIT_REMOVEEMPTYLINES
    (EDIT_REMOVE_EMPTY_BLANK, 42056),    // IDM_EDIT_REMOVEEMPTYLINESWITHBLANK
    (EDIT_SORT_LEX_ASC, 42059),          // IDM_EDIT_SORTLINES_LEXICOGRAPHIC_ASCENDING
    (EDIT_SORT_LEX_DESC, 42060),         // IDM_EDIT_SORTLINES_LEXICOGRAPHIC_DESCENDING
    (EDIT_SORT_LEXCI_ASC, 42080),        // IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_ASCENDING
    (EDIT_SORT_LEXCI_DESC, 42081),       // IDM_EDIT_SORTLINES_LEXICO_CASE_INSENS_DESCENDING
    (EDIT_SORT_INT_ASC, 42061),          // IDM_EDIT_SORTLINES_INTEGER_ASCENDING
    (EDIT_SORT_INT_DESC, 42062),         // IDM_EDIT_SORTLINES_INTEGER_DESCENDING
    (EDIT_SORT_DECDOT_ASC, 42065),       // IDM_EDIT_SORTLINES_DECIMALDOT_ASCENDING
    (EDIT_SORT_DECDOT_DESC, 42066),      // IDM_EDIT_SORTLINES_DECIMALDOT_DESCENDING
    (EDIT_SORT_DECCOMMA_ASC, 42063),     // IDM_EDIT_SORTLINES_DECIMALCOMMA_ASCENDING
    (EDIT_SORT_DECCOMMA_DESC, 42064),    // IDM_EDIT_SORTLINES_DECIMALCOMMA_DESCENDING
    (EDIT_SORT_REVERSE, 42083),          // IDM_EDIT_SORTLINES_REVERSE_ORDER
    (EDIT_SORT_RANDOM, 42078),           // IDM_EDIT_SORTLINES_RANDOMLY
    (EDIT_UPPER, 42016),                 // IDM_EDIT_UPPERCASE
    (EDIT_LOWER, 42017),                 // IDM_EDIT_LOWERCASE
    (EDIT_PROPER, 42067),                // IDM_EDIT_PROPERCASE_FORCE
    (EDIT_PROPER_BLEND, 42068),          // IDM_EDIT_PROPERCASE_BLEND
    (EDIT_SENTENCE, 42069),              // IDM_EDIT_SENTENCECASE_FORCE
    (EDIT_SENTENCE_BLEND, 42070),        // IDM_EDIT_SENTENCECASE_BLEND
    (EDIT_INVERT, 42071),                // IDM_EDIT_INVERTCASE
    (EDIT_RANDOM_CASE, 42072),           // IDM_EDIT_RANDOMCASE
    (EDIT_TOGGLE_COMMENT, 42022),        // IDM_EDIT_BLOCK_COMMENT ("Toggle Single Line Comment")
    (EDIT_COMMENT, 42035),               // IDM_EDIT_BLOCK_COMMENT_SET ("Single Line Comment")
    (EDIT_UNCOMMENT, 42036),             // IDM_EDIT_BLOCK_UNCOMMENT ("Single Line Uncomment")
    (EDIT_BLOCK_COMMENT, 42023),         // IDM_EDIT_STREAM_COMMENT ("Block Comment")
    (EDIT_BLOCK_UNCOMMENT, 42047),       // IDM_EDIT_STREAM_UNCOMMENT ("Block Uncomment")
    (EDIT_TRIM_TRAILING, 42024),         // IDM_EDIT_TRIMTRAILING
    (EDIT_TRIM_LEADING, 42042),          // IDM_EDIT_TRIMLINEHEAD
    (EDIT_TRIM_BOTH, 42043),             // IDM_EDIT_TRIM_BOTH
    (EDIT_EOL_TO_SPACE, 42044),          // IDM_EDIT_EOL2WS
    (EDIT_TRIM_ALL_EOL_TO_SPACE, 42045), // IDM_EDIT_TRIMALL
    (EDIT_TAB_TO_SPACE, 42046),          // IDM_EDIT_TAB2SW
    (EDIT_SPACE_TO_TAB_ALL, 42054),      // IDM_EDIT_SW2TAB_ALL
    (EDIT_SPACE_TO_TAB_LEADING, 42053),  // IDM_EDIT_SW2TAB_LEADING
    (EDIT_EOL_CRLF, 45001),              // IDM_FORMAT_TODOS
    (EDIT_EOL_LF, 45002),                // IDM_FORMAT_TOUNIX
    (EDIT_EOL_CR, 45003),                // IDM_FORMAT_TOMAC
    (EDIT_INDENT, 42008),                // IDM_EDIT_INS_TAB
    (EDIT_UNINDENT, 42009),              // IDM_EDIT_RMV_TAB
    (EDIT_INSERT_DATETIME_SHORT, 42084), // IDM_EDIT_INSERT_DATETIME_SHORT
    (EDIT_INSERT_DATETIME_LONG, 42085),  // IDM_EDIT_INSERT_DATETIME_LONG
    (EDIT_INSERT_DATETIME_CUSTOM, 42086), // IDM_EDIT_INSERT_DATETIME_CUSTOMIZED
    (EDIT_COPY_FULLPATH, 42029),         // IDM_EDIT_FULLPATHTOCLIP
    (EDIT_COPY_FILENAME, 42030),         // IDM_EDIT_FILENAMETOCLIP
    (EDIT_COPY_DIRPATH, 42031),          // IDM_EDIT_CURRENTDIRTOCLIP
    (EDIT_COLUMN_EDITOR, 42034),         // IDM_EDIT_COLUMNMODE ("Column Editor...")
    (EDIT_SET_READONLY, 42028),          // IDM_EDIT_TOGGLEREADONLY
    (EDIT_WORD_COMPLETION, 50001),       // IDM_EDIT_AUTOCOMPLETE_CURRENTFILE (resource.h, "Word Completion")
    (EDIT_SEARCH_ON_INTERNET, 42075),    // IDM_EDIT_SEARCHONINTERNET
    (EDIT_OPEN_SELECTED_FILE, 42073),    // IDM_EDIT_OPENSELECTEDFILETOEDIT
    (EDIT_SELECT_BETWEEN_BRACES, 43053), // IDM_SEARCH_SELECTMATCHINGBRACES
    // --- Search ---------------------------------------------------------
    (SEARCH_FIND, 43001),              // IDM_SEARCH_FIND
    (SEARCH_REPLACE, 43003),           // IDM_SEARCH_REPLACE
    (SEARCH_FIND_IN_FILES, 43013),     // IDM_SEARCH_FINDINFILES
    (SEARCH_MARK, 43054),              // IDM_SEARCH_MARK
    (SEARCH_FIND_NEXT, 43002),         // IDM_SEARCH_FINDNEXT
    (SEARCH_FIND_PREV, 43010),         // IDM_SEARCH_FINDPREV
    (SEARCH_SELECT_FIND_NEXT, 43048),  // IDM_SEARCH_SETANDFINDNEXT
    (SEARCH_SELECT_FIND_PREV, 43049),  // IDM_SEARCH_SETANDFINDPREV
    (SEARCH_GOTO, 43004),              // IDM_SEARCH_GOTOLINE
    (SEARCH_GOTO_BRACE, 43009),        // IDM_SEARCH_GOTOMATCHINGBRACE
    (SEARCH_TOGGLE_RESULTS, 43045),    // IDM_FOCUS_ON_FOUND_RESULTS ("Search Results Window")
    (SEARCH_NEXT_RESULT, 43046),       // IDM_SEARCH_GOTONEXTFOUND
    (SEARCH_PREV_RESULT, 43047),       // IDM_SEARCH_GOTOPREVFOUND
    (SEARCH_BOOKMARK_TOGGLE, 43005),   // IDM_SEARCH_TOGGLE_BOOKMARK
    (SEARCH_BOOKMARK_NEXT, 43006),     // IDM_SEARCH_NEXT_BOOKMARK
    (SEARCH_BOOKMARK_PREV, 43007),     // IDM_SEARCH_PREV_BOOKMARK
    (SEARCH_BOOKMARK_CLEAR, 43008),    // IDM_SEARCH_CLEAR_BOOKMARKS
    (SEARCH_BOOKMARK_CUT, 43018),      // IDM_SEARCH_CUTMARKEDLINES
    (SEARCH_BOOKMARK_COPY, 43019),     // IDM_SEARCH_COPYMARKEDLINES
    (SEARCH_BOOKMARK_REMOVE, 43021),   // IDM_SEARCH_DELETEMARKEDLINES
    (SEARCH_BOOKMARK_REMOVE_UNMARKED, 43051), // IDM_SEARCH_DELETEUNMARKEDLINES
    (SEARCH_BOOKMARK_INVERSE, 43050),  // IDM_SEARCH_INVERSEMARKS
    (SEARCH_MARK_STYLE_BASE + 1, 43022), // IDM_SEARCH_MARKALLEXT1
    (SEARCH_MARK_STYLE_BASE + 2, 43024), // IDM_SEARCH_MARKALLEXT2
    (SEARCH_MARK_STYLE_BASE + 3, 43026), // IDM_SEARCH_MARKALLEXT3
    (SEARCH_MARK_STYLE_BASE + 4, 43028), // IDM_SEARCH_MARKALLEXT4
    (SEARCH_MARK_STYLE_BASE + 5, 43030), // IDM_SEARCH_MARKALLEXT5
    (SEARCH_CLEAR_STYLE_BASE, 43032),    // IDM_SEARCH_CLEARALLMARKS ("Clear All Styles")
    (SEARCH_CLEAR_STYLE_BASE + 1, 43023), // IDM_SEARCH_UNMARKALLEXT1
    (SEARCH_CLEAR_STYLE_BASE + 2, 43025), // IDM_SEARCH_UNMARKALLEXT2
    (SEARCH_CLEAR_STYLE_BASE + 3, 43027), // IDM_SEARCH_UNMARKALLEXT3
    (SEARCH_CLEAR_STYLE_BASE + 4, 43029), // IDM_SEARCH_UNMARKALLEXT4
    (SEARCH_CLEAR_STYLE_BASE + 5, 43031), // IDM_SEARCH_UNMARKALLEXT5
    // --- View -----------------------------------------------------------
    (VIEW_ALWAYS_ON_TOP, 44034),     // IDM_VIEW_ALWAYSONTOP
    (VIEW_WRAP, 44022),              // IDM_VIEW_WRAP
    (VIEW_SHOW_WS, 44025),           // IDM_VIEW_TAB_SPACE
    (VIEW_SHOW_EOL, 44026),          // IDM_VIEW_EOL
    (VIEW_SHOW_ALL, 44019),          // IDM_VIEW_ALL_CHARACTERS
    (VIEW_INDENT_GUIDE, 44020),      // IDM_VIEW_INDENT_GUIDE
    (VIEW_ZOOM_IN, 44023),           // IDM_VIEW_ZOOMIN
    (VIEW_ZOOM_OUT, 44024),          // IDM_VIEW_ZOOMOUT
    (VIEW_ZOOM_RESTORE, 44033),      // IDM_VIEW_ZOOMRESTORE
    (VIEW_FOLD_ALL, 44010),          // IDM_VIEW_FOLDALL
    (VIEW_UNFOLD_ALL, 44029),        // IDM_VIEW_UNFOLDALL
    (VIEW_FOLD_CURRENT, 44030),      // IDM_VIEW_FOLD_CURRENT
    (VIEW_UNFOLD_CURRENT, 44031),    // IDM_VIEW_UNFOLD_CURRENT
    (VIEW_SUMMARY, 44049),           // IDM_VIEW_SUMMARY
    (VIEW_NEXT_TAB, 44095),          // IDM_VIEW_TAB_NEXT
    (VIEW_PREV_TAB, 44096),          // IDM_VIEW_TAB_PREV
    (VIEW_MOVE_TAB_FORWARD, 44098),  // IDM_VIEW_TAB_MOVEFORWARD
    (VIEW_MOVE_TAB_BACKWARD, 44099), // IDM_VIEW_TAB_MOVEBACKWARD
    (VIEW_FULLSCREEN, 44032),        // IDM_VIEW_FULLSCREENTOGGLE
    // Fold / unfold level 1..8 (titles are plain digits; no translation exists)
    (VIEW_FOLD_LEVEL_BASE + 1, 44051),
    (VIEW_FOLD_LEVEL_BASE + 2, 44052),
    (VIEW_FOLD_LEVEL_BASE + 3, 44053),
    (VIEW_FOLD_LEVEL_BASE + 4, 44054),
    (VIEW_FOLD_LEVEL_BASE + 5, 44055),
    (VIEW_FOLD_LEVEL_BASE + 6, 44056),
    (VIEW_FOLD_LEVEL_BASE + 7, 44057),
    (VIEW_FOLD_LEVEL_BASE + 8, 44058),
    (VIEW_UNFOLD_LEVEL_BASE + 1, 44061),
    (VIEW_UNFOLD_LEVEL_BASE + 2, 44062),
    (VIEW_UNFOLD_LEVEL_BASE + 3, 44063),
    (VIEW_UNFOLD_LEVEL_BASE + 4, 44064),
    (VIEW_UNFOLD_LEVEL_BASE + 5, 44065),
    (VIEW_UNFOLD_LEVEL_BASE + 6, 44066),
    (VIEW_UNFOLD_LEVEL_BASE + 7, 44067),
    (VIEW_UNFOLD_LEVEL_BASE + 8, 44068),
    // --- Encoding -------------------------------------------------------
    (ENC_ANSI, 45004),          // IDM_FORMAT_ANSI
    (ENC_UTF8, 45008),          // IDM_FORMAT_AS_UTF_8 ("UTF-8")
    (ENC_UTF8_BOM, 45005),      // IDM_FORMAT_UTF_8 ("UTF-8-BOM")
    (ENC_UTF16BE, 45006),       // IDM_FORMAT_UTF_16BE
    (ENC_UTF16LE, 45007),       // IDM_FORMAT_UTF_16LE
    (ENC_CONV_ANSI, 45009),     // IDM_FORMAT_CONV2_ANSI
    (ENC_CONV_UTF8, 45010),     // IDM_FORMAT_CONV2_AS_UTF_8
    (ENC_CONV_UTF8_BOM, 45011), // IDM_FORMAT_CONV2_UTF_8
    (ENC_CONV_UTF16BE, 45012),  // IDM_FORMAT_CONV2_UTF_16BE
    (ENC_CONV_UTF16LE, 45013),  // IDM_FORMAT_CONV2_UTF_16LE
    // --- Language / Settings / Macro / Help ------------------------------
    (LANG_NONE, 46016),            // IDM_LANG_TEXT ("None (Normal Text)")
    (SETTINGS_PREFERENCES, 48011), // IDM_SETTING_PREFERENCE
    (MACRO_START, 42018),          // IDM_MACRO_STARTRECORDINGMACRO
    (MACRO_STOP, 42019),           // IDM_MACRO_STOPRECORDINGMACRO
    (MACRO_PLAY, 42021),           // IDM_MACRO_PLAYBACKRECORDEDMACRO
    (MACRO_RUN_MULTI, 42032),      // IDM_MACRO_RUNMULTIMACRODLG
    (HELP_ABOUT, 47000),           // IDM_ABOUT ("About Notepad++", rebranded)
    (HELP_NPP_HOME, 47001),        // IDM_HOMESWEETHOME (notepad-plus-plus.org)
    (HELP_HOMEPAGE, 47002),        // IDM_PROJECTPAGE ("Notepad++ Project Page", rebranded)
    // --- Commands added with the remaining Notepad++ features -----------
    (FILE_OPEN_FOLDER_AS_WS, 41022),
    (FILE_CONTAINING_FOLDER_AS_WS, 41025),
    (FILE_OPEN_DEFAULT_VIEWER, 41023),
    (FILE_CLOSEALL_BUT_PINNED, 41026),
    (FILE_PRINT, 41010),
    (FILE_PRINT_NOW, 1001),
    (EDIT_BEGIN_END_SELECT, 42020),
    (EDIT_BEGIN_END_SELECT_COLUMN, 42089),
    (EDIT_COPY_ALL_NAMES, 42087),
    (EDIT_COPY_ALL_PATHS, 42088),
    (EDIT_SORT_LOCALE_ASC, 42100),
    (EDIT_SORT_LOCALE_DESC, 42101),
    (EDIT_SORT_LEN_ASC, 42104),
    (EDIT_SORT_LEN_DESC, 42105),
    (EDIT_FUNC_COMPLETION, 50000),
    (EDIT_PARAM_HINT, 50002),
    (EDIT_PARAM_PREV, 50010),
    (EDIT_PARAM_NEXT, 50011),
    (EDIT_PATH_COMPLETION, 50006),
    (EDIT_PASTE_HTML, 42038),
    (EDIT_PASTE_RTF, 42039),
    (EDIT_COPY_BINARY, 42048),
    (EDIT_CUT_BINARY, 42049),
    (EDIT_PASTE_BINARY, 42050),
    (EDIT_REDACT, 42106),
    (EDIT_CHANGE_SEARCH_ENGINE, 42076),
    (EDIT_MULTISEL_ALL_BASE, 42090),
    (EDIT_MULTISEL_ALL_BASE + 1, 42091),
    (EDIT_MULTISEL_ALL_BASE + 2, 42092),
    (EDIT_MULTISEL_ALL_BASE + 3, 42093),
    (EDIT_MULTISEL_NEXT_BASE, 42094),
    (EDIT_MULTISEL_NEXT_BASE + 1, 42095),
    (EDIT_MULTISEL_NEXT_BASE + 2, 42096),
    (EDIT_MULTISEL_NEXT_BASE + 3, 42097),
    (EDIT_MULTISEL_UNDO, 42098),
    (EDIT_MULTISEL_SKIP, 42099),
    (EDIT_COLUMN_MODE_TIP, 42037),
    (EDIT_CHAR_PANEL, 42051),
    (EDIT_CLIPBOARD_HISTORY, 42052),
    (EDIT_READONLY_ALL, 42102),
    (EDIT_CLEAR_READONLY_ALL, 42103),
    (EDIT_SYSTEM_READONLY, 42033),
    (SEARCH_VOLATILE_NEXT, 43014),
    (SEARCH_VOLATILE_PREV, 43015),
    (SEARCH_INCREMENTAL, 43011),
    (SEARCH_CHANGED_NEXT, 43067),
    (SEARCH_CHANGED_PREV, 43068),
    (SEARCH_CLEAR_CHANGE_HISTORY, 43069),
    (SEARCH_BOOKMARK_PASTE, 43020),
    (SEARCH_FIND_CHAR_RANGE, 43052),
    (SEARCH_MARK_ONE_BASE + 1, 43062),
    (SEARCH_MARK_ONE_BASE + 2, 43063),
    (SEARCH_MARK_ONE_BASE + 3, 43064),
    (SEARCH_MARK_ONE_BASE + 4, 43065),
    (SEARCH_MARK_ONE_BASE + 5, 43066),
    (SEARCH_JUMP_UP_BASE, 43038),
    (SEARCH_JUMP_UP_BASE + 1, 43033),
    (SEARCH_JUMP_UP_BASE + 2, 43034),
    (SEARCH_JUMP_UP_BASE + 3, 43035),
    (SEARCH_JUMP_UP_BASE + 4, 43036),
    (SEARCH_JUMP_UP_BASE + 5, 43037),
    (SEARCH_JUMP_DOWN_BASE, 43044),
    (SEARCH_JUMP_DOWN_BASE + 1, 43039),
    (SEARCH_JUMP_DOWN_BASE + 2, 43040),
    (SEARCH_JUMP_DOWN_BASE + 3, 43041),
    (SEARCH_JUMP_DOWN_BASE + 4, 43042),
    (SEARCH_JUMP_DOWN_BASE + 5, 43043),
    (SEARCH_COPY_STYLED_BASE, 43060),
    (SEARCH_COPY_STYLED_BASE + 1, 43055),
    (SEARCH_COPY_STYLED_BASE + 2, 43056),
    (SEARCH_COPY_STYLED_BASE + 3, 43057),
    (SEARCH_COPY_STYLED_BASE + 4, 43058),
    (SEARCH_COPY_STYLED_BASE + 5, 43059),
    (SEARCH_COPY_STYLED_BASE + 6, 43061),
    (VIEW_POSTIT, 44009),
    (VIEW_DISTRACTION_FREE, 44011),
    (VIEW_PANEL_BASE, 44084),
    (VIEW_PANEL_BASE + 1, 44080),
    (VIEW_PANEL_BASE + 2, 44070),
    (VIEW_PANEL_BASE + 3, 44085),
    (VIEW_PANEL_BASE + 4, 44081),
    (VIEW_PANEL_BASE + 5, 44082),
    (VIEW_PANEL_BASE + 6, 44083),
    (VIEW_SHOW_NPC, 44130),
    (VIEW_SHOW_CC, 44131),
    (VIEW_WRAP_SYMBOL, 44041),
    (VIEW_ZOOM_SYNC, 44027),
    (VIEW_MOVE_OTHER, 10001),
    (VIEW_CLONE_OTHER, 10002),
    (VIEW_MOVE_NEW_INSTANCE, 10003),
    (VIEW_OPEN_NEW_INSTANCE, 10004),
    (VIEW_TAB_N_BASE + 1, 44086),
    (VIEW_TAB_N_BASE + 2, 44087),
    (VIEW_TAB_N_BASE + 3, 44088),
    (VIEW_TAB_N_BASE + 4, 44089),
    (VIEW_TAB_N_BASE + 5, 44090),
    (VIEW_TAB_N_BASE + 6, 44091),
    (VIEW_TAB_N_BASE + 7, 44092),
    (VIEW_TAB_N_BASE + 8, 44093),
    (VIEW_TAB_N_BASE + 9, 44094),
    (VIEW_TAB_MOVE_START, 44116),
    (VIEW_TAB_MOVE_END, 44117),
    (VIEW_TAB_COLOR_BASE, 44110),
    (VIEW_TAB_COLOR_BASE + 1, 44111),
    (VIEW_TAB_COLOR_BASE + 2, 44112),
    (VIEW_TAB_COLOR_BASE + 3, 44113),
    (VIEW_TAB_COLOR_BASE + 4, 44114),
    (VIEW_TAB_COLOR_BASE + 5, 44115),
    (VIEW_FOCUS_OTHER, 44072),
    (VIEW_HIDE_LINES, 44042),
    (VIEW_SYNC_V, 44035),
    (VIEW_SYNC_H, 44036),
    (VIEW_RTL, 42026),
    (VIEW_LTR, 42027),
    (VIEW_MONITOR, 44097),
    (SETTINGS_STYLE_CONFIG, 46001),
    (SETTINGS_SHORTCUT_MAPPER, 48009),
    (SETTINGS_IMPORT_PLUGIN, 48005),
    (SETTINGS_IMPORT_THEME, 48006),
    (SETTINGS_EDIT_CONTEXT_MENU, 48018),
    (SETTINGS_UDL, 46250),
    (SETTINGS_OPEN_PLUGINS_DIR, 48014),
    (LANG_UDL_FOLDER, 46300),
    (MACRO_SAVE, 42025),
    (HELP_CMDLINE, 47010),
    (HELP_MANUAL, 47003),
    (HELP_FORUM, 47004),
    (HELP_DEBUG_INFO, 47012),
    (TOOL_HASH_BASE, 48501),
    (TOOL_HASH_BASE + 1, 48502),
    (TOOL_HASH_BASE + 2, 48503),
    (TOOL_HASH_BASE + 3, 48507),
    (TOOL_HASH_BASE + 4, 48508),
    (TOOL_HASH_BASE + 5, 48509),
    (TOOL_HASH_BASE + 6, 48504),
    (TOOL_HASH_BASE + 7, 48505),
    (TOOL_HASH_BASE + 8, 48506),
    (TOOL_HASH_BASE + 9, 48510),
    (TOOL_HASH_BASE + 10, 48511),
    (TOOL_HASH_BASE + 11, 48512),
    (RUN_RUN, 49000),
    (RUN_MANAGE, 48017),
];

/// Commands with a Notepad++ equivalent whose Notepad++ label names a
/// Windows-only thing ("Explorer", "cmd"); their English macOS title is kept.
pub static WINDOWS_ONLY_LABELS: &[isize] = &[FILE_REVEAL_IN_FINDER, FILE_OPEN_FOLDER_TERMINAL];

/// Commands whose translated label says "Notepad++" where ours says
/// "Rusty Notepad".
static REBRANDED: &[isize] = &[HELP_ABOUT, HELP_HOMEPAGE];

/// Commands without a Notepad++ menu command whose meaning matches another
/// string of the translation file (Preferences / Find dialog, sub-menu names).
/// Paths use the syntax of [`Translation::get`].
pub static CMD_TO_XML: &[(isize, &str)] = &[
    (SEARCH_CLEAR_ALL_MARKS, "Dialog/Find/1633"),                      // "Clear all marks"
    (VIEW_LINE_NUMBERS, "Dialog/Preference/MarginsBorderEdge/6291"),   // "Line Number"
    (VIEW_BOOKMARK_MARGIN, "Dialog/Preference/MarginsBorderEdge/6207"), // "Display bookmark"
    (VIEW_CHANGE_HISTORY, "Dialog/Preference/MarginsBorderEdge/6295"), // "Change History"
    (VIEW_CURRENT_LINE, "Dialog/Preference/Scintillas/6651"),          // "Current Line Indicator"
    (VIEW_STATUS_BAR, "Dialog/Preference/Global/6133"),                // "Status Bar"
    (VIEW_TAB_BAR, "Dialog/Preference/Tabbar/@title"),                 // "Tab Bar"
    (VIEW_SMART_HIGHLIGHT, "Dialog/Preference/Highlighting/6333"),     // "Smart Highlighting"
    (VIEW_EDGE, "Dialog/Preference/MarginsBorderEdge/6211"),           // "Vertical Edge Settings"
];

/// Standard responder-chain items (tag 0) → Notepad++ command number.
pub static SEL_TO_NPP: &[(&str, u32)] = &[
    ("undo:", 42003),      // IDM_EDIT_UNDO
    ("redo:", 42004),      // IDM_EDIT_REDO
    ("cut:", 42001),       // IDM_EDIT_CUT
    ("copy:", 42002),      // IDM_EDIT_COPY
    ("paste:", 42005),     // IDM_EDIT_PASTE
    ("delete:", 42006),    // IDM_EDIT_DELETE
    ("selectAll:", 42007), // IDM_EDIT_SELECTALL
];

/// Encoding ▸ Character sets items (CHARSET_BASE / CHARSET_CONV_BASE family)
/// that Notepad++ translates, by English title.
pub static CHARSET_TO_NPP: &[(&str, u32)] = &[
    ("Big5 (Traditional)", 45060),  // IDM_FORMAT_BIG5
    ("GB2312 (Simplified)", 45061), // IDM_FORMAT_GB2312
    ("OEM 860: Portuguese", 45053), // IDM_FORMAT_DOS_860
    ("OEM 861: Icelandic", 45054),  // IDM_FORMAT_DOS_861
    ("OEM 863: French", 45056),     // IDM_FORMAT_DOS_863
    ("OEM 865: Nordic", 45057),     // IDM_FORMAT_DOS_865
];

/// English title of a top-level menu → nativeLang `menuId`.
pub static TOP_MENUS: &[(&str, &str)] = &[
    ("File", "file"),
    ("Edit", "edit"),
    ("Search", "search"),
    ("View", "view"),
    ("Encoding", "encoding"),
    ("Language", "language"),
    ("Settings", "settings"),
    ("Tools", "tools"),
    ("Macro", "macro"),
    ("Run", "run"),
    ("Plugins", "Plugins"),
    ("Window", "Window"),
];

/// English title of a submenu item → nativeLang `subMenuId`. Includes our
/// titles and Notepad++'s English names (for menus that may be added later).
pub static SUB_MENUS: &[(&str, &str)] = &[
    ("Open Containing Folder", "file-openFolder"),
    ("Close Multiple Documents", "file-closeMore"),
    ("Open Recent", "file-recentFiles"),
    ("Recent Files", "file-recentFiles"),
    ("Insert", "edit-insert"),
    ("Copy to Clipboard", "edit-copyToClipboard"),
    ("Indent", "edit-indent"),
    ("Convert Case to", "edit-convertCaseTo"),
    ("Line Operations", "edit-lineOperations"),
    ("Comment/Uncomment", "edit-comment"),
    ("Auto-Completion", "edit-autoCompletion"),
    ("EOL Conversion", "edit-eolConversion"),
    ("Blank Operations", "edit-blankOperations"),
    ("Paste Special", "edit-pasteSpecial"),
    ("On Selection", "edit-onSelection"),
    ("Multi-select ALL", "edit-multiSelectALL"),
    ("Multi-select Next", "edit-multiSelectNext"),
    ("Change History", "search-changeHistory"),
    ("Style All Occurrences of Token", "search-markAll"),
    ("Style One Token", "search-markOne"),
    ("Clear Style", "search-unmarkAll"),
    ("Jump Up", "search-jumpUp"),
    ("Jump Down", "search-jumpDown"),
    ("Copy Styled Text", "search-copyStyledText"),
    ("Bookmark", "search-bookmark"),
    ("View Current File in", "view-currentFileIn"),
    ("Show Symbol", "view-showSymbol"),
    ("Zoom", "view-zoom"),
    ("Move/Clone Current Document", "view-moveCloneDocument"),
    ("Tab", "view-tab"),
    ("Collapse Level", "view-collapseLevel"),
    ("Fold Level", "view-collapseLevel"),
    ("Uncollapse Level", "view-uncollapseLevel"),
    ("Unfold Level", "view-uncollapseLevel"),
    ("Project", "view-project"),
    ("Character sets", "encoding-characterSets"),
    ("Character Set", "encoding-characterSets"),
    ("Arabic", "encoding-arabic"),
    ("Baltic", "encoding-baltic"),
    ("Celtic", "encoding-celtic"),
    ("Cyrillic", "encoding-cyrillic"),
    ("Central European", "encoding-centralEuropean"),
    ("Chinese", "encoding-chinese"),
    ("Eastern European", "encoding-easternEuropean"),
    ("Greek", "encoding-greek"),
    ("Hebrew", "encoding-hebrew"),
    ("Japanese", "encoding-japanese"),
    ("Korean", "encoding-korean"),
    ("North European", "encoding-northEuropean"),
    ("Thai", "encoding-thai"),
    ("Turkish", "encoding-turkish"),
    ("Western European", "encoding-westernEuropean"),
    ("Vietnamese", "encoding-vietnamese"),
    ("User Defined Language", "language-userDefinedLanguage"),
    ("Import", "settings-import"),
    ("MD5", "tools-md5"),
    ("SHA-1", "tools-sha1"),
    ("SHA-256", "tools-sha256"),
    ("SHA-512", "tools-sha512"),
    ("Sort By", "window-sortby"),
];

pub fn npp_id(our_cmd: isize) -> Option<u32> {
    CMD_TO_NPP.iter().find(|(c, _)| *c == our_cmd).map(|(_, n)| *n)
}

fn top_menu_id(english: &str) -> Option<&'static str> {
    TOP_MENUS.iter().find(|(t, _)| *t == english).map(|(_, id)| *id)
}

fn sub_menu_id(english: &str) -> Option<&'static str> {
    SUB_MENUS.iter().find(|(t, _)| *t == english).map(|(_, id)| *id)
}

// ---------------------------------------------------------------------------
// String cleaning
// ---------------------------------------------------------------------------

/// `purifyMenuString` of localization.cpp: drop the CJK-style "(&X)"
/// accelerator, then drop `&` markers (keeping `&&` as `&`).
pub fn strip_accelerators(s: &str) -> String {
    let mut s = s.to_string();
    if let Some(pos) = s.find("(&") {
        let rest = &s[pos + 2..];
        let mut chars = rest.chars();
        if let (Some(c), Some(')')) = (chars.next(), chars.next()) {
            if c != '&' {
                s.replace_range(pos..pos + 2 + c.len_utf8() + 1, "");
            }
        }
    }
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                it.next();
                out.push('&');
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Remove a keyboard hint such as "(Ctrl+Mouse Wheel Up)" or "STRG + Mausrad"
/// that Notepad++ puts in some labels (Windows key names are wrong on macOS).
fn strip_key_hint(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let Some(p) = ["ctrl", "strg"].iter().filter_map(|k| lower.find(k)).min() else {
        return s.to_string();
    };
    let before = s[..p].trim_end();
    let cut = if before.ends_with('(') || before.ends_with('（') {
        before[..before.len() - before.chars().last().map_or(0, char::len_utf8)].trim_end()
    } else {
        before
    };
    let cut = cut.trim_end_matches(|c: char| c.is_whitespace() || c == '-' || c == '+');
    if cut.is_empty() {
        s.to_string()
    } else {
        cut.to_string()
    }
}

/// Clean a nativeLang label for a macOS menu: drop any `\t…` shortcut part,
/// accelerator markers and keyboard hints; a trailing "..." becomes "…".
pub fn clean_label(raw: &str) -> String {
    let s = raw.split('\t').next().unwrap_or("");
    let s = strip_accelerators(s);
    let s = strip_key_hint(&s);
    let s = s.trim();
    match s.strip_suffix("...") {
        Some(base) => format!("{}…", base.trim_end()),
        None => s.to_string(),
    }
}

/// Make a translated label follow the English title's ellipsis convention.
fn fit_to_english(translated: &str, english: &str) -> String {
    let base = translated.trim_end();
    let base = base.strip_suffix('…').or_else(|| base.strip_suffix("...")).unwrap_or(base).trim_end();
    if english.ends_with('…') || english.ends_with("...") {
        format!("{base}…")
    } else {
        base.to_string()
    }
}

// ---------------------------------------------------------------------------
// Translation
// ---------------------------------------------------------------------------

/// Cleaned strings used to retitle menus (shared with the active-translation
/// slot used by [`refresh_menu`]).
#[derive(Default, Debug)]
struct MenuStrings {
    /// our command id → title
    commands: HashMap<isize, String>,
    /// menuId → title
    main: HashMap<String, String>,
    /// subMenuId → title
    sub: HashMap<String, String>,
    /// action selector name → title
    selectors: HashMap<&'static str, String>,
    /// English charset item title → title
    charsets: HashMap<&'static str, String>,
}

pub struct Translation {
    stem: String,
    name: String,
    file_name: String,
    rtl: bool,
    /// Notepad++ command number → cleaned title (all of `<Commands>`).
    npp_commands: HashMap<u32, String>,
    strings: Rc<MenuStrings>,
    doc: roxmltree::Document<'static>,
}

impl std::fmt::Debug for Translation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Translation").field("stem", &self.stem).field("name", &self.name).finish_non_exhaustive()
    }
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.has_tag_name(tag))
}

fn items<'a, 'i: 'a>(n: Option<roxmltree::Node<'a, 'i>>) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> {
    n.into_iter().flat_map(|n| n.children()).filter(|c| c.is_element() && c.has_tag_name("Item"))
}

fn parse(text: &'static str) -> Option<roxmltree::Document<'static>> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    roxmltree::Document::parse_with_options(text, opts).ok()
}

/// Translation files embedded in the binary: (file stem, display name from
/// the `Native-Langue name` attribute). "english" comes first, the rest are
/// sorted by display name.
pub fn available() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = crate::embedded::list("nativeLang")
        .filter_map(|(file, bytes)| {
            let stem = file.strip_suffix(".xml")?;
            let text = std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)).ok()?;
            let name = native_langue_name(text).unwrap_or_else(|| stem.to_string());
            Some((stem.to_string(), name))
        })
        .collect();
    v.sort_by(|a, b| {
        let ka = (a.0 != "english", a.1.to_lowercase());
        let kb = (b.0 != "english", b.1.to_lowercase());
        ka.cmp(&kb)
    });
    v
}

/// Cheap scan of `<Native-Langue name="...">` without parsing the whole file.
fn native_langue_name(text: &str) -> Option<String> {
    let start = text.find("<Native-Langue")?;
    let tag_end = start + text[start..].find('>')?;
    let tag = &text[start..tag_end];
    let p = tag.find(" name=")? + 6;
    let q = tag[p..].chars().next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let rest = &tag[p + 1..];
    let end = rest.find(q)?;
    let v = &rest[..end];
    Some(v.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
}

/// Load the embedded nativeLang file `<stem>.xml` (e.g. "french").
pub fn load(stem: &str) -> Option<Translation> {
    let text = crate::embedded::text(&format!("nativeLang/{stem}.xml"))?;
    let doc = parse(text)?;
    let (name, file_name, rtl, npp_commands, strings) = {
        let root = doc.root_element();
        if !root.has_tag_name("NotepadPlus") {
            return None;
        }
        let nl = child(root, "Native-Langue")?;
        let name = nl.attribute("name").unwrap_or(stem).to_string();
        let file_name = nl.attribute("filename").unwrap_or("").to_string();
        let rtl = nl.attribute("RTL") == Some("yes");
        let main = child(nl, "Menu").and_then(|m| child(m, "Main"));

        let mut npp_commands = HashMap::new();
        for it in items(main.and_then(|m| child(m, "Commands"))) {
            let (Some(id), Some(n)) = (it.attribute("id").and_then(|v| v.trim().parse::<u32>().ok()), it.attribute("name")) else {
                continue;
            };
            let c = clean_label(n);
            if !c.is_empty() {
                // changeMenuLang applies every entry in order: the last one wins.
                npp_commands.insert(id, c);
            }
        }
        let mut s = MenuStrings::default();
        for it in items(main.and_then(|m| child(m, "Entries"))) {
            if let (Some(id), Some(n)) = (it.attribute("menuId"), it.attribute("name")) {
                let c = clean_label(n);
                if !c.is_empty() {
                    s.main.insert(id.to_string(), c);
                }
            }
        }
        for it in items(main.and_then(|m| child(m, "SubEntries"))) {
            if let (Some(id), Some(n)) = (it.attribute("subMenuId"), it.attribute("name")) {
                let c = clean_label(n);
                if !c.is_empty() {
                    s.sub.insert(id.to_string(), c);
                }
            }
        }
        (name, file_name, rtl, npp_commands, s)
    };
    let mut tr = Translation {
        stem: stem.to_string(),
        name,
        file_name,
        rtl,
        npp_commands,
        strings: Rc::new(MenuStrings::default()),
        doc,
    };
    let mut s = strings;
    for &(ours, npp) in CMD_TO_NPP {
        if WINDOWS_ONLY_LABELS.contains(&ours) {
            continue;
        }
        if let Some(t) = tr.npp_commands.get(&npp) {
            let t = if REBRANDED.contains(&ours) { t.replace("Notepad++", "Rusty Notepad") } else { t.clone() };
            s.commands.insert(ours, t);
        }
    }
    for &(ours, path) in CMD_TO_XML {
        if let Some(t) = tr.get(path).map(|r| clean_label(&r)).filter(|t| !t.is_empty()) {
            s.commands.entry(ours).or_insert(t);
        }
    }
    for &(sel, npp) in SEL_TO_NPP {
        if let Some(t) = tr.npp_commands.get(&npp) {
            s.selectors.insert(sel, t.clone());
        }
    }
    for &(title, npp) in CHARSET_TO_NPP {
        if let Some(t) = tr.npp_commands.get(&npp) {
            s.charsets.insert(title, t.clone());
        }
    }
    tr.strings = Rc::new(s);
    Some(tr)
}

impl Translation {
    /// File stem, e.g. "french".
    pub fn stem(&self) -> &str {
        &self.stem
    }
    /// Display name (`Native-Langue name`), e.g. "Français".
    pub fn name(&self) -> &str {
        &self.name
    }
    /// `Native-Langue filename` attribute, e.g. "french.xml".
    pub fn file_name(&self) -> &str {
        &self.file_name
    }
    /// `RTL="yes"` (Arabic, Hebrew, Farsi, ...).
    pub fn is_rtl(&self) -> bool {
        self.rtl
    }
    /// english.xml: Notepad++ does not apply it (menus keep their built-in
    /// English titles); neither does [`apply_to_menu`].
    pub fn is_english(&self) -> bool {
        self.file_name.eq_ignore_ascii_case("english.xml") || (self.file_name.is_empty() && self.stem == "english")
    }
    /// Cleaned title of one of our commands.
    pub fn command(&self, our_cmd: isize) -> Option<&str> {
        self.strings.commands.get(&our_cmd).map(String::as_str)
    }
    /// Cleaned title of a Notepad++ command number (any `<Commands>` entry).
    pub fn npp_command(&self, npp_id: u32) -> Option<&str> {
        self.npp_commands.get(&npp_id).map(String::as_str)
    }
    /// Cleaned title of a top-level menu by `menuId` ("file", "edit", ...).
    pub fn main_menu(&self, menu_id: &str) -> Option<&str> {
        self.strings.main.get(menu_id).map(String::as_str)
    }
    /// Cleaned title of a submenu by `subMenuId` ("file-recentFiles", ...).
    pub fn sub_menu(&self, sub_menu_id: &str) -> Option<&str> {
        self.strings.sub.get(sub_menu_id).map(String::as_str)
    }
    /// Root `<Native-Langue>` element, for raw access.
    pub fn root(&self) -> Option<roxmltree::Node<'_, 'static>> {
        child(self.doc.root_element(), "Native-Langue")
    }

    /// Generic lookup below `<Native-Langue>` (best effort), returning the raw
    /// string (accelerator markers kept — see [`clean_label`]).
    ///
    /// Segments are separated by `/`. Each segment names a child element; if
    /// there is none, it selects the child `<Item>` whose `id`, `CMDID`,
    /// `menuId` or `subMenuId` equals the segment. A final `@attr` segment
    /// returns that attribute; otherwise the `name`, `value` or `title`
    /// attribute of the node reached. Examples: `"Dialog/Find/1620"`,
    /// `"Dialog/Find/@titleMark"`, `"Menu/Main/Commands/41001"`,
    /// `"MiscStrings/finder-find-in-finder"`, `"Menu/TabBar/41003"`.
    pub fn get(&self, xml_path_like: &str) -> Option<String> {
        let mut node = self.root()?;
        for seg in xml_path_like.split('/').filter(|s| !s.is_empty()) {
            if let Some(attr) = seg.strip_prefix('@') {
                return node.attribute(attr).map(str::to_string);
            }
            node = match child(node, seg) {
                Some(c) => c,
                None => node.children().find(|c| {
                    c.is_element()
                        && c.has_tag_name("Item")
                        && ["id", "CMDID", "menuId", "subMenuId"].iter().any(|a| c.attribute(*a).map(str::trim) == Some(seg))
                })?,
            };
        }
        ["name", "value", "title"].iter().find_map(|a| node.attribute(*a)).map(str::to_string)
    }
}

// ---------------------------------------------------------------------------
// Applying to AppKit menus
// ---------------------------------------------------------------------------

thread_local! {
    /// Original (English) titles of menu items, keyed by item address. The
    /// weak reference guards against address reuse after an item is freed.
    static ITEM_ORIGINALS: RefCell<HashMap<usize, (Weak<NSMenuItem>, String)>> = RefCell::new(HashMap::new());
    /// Original titles of top-level submenus (shown in the menu bar).
    static MENU_ORIGINALS: RefCell<HashMap<usize, (Weak<NSMenu>, String)>> = RefCell::new(HashMap::new());
    /// Strings of the translation last applied by `apply_to_menu`.
    static ACTIVE: RefCell<Option<Rc<MenuStrings>>> = const { RefCell::new(None) };
}

fn original_item_title(item: &NSMenuItem) -> String {
    let key = item as *const NSMenuItem as usize;
    ITEM_ORIGINALS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some((w, t)) = m.get(&key) {
            if w.load().is_some_and(|r| std::ptr::eq(&*r, item)) {
                return t.clone();
            }
        }
        let t = item.title().to_string();
        m.insert(key, (Weak::new(item), t.clone()));
        t
    })
}

/// The English (untranslated) title of a menu item, e.g. for resolving
/// contextMenu.xml `MenuEntryName` / `MenuItemName` values.
pub fn english_title(item: &NSMenuItem) -> String {
    original_item_title(item)
}

fn original_menu_title(menu: &NSMenu) -> String {
    let key = menu as *const NSMenu as usize;
    MENU_ORIGINALS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some((w, t)) = m.get(&key) {
            if w.load().is_some_and(|r| std::ptr::eq(&*r, menu)) {
                return t.clone();
            }
        }
        let t = menu.title().to_string();
        m.insert(key, (Weak::new(menu), t.clone()));
        t
    })
}

fn prune_originals() {
    ITEM_ORIGINALS.with(|m| m.borrow_mut().retain(|_, (w, _)| w.load().is_some()));
    MENU_ORIGINALS.with(|m| m.borrow_mut().retain(|_, (w, _)| w.load().is_some()));
}

/// What a menu item is, for translation purposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemKind<'a> {
    TopMenu,
    SubMenu,
    Command(isize),
    Selector(&'a str),
}

/// Translated title for an item (None: keep the English title).
fn translated_title(s: &MenuStrings, kind: ItemKind<'_>, english: &str) -> Option<String> {
    let t = match kind {
        ItemKind::TopMenu => top_menu_id(english).and_then(|id| s.main.get(id)).or_else(|| sub_menu_id(english).and_then(|id| s.sub.get(id))),
        ItemKind::SubMenu => sub_menu_id(english).and_then(|id| s.sub.get(id)),
        ItemKind::Command(tag) => {
            if (CHARSET_BASE..CHARSET_BASE + 1000).contains(&tag) || (CHARSET_CONV_BASE..CHARSET_CONV_BASE + 1000).contains(&tag) {
                s.charsets.get(english)
            } else {
                s.commands.get(&tag)
            }
        }
        ItemKind::Selector(sel) => s.selectors.get(sel),
    }?;
    Some(fit_to_english(t, english))
}

fn walk(menu: &NSMenu, s: Option<&MenuStrings>, top_level: bool) {
    for i in 0..menu.numberOfItems() {
        let Some(item) = menu.itemAtIndex(i) else { continue };
        if item.isSeparatorItem() {
            continue;
        }
        let english = original_item_title(&item);
        let sub = item.submenu();
        let sel_name;
        let kind = if sub.is_some() {
            if top_level {
                ItemKind::TopMenu
            } else {
                ItemKind::SubMenu
            }
        } else if item.tag() != 0 {
            ItemKind::Command(item.tag())
        } else {
            sel_name = item.action().map(|a| a.name().to_string_lossy().into_owned()).unwrap_or_default();
            ItemKind::Selector(&sel_name)
        };
        let title = s.and_then(|s| translated_title(s, kind, &english));
        let title = title.as_deref().unwrap_or(&english);
        if item.title().to_string() != title {
            item.setTitle(&NSString::from_str(title));
        }
        if let Some(sub) = sub {
            if top_level {
                // The menu bar shows the submenu's title.
                let orig = original_menu_title(&sub);
                let want = if title == english { orig.as_str() } else { title };
                if sub.title().to_string() != want {
                    sub.setTitle(&NSString::from_str(want));
                }
            }
            walk(&sub, s, false);
        }
    }
}

/// Retitle the app's main menu (recursively) with `tr`, or restore the
/// original English titles with `None` (or an english.xml translation).
/// Idempotent: each item's original title is remembered on first sight, so
/// switching languages any number of times works without rebuilding menus.
/// Key equivalents are not touched; parametrised families (languages,
/// themes, recent files, open documents, ...) keep their titles.
pub fn apply_to_menu(main_menu: &NSMenu, tr: Option<&Translation>) {
    let strings = tr.filter(|t| !t.is_english()).map(|t| t.strings.clone());
    prune_originals();
    walk(main_menu, strings.as_deref(), true);
    ACTIVE.with(|a| *a.borrow_mut() = strings);
}

/// Re-apply the translation last given to [`apply_to_menu`] to a (sub)menu
/// whose items were rebuilt, e.g. from `menuNeedsUpdate:` for the Recent
/// Files menu ("Open All Recent Files", "Empty Recent Files List").
pub fn refresh_menu(menu: &NSMenu) {
    let strings = ACTIVE.with(|a| a.borrow().clone());
    if strings.is_some() {
        walk(menu, strings.as_deref(), false);
    }
}

/// Title for one of our commands under the active translation, or `english`.
/// Handy for items created on the fly.
pub fn command_title(our_cmd: isize, english: &str) -> String {
    ACTIVE.with(|a| {
        a.borrow().as_ref().and_then(|s| translated_title(s, ItemKind::Command(our_cmd), english)).unwrap_or_else(|| english.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn localization_all_files_load() {
        let list = available();
        assert!(list.len() > 50, "only {} translations", list.len());
        assert_eq!(list[0].0, "english");
        for (stem, name) in &list {
            let tr = load(stem).unwrap_or_else(|| panic!("{stem}.xml failed to load"));
            assert!(!name.is_empty());
            assert_eq!(tr.name(), name, "{stem}");
            assert!(tr.main_menu("file").is_some(), "{stem}: no File menu");
        }
        // Sorted by display name after English.
        let names: Vec<String> = list[1..].iter().map(|(_, n)| n.to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }

    #[test]
    fn localization_french() {
        let tr = load("french").unwrap();
        assert_eq!(tr.name(), "Français");
        assert!(!tr.is_english());
        assert_eq!(tr.main_menu("file"), Some("Fichier"));
        assert_eq!(tr.sub_menu("file-recentFiles"), Some("Fichiers récents"));
        assert_eq!(tr.command(FILE_NEW), Some("Nouveau"));
        assert_eq!(tr.command(FILE_OPEN), Some("Ouvrir…"));
        assert_eq!(tr.command(SEARCH_FIND), Some("Rechercher…"));
        assert_eq!(tr.command(HELP_ABOUT), Some("À propos de Rusty Notepad…"));
        assert_eq!(tr.command(FILE_REVEAL_IN_FINDER), None);
        let zoom = tr.command(VIEW_ZOOM_IN).unwrap();
        assert!(!zoom.contains("Ctrl") && !zoom.contains('('), "{zoom}");
        assert_eq!(tr.get("Dialog/Find/1620").as_deref(), Some("Recherche :"));
        assert_eq!(tr.get("Menu/Main/Commands/41001").as_deref(), Some("&Nouveau"));
        assert!(tr.get("Menu/TabBar/41003").is_some());
        assert_eq!(tr.get("Dialog/Find/@titleMark").as_deref(), Some("Marquer"));
        // Ellipsis follows our English title.
        let s = &tr.strings;
        assert_eq!(translated_title(s, ItemKind::Command(FILE_OPEN), "Open…").as_deref(), Some("Ouvrir…"));
        assert_eq!(translated_title(s, ItemKind::Command(FILE_NEW), "New").as_deref(), Some("Nouveau"));
        assert_eq!(translated_title(s, ItemKind::Selector("undo:"), "Undo").as_deref(), Some("Annuler"));
        assert_eq!(translated_title(s, ItemKind::TopMenu, "File").as_deref(), Some("Fichier"));
        assert_eq!(translated_title(s, ItemKind::SubMenu, "Open Recent").as_deref(), Some("Fichiers récents"));
        assert_eq!(translated_title(s, ItemKind::Command(LANG_BASE + 3), "C++"), None);
        assert_eq!(translated_title(s, ItemKind::Command(RECENT_BASE), "1: /tmp/x"), None);
    }

    #[test]
    fn localization_cjk_and_german() {
        let ja = load("japanese").unwrap();
        assert_eq!(ja.main_menu("file"), Some("ファイル"));
        assert_eq!(ja.command(FILE_NEW), Some("新規作成"));
        assert_eq!(ja.command(VIEW_ZOOM_IN), Some("拡大表示"));
        let de = load("german").unwrap();
        assert_eq!(de.command(FILE_OPEN), Some("Öffnen …"));
        assert_eq!(translated_title(&de.strings, ItemKind::Command(FILE_OPEN), "Open…").as_deref(), Some("Öffnen…"));
        let z = de.command(VIEW_ZOOM_IN).unwrap();
        assert!(!z.to_lowercase().contains("strg"), "{z}");
        assert!(load("english").unwrap().is_english());
    }

    #[test]
    fn localization_accelerator_stripping() {
        assert_eq!(clean_label("&File"), "File");
        assert_eq!(clean_label("E&ncoding"), "Encoding");
        assert_eq!(clean_label("Match Case && Whole Word"), "Match Case & Whole Word");
        assert_eq!(clean_label("ファイル(&F)"), "ファイル");
        assert_eq!(clean_label("開く(&O)..."), "開く…");
        assert_eq!(clean_label("&Open...\tCtrl+O"), "Open…");
        assert_eq!(clean_label("Zoom &In (Ctrl+Mouse Wheel Up)"), "Zoom In");
        assert_eq!(clean_label("放大(&I) (Ctrl+鼠标滚轮向上)"), "放大");
        assert_eq!(clean_label("Date Time (short)"), "Date Time (short)");
        assert_eq!(clean_label("Ctrl"), "Ctrl");
        assert_eq!(strip_accelerators("A&&B&C"), "A&BC");
    }

    fn english_command_ids() -> HashSet<u32> {
        let doc = parse(crate::embedded::text("nativeLang/english.xml").unwrap()).unwrap();
        let nl = child(doc.root_element(), "Native-Langue").unwrap();
        let cmds = child(nl, "Menu").and_then(|m| child(m, "Main")).and_then(|m| child(m, "Commands"));
        items(cmds).filter_map(|i| i.attribute("id")?.parse().ok()).collect()
    }

    /// IDM numbers used by CMD_TO_NPP that exist in menuCmdID.h but have no
    /// entry in english.xml's <Commands> (no menu item in Notepad++).
    const MENUCMDID_ONLY: &[(u32, &str)] = &[
        (42011, "IDM_EDIT_TRANSPOSE_LINE"),
        (44051, "IDM_VIEW_FOLD_1"),
        (44052, "IDM_VIEW_FOLD_2"),
        (44053, "IDM_VIEW_FOLD_3"),
        (44054, "IDM_VIEW_FOLD_4"),
        (44055, "IDM_VIEW_FOLD_5"),
        (44056, "IDM_VIEW_FOLD_6"),
        (44057, "IDM_VIEW_FOLD_7"),
        (44058, "IDM_VIEW_FOLD_8"),
        (44061, "IDM_VIEW_UNFOLD_1"),
        (44062, "IDM_VIEW_UNFOLD_2"),
        (44063, "IDM_VIEW_UNFOLD_3"),
        (44064, "IDM_VIEW_UNFOLD_4"),
        (44065, "IDM_VIEW_UNFOLD_5"),
        (44066, "IDM_VIEW_UNFOLD_6"),
        (44067, "IDM_VIEW_UNFOLD_7"),
        (44068, "IDM_VIEW_UNFOLD_8"),
    ];

    /// `pub const NAME: isize = N;` lines of src/cmd.rs.
    fn our_commands() -> Vec<(String, isize)> {
        include_str!("cmd.rs")
            .lines()
            .filter_map(|l| {
                let l = l.trim().strip_prefix("pub const ")?;
                let (name, rest) = l.split_once(": isize = ")?;
                Some((name.to_string(), rest.trim_end_matches(';').trim().parse().ok()?))
            })
            .collect()
    }

    #[test]
    fn localization_table_consistency() {
        let english = english_command_ids();
        let mut seen = HashSet::new();
        let mut theirs = HashSet::new();
        for &(ours, npp) in CMD_TO_NPP {
            assert!(seen.insert(ours), "duplicate key {ours} in CMD_TO_NPP");
            assert!(theirs.insert(npp), "IDM {npp} used twice in CMD_TO_NPP");
            assert!(english.contains(&npp) || MENUCMDID_ONLY.iter().any(|(n, _)| *n == npp), "IDM {npp} (ours {ours}) unknown");
        }
        for &(_, npp) in SEL_TO_NPP.iter().chain(CHARSET_TO_NPP) {
            assert!(english.contains(&npp), "IDM {npp} unknown");
        }
        for &(ours, _) in CMD_TO_XML {
            assert!(seen.insert(ours), "CMD_TO_XML key {ours} duplicates another mapping");
        }
        // Every key is one of our commands (or a member of a family).
        let ours = our_commands();
        let consts: HashSet<isize> = ours.iter().map(|(_, v)| *v).collect();
        for c in CMD_TO_NPP.iter().map(|(c, _)| *c).chain(CMD_TO_XML.iter().map(|(c, _)| *c)) {
            let family = (SEARCH_MARK_STYLE_BASE..SEARCH_MARK_STYLE_BASE + 10).contains(&c)
                || (SEARCH_CLEAR_STYLE_BASE..SEARCH_CLEAR_STYLE_BASE + 10).contains(&c)
                || (VIEW_FOLD_LEVEL_BASE..VIEW_FOLD_LEVEL_BASE + 10).contains(&c)
                || (VIEW_UNFOLD_LEVEL_BASE..VIEW_UNFOLD_LEVEL_BASE + 10).contains(&c)
                || [EDIT_MULTISEL_ALL_BASE, EDIT_MULTISEL_NEXT_BASE, SEARCH_MARK_ONE_BASE, SEARCH_JUMP_UP_BASE, SEARCH_JUMP_DOWN_BASE, SEARCH_COPY_STYLED_BASE, VIEW_PANEL_BASE, VIEW_TAB_N_BASE, VIEW_TAB_COLOR_BASE, TOOL_HASH_BASE]
                    .iter()
                    .any(|&b| (b..b + 12).contains(&c));
            assert!(consts.contains(&c) || family, "{c} is not a command of ours");
        }
        // Every XML fallback and every menu id resolves in english.xml.
        let en = load("english").unwrap();
        for &(_, path) in CMD_TO_XML {
            assert!(en.get(path).is_some(), "{path} not found in english.xml");
        }
        for &(_, id) in TOP_MENUS {
            assert!(en.main_menu(id).is_some(), "menuId {id}");
        }
        for &(_, id) in SUB_MENUS {
            assert!(en.sub_menu(id).is_some(), "subMenuId {id}");
        }
    }

    #[test]
    fn localization_unmapped_commands() {
        const FAMILIES: &[&str] = &["LANG_BASE", "THEME_BASE", "RECENT_BASE", "CHARSET_BASE", "CHARSET_CONV_BASE", "TAB_BASE", "SEARCH_MARK_STYLE_BASE", "VIEW_FOLD_LEVEL_BASE", "VIEW_UNFOLD_LEVEL_BASE"];
        let mapped: HashSet<isize> = CMD_TO_NPP.iter().map(|(c, _)| *c).chain(CMD_TO_XML.iter().map(|(c, _)| *c)).collect();
        let unmapped: Vec<_> = our_commands().into_iter().filter(|(n, v)| !mapped.contains(v) && !FAMILIES.contains(&n.as_str())).collect();
        println!("Commands without a Notepad++ translation ({}):", unmapped.len());
        for (n, v) in &unmapped {
            println!("  {n} = {v}");
        }
        println!("Mapped but kept in English (Windows-only Notepad++ labels): {:?}", WINDOWS_ONLY_LABELS);
    }
}
