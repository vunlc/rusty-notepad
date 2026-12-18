//! Command identifiers — the Rust counterpart of Notepad++'s menuCmdID.h.
//! Each menu item carries one of these as its tag; parametrised families
//! (languages, themes, recent files, ...) use a base + index.

pub const FILE_NEW: isize = 100;
pub const FILE_OPEN: isize = 101;
pub const FILE_RELOAD: isize = 102;
pub const FILE_SAVE: isize = 103;
pub const FILE_SAVEAS: isize = 104;
pub const FILE_SAVECOPYAS: isize = 105;
pub const FILE_SAVEALL: isize = 106;
pub const FILE_RENAME: isize = 107;
pub const FILE_CLOSE: isize = 108;
pub const FILE_CLOSEALL: isize = 109;
pub const FILE_CLOSEALL_BUT_CURRENT: isize = 110;
pub const FILE_CLOSEALL_TOLEFT: isize = 111;
pub const FILE_CLOSEALL_TORIGHT: isize = 112;
pub const FILE_CLOSEALL_UNCHANGED: isize = 113;
pub const FILE_RESTORE_CLOSED: isize = 114;
pub const FILE_OPEN_ALL_RECENT: isize = 115;
pub const FILE_CLEAR_RECENT: isize = 116;
pub const FILE_REVEAL_IN_FINDER: isize = 117;
pub const FILE_LOAD_SESSION: isize = 118;
pub const FILE_SAVE_SESSION: isize = 119;
pub const FILE_DELETE: isize = 120;
pub const FILE_OPEN_FOLDER_TERMINAL: isize = 121;

pub const EDIT_DELETE_LINE: isize = 200;
pub const EDIT_DUP_LINE: isize = 201;
pub const EDIT_MOVE_UP: isize = 202;
pub const EDIT_MOVE_DOWN: isize = 203;
pub const EDIT_JOIN_LINES: isize = 204;
pub const EDIT_SPLIT_LINES: isize = 205;
pub const EDIT_TRANSPOSE: isize = 206;
pub const EDIT_BLANK_ABOVE: isize = 207;
pub const EDIT_BLANK_BELOW: isize = 208;
pub const EDIT_REMOVE_DUP: isize = 209;
pub const EDIT_REMOVE_CONSEC_DUP: isize = 210;
pub const EDIT_REMOVE_EMPTY: isize = 211;
pub const EDIT_REMOVE_EMPTY_BLANK: isize = 212;
pub const EDIT_SORT_LEX_ASC: isize = 213;
pub const EDIT_SORT_LEX_DESC: isize = 214;
pub const EDIT_SORT_LEXCI_ASC: isize = 215;
pub const EDIT_SORT_LEXCI_DESC: isize = 216;
pub const EDIT_SORT_INT_ASC: isize = 217;
pub const EDIT_SORT_INT_DESC: isize = 218;
pub const EDIT_SORT_DECDOT_ASC: isize = 219;
pub const EDIT_SORT_DECDOT_DESC: isize = 220;
pub const EDIT_SORT_DECCOMMA_ASC: isize = 221;
pub const EDIT_SORT_DECCOMMA_DESC: isize = 222;
pub const EDIT_SORT_REVERSE: isize = 223;
pub const EDIT_SORT_RANDOM: isize = 224;
pub const EDIT_UPPER: isize = 230;
pub const EDIT_LOWER: isize = 231;
pub const EDIT_PROPER: isize = 232;
pub const EDIT_PROPER_BLEND: isize = 233;
pub const EDIT_SENTENCE: isize = 234;
pub const EDIT_SENTENCE_BLEND: isize = 235;
pub const EDIT_INVERT: isize = 236;
pub const EDIT_RANDOM_CASE: isize = 237;
pub const EDIT_TOGGLE_COMMENT: isize = 240;
pub const EDIT_COMMENT: isize = 241;
pub const EDIT_UNCOMMENT: isize = 242;
pub const EDIT_BLOCK_COMMENT: isize = 243;
pub const EDIT_BLOCK_UNCOMMENT: isize = 244;
pub const EDIT_TRIM_TRAILING: isize = 250;
pub const EDIT_TRIM_LEADING: isize = 251;
pub const EDIT_TRIM_BOTH: isize = 252;
pub const EDIT_EOL_TO_SPACE: isize = 253;
pub const EDIT_TRIM_ALL_EOL_TO_SPACE: isize = 254;
pub const EDIT_TAB_TO_SPACE: isize = 255;
pub const EDIT_SPACE_TO_TAB_ALL: isize = 256;
pub const EDIT_SPACE_TO_TAB_LEADING: isize = 257;
pub const EDIT_EOL_CRLF: isize = 260;
pub const EDIT_EOL_LF: isize = 261;
pub const EDIT_EOL_CR: isize = 262;
pub const EDIT_INDENT: isize = 263;
pub const EDIT_UNINDENT: isize = 264;
pub const EDIT_INSERT_DATETIME_SHORT: isize = 265;
pub const EDIT_INSERT_DATETIME_LONG: isize = 266;
pub const EDIT_INSERT_DATETIME_CUSTOM: isize = 267;
pub const EDIT_COPY_FULLPATH: isize = 268;
pub const EDIT_COPY_FILENAME: isize = 269;
pub const EDIT_COPY_DIRPATH: isize = 270;
pub const EDIT_COLUMN_EDITOR: isize = 271;
pub const EDIT_SET_READONLY: isize = 272;
pub const EDIT_WORD_COMPLETION: isize = 273;
pub const EDIT_SEARCH_ON_INTERNET: isize = 274;
pub const EDIT_OPEN_SELECTED_FILE: isize = 275;
pub const EDIT_SELECT_BETWEEN_BRACES: isize = 276;
pub const EDIT_DUP_SELECTION: isize = 277;

pub const SEARCH_FIND: isize = 300;
pub const SEARCH_REPLACE: isize = 301;
pub const SEARCH_FIND_IN_FILES: isize = 302;
pub const SEARCH_MARK: isize = 303;
pub const SEARCH_FIND_NEXT: isize = 304;
pub const SEARCH_FIND_PREV: isize = 305;
pub const SEARCH_SELECT_FIND_NEXT: isize = 306;
pub const SEARCH_SELECT_FIND_PREV: isize = 307;
pub const SEARCH_GOTO: isize = 308;
pub const SEARCH_GOTO_BRACE: isize = 309;
pub const SEARCH_TOGGLE_RESULTS: isize = 310;
pub const SEARCH_NEXT_RESULT: isize = 311;
pub const SEARCH_PREV_RESULT: isize = 312;
pub const SEARCH_BOOKMARK_TOGGLE: isize = 320;
pub const SEARCH_BOOKMARK_NEXT: isize = 321;
pub const SEARCH_BOOKMARK_PREV: isize = 322;
pub const SEARCH_BOOKMARK_CLEAR: isize = 323;
pub const SEARCH_BOOKMARK_CUT: isize = 324;
pub const SEARCH_BOOKMARK_COPY: isize = 325;
pub const SEARCH_BOOKMARK_REMOVE: isize = 326;
pub const SEARCH_BOOKMARK_REMOVE_UNMARKED: isize = 327;
pub const SEARCH_BOOKMARK_INVERSE: isize = 328;
pub const SEARCH_CLEAR_ALL_MARKS: isize = 329;
/// Mark selected text / word using style 1..5 (tag = base + n)
pub const SEARCH_MARK_STYLE_BASE: isize = 340;
/// Clear style 1..5 (tag = base + n)
pub const SEARCH_CLEAR_STYLE_BASE: isize = 350;

pub const VIEW_ALWAYS_ON_TOP: isize = 400;
pub const VIEW_WRAP: isize = 401;
pub const VIEW_SHOW_WS: isize = 402;
pub const VIEW_SHOW_EOL: isize = 403;
pub const VIEW_SHOW_ALL: isize = 404;
pub const VIEW_INDENT_GUIDE: isize = 405;
pub const VIEW_ZOOM_IN: isize = 406;
pub const VIEW_ZOOM_OUT: isize = 407;
pub const VIEW_ZOOM_RESTORE: isize = 408;
pub const VIEW_FOLD_ALL: isize = 409;
pub const VIEW_UNFOLD_ALL: isize = 410;
pub const VIEW_FOLD_CURRENT: isize = 411;
pub const VIEW_UNFOLD_CURRENT: isize = 412;
pub const VIEW_SUMMARY: isize = 413;
pub const VIEW_LINE_NUMBERS: isize = 414;
pub const VIEW_BOOKMARK_MARGIN: isize = 415;
pub const VIEW_FOLD_MARGIN: isize = 416;
pub const VIEW_CHANGE_HISTORY: isize = 417;
pub const VIEW_CURRENT_LINE: isize = 418;
pub const VIEW_STATUS_BAR: isize = 419;
pub const VIEW_TAB_BAR: isize = 420;
pub const VIEW_SMART_HIGHLIGHT: isize = 421;
pub const VIEW_NEXT_TAB: isize = 422;
pub const VIEW_PREV_TAB: isize = 423;
pub const VIEW_MOVE_TAB_FORWARD: isize = 424;
pub const VIEW_MOVE_TAB_BACKWARD: isize = 425;
pub const VIEW_FULLSCREEN: isize = 426;
pub const VIEW_EDGE: isize = 427;
/// Fold / unfold level 1..8
pub const VIEW_FOLD_LEVEL_BASE: isize = 430;
pub const VIEW_UNFOLD_LEVEL_BASE: isize = 440;

pub const ENC_ANSI: isize = 500;
pub const ENC_UTF8: isize = 501;
pub const ENC_UTF8_BOM: isize = 502;
pub const ENC_UTF16BE: isize = 503;
pub const ENC_UTF16LE: isize = 504;
pub const ENC_CONV_ANSI: isize = 510;
pub const ENC_CONV_UTF8: isize = 511;
pub const ENC_CONV_UTF8_BOM: isize = 512;
pub const ENC_CONV_UTF16BE: isize = 513;
pub const ENC_CONV_UTF16LE: isize = 514;

pub const SETTINGS_PREFERENCES: isize = 600;
pub const SETTINGS_OPEN_CONFIG_DIR: isize = 601;

pub const MACRO_START: isize = 700;
pub const MACRO_STOP: isize = 701;
pub const MACRO_PLAY: isize = 702;
pub const MACRO_RUN_MULTI: isize = 703;

pub const HELP_ABOUT: isize = 800;
pub const HELP_HOMEPAGE: isize = 801;
pub const HELP_NPP_HOME: isize = 802;

/// Language ▸ (index into langs::menu_langs()); `LANG_NONE` = Normal text.
pub const LANG_NONE: isize = 9999;
pub const LANG_BASE: isize = 10000;
pub const THEME_BASE: isize = 11000;
pub const RECENT_BASE: isize = 12000;
/// Encoding ▸ Character sets ▸ (index into flattened charset list)
pub const CHARSET_BASE: isize = 13000;
/// Encoding ▸ Convert to ▸ Character sets ▸
pub const CHARSET_CONV_BASE: isize = 14000;
/// Window ▸ document list
pub const TAB_BASE: isize = 15000;

/// Commands whose effect can be recorded in a macro (like Notepad++, which
/// records menu commands of the Edit menu along with Scintilla messages).
pub fn is_recordable(id: isize) -> bool {
    (200..300).contains(&id) && !matches!(id, EDIT_COLUMN_EDITOR | EDIT_SET_READONLY | EDIT_COPY_FULLPATH | EDIT_COPY_FILENAME | EDIT_COPY_DIRPATH | EDIT_SEARCH_ON_INTERNET | EDIT_OPEN_SELECTED_FILE | EDIT_INSERT_DATETIME_CUSTOM)
        || matches!(id, SEARCH_FIND_NEXT | SEARCH_FIND_PREV | SEARCH_SELECT_FIND_NEXT | SEARCH_SELECT_FIND_PREV)
}
