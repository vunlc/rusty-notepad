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


// --- Added for the remaining Notepad++ features ---------------------------
pub const FILE_OPEN_FOLDER_AS_WS: isize = 122;
pub const FILE_OPEN_DEFAULT_VIEWER: isize = 123;
pub const FILE_CLOSEALL_BUT_PINNED: isize = 124;
pub const FILE_PRINT: isize = 125;
pub const FILE_PRINT_NOW: isize = 126;
pub const FILE_CONTAINING_FOLDER_AS_WS: isize = 127;

pub const EDIT_BEGIN_END_SELECT: isize = 278;
pub const EDIT_BEGIN_END_SELECT_COLUMN: isize = 279;
pub const EDIT_COPY_ALL_NAMES: isize = 280;
pub const EDIT_COPY_ALL_PATHS: isize = 281;
pub const EDIT_SORT_LOCALE_ASC: isize = 282;
pub const EDIT_SORT_LOCALE_DESC: isize = 283;
pub const EDIT_SORT_LEN_ASC: isize = 284;
pub const EDIT_SORT_LEN_DESC: isize = 285;
pub const EDIT_FUNC_COMPLETION: isize = 286;
pub const EDIT_PARAM_HINT: isize = 287;
pub const EDIT_PARAM_PREV: isize = 288;
pub const EDIT_PARAM_NEXT: isize = 289;
pub const EDIT_PATH_COMPLETION: isize = 290;
pub const EDIT_PASTE_HTML: isize = 291;
pub const EDIT_PASTE_RTF: isize = 292;
pub const EDIT_COPY_BINARY: isize = 293;
pub const EDIT_CUT_BINARY: isize = 294;
pub const EDIT_PASTE_BINARY: isize = 295;
pub const EDIT_OPEN_SELECTED_FOLDER: isize = 296;
pub const EDIT_REDACT: isize = 297;
pub const EDIT_CHANGE_SEARCH_ENGINE: isize = 298;
/// Multi-select All / Next: +0 ignore case & whole word, +1 match case,
/// +2 whole word, +3 match case & whole word
pub const EDIT_MULTISEL_ALL_BASE: isize = 1100;
pub const EDIT_MULTISEL_NEXT_BASE: isize = 1110;
pub const EDIT_MULTISEL_UNDO: isize = 1120;
pub const EDIT_MULTISEL_SKIP: isize = 1121;
pub const EDIT_COLUMN_MODE_TIP: isize = 1122;
pub const EDIT_CHAR_PANEL: isize = 1123;
pub const EDIT_CLIPBOARD_HISTORY: isize = 1124;
pub const EDIT_READONLY_ALL: isize = 1125;
pub const EDIT_CLEAR_READONLY_ALL: isize = 1126;
pub const EDIT_SYSTEM_READONLY: isize = 1127;

pub const SEARCH_VOLATILE_NEXT: isize = 313;
pub const SEARCH_VOLATILE_PREV: isize = 314;
pub const SEARCH_INCREMENTAL: isize = 315;
pub const SEARCH_CHANGED_NEXT: isize = 316;
pub const SEARCH_CHANGED_PREV: isize = 317;
pub const SEARCH_CLEAR_CHANGE_HISTORY: isize = 318;
pub const SEARCH_BOOKMARK_PASTE: isize = 330;
pub const SEARCH_FIND_CHAR_RANGE: isize = 331;
/// Style One Token using style 1..5
pub const SEARCH_MARK_ONE_BASE: isize = 360;
/// Jump Up / Down: +0 = Find Mark Style, +1..5 = style n
pub const SEARCH_JUMP_UP_BASE: isize = 370;
pub const SEARCH_JUMP_DOWN_BASE: isize = 380;
/// Copy Styled Text: +0 = all styles, +1..5 = style n, +6 = Find Mark Style
pub const SEARCH_COPY_STYLED_BASE: isize = 390;

pub const VIEW_POSTIT: isize = 428;
pub const VIEW_DISTRACTION_FREE: isize = 429;
/// Function List, Document Map, Document List, Folder as Workspace,
/// Project Panel 1..3, Clipboard History, Character Panel (panels::PANEL_IDS)
pub const VIEW_PANEL_BASE: isize = 450;
/// View ▸ Markdown Preview (PANEL_IDS[9]).
pub const VIEW_MDPREVIEW: isize = VIEW_PANEL_BASE + 9;
pub const DOCK_CLOSE: isize = 460;
/// View Current File in: +0 Safari, +1 Chrome, +2 Firefox, +3 Edge
pub const VIEW_IN_BROWSER_BASE: isize = 1200;
pub const VIEW_SHOW_NPC: isize = 1210;
pub const VIEW_SHOW_CC: isize = 1211;
pub const VIEW_WRAP_SYMBOL: isize = 1212;
pub const VIEW_ZOOM_SYNC: isize = 1213;
pub const VIEW_MOVE_OTHER: isize = 1214;
pub const VIEW_CLONE_OTHER: isize = 1215;
/// Tab ▸ 1st..9th Tab
pub const VIEW_TAB_N_BASE: isize = 1220;
pub const VIEW_TAB_FIRST: isize = 1230;
pub const VIEW_TAB_LAST: isize = 1231;
pub const VIEW_TAB_MOVE_START: isize = 1232;
pub const VIEW_TAB_MOVE_END: isize = 1233;
/// Tab colour: +0 remove, +1..5
pub const VIEW_TAB_COLOR_BASE: isize = 1240;
pub const VIEW_TAB_PIN: isize = 1246;
pub const VIEW_FOCUS_OTHER: isize = 1247;
pub const VIEW_HIDE_LINES: isize = 1248;
pub const VIEW_SYNC_V: isize = 1250;
pub const VIEW_SYNC_H: isize = 1251;
pub const VIEW_RTL: isize = 1252;
pub const VIEW_LTR: isize = 1253;
pub const VIEW_MONITOR: isize = 1254;
/// View ▸ Hex Editor, and its insert/overwrite mode.
pub const VIEW_HEX: isize = 1260;
pub const HEX_INSERT_MODE: isize = 1261;

pub const SETTINGS_STYLE_CONFIG: isize = 602;
pub const SETTINGS_SHORTCUT_MAPPER: isize = 603;
pub const SETTINGS_IMPORT_THEME: isize = 605;
pub const SETTINGS_EDIT_CONTEXT_MENU: isize = 606;
pub const SETTINGS_UDL: isize = 607;
pub const SETTINGS_IMPORT_UDL: isize = 609;
pub const SETTINGS_PRINT: isize = 610;

pub const MACRO_SAVE: isize = 704;
pub const MACRO_DELETE: isize = 705;


/// Tools ▸ MD5 / SHA-1 / SHA-256 / SHA-512: base + algo*3 + (0 generate,
/// 1 from files, 2 selection to clipboard)
pub const TOOL_HASH_BASE: isize = 1300;
// Tools ▸ JSON
pub const TOOL_JSON_FORMAT: isize = 1320;
pub const TOOL_JSON_COMPRESS: isize = 1321;
pub const TOOL_JSON_SORT: isize = 1322;
pub const TOOL_JSON_VALIDATE: isize = 1323;
pub const TOOL_JSON_SCHEMA_VALIDATE: isize = 1324;
pub const TOOL_JSON_SCHEMA_GENERATE: isize = 1325;
pub const TOOL_JSON_COPY_PATH: isize = 1326;
pub const TOOL_JSON_COPY_POINTER: isize = 1327;
pub const TOOL_JSON_GOTO_PATH: isize = 1328;
pub const TOOL_JSON_ESCAPE: isize = 1329;
pub const TOOL_JSON_UNESCAPE: isize = 1330;
pub const TOOL_JSON_TO_YAML: isize = 1331;
// Tools ▸ YAML
pub const TOOL_YAML_FORMAT: isize = 1340;
pub const TOOL_YAML_SORT: isize = 1341;
pub const TOOL_YAML_VALIDATE: isize = 1342;
pub const TOOL_YAML_SCHEMA_VALIDATE: isize = 1343;
pub const TOOL_YAML_SCHEMA_GENERATE: isize = 1344;
pub const TOOL_YAML_COPY_PATH: isize = 1345;
pub const TOOL_YAML_GOTO_PATH: isize = 1346;
pub const TOOL_YAML_TO_JSON: isize = 1347;
/// All JSON/YAML tool commands.
pub const TOOL_JSON_YAML_RANGE: std::ops::Range<isize> = 1320..1350;

// Tools ▸ XML
pub const TOOL_XML_FORMAT: isize = 1350;
pub const TOOL_XML_LINEARIZE: isize = 1351;
pub const TOOL_XML_CHECK: isize = 1352;
pub const TOOL_XML_VALIDATE: isize = 1353;
pub const TOOL_XML_XPATH: isize = 1354;
pub const TOOL_XML_COPY_XPATH: isize = 1355;
pub const TOOL_XML_ESCAPE: isize = 1356;
pub const TOOL_XML_UNESCAPE: isize = 1357;
pub const TOOL_XML_TO_JSON: isize = 1358;
/// All XML tool commands.
pub const TOOL_XML_RANGE: std::ops::Range<isize> = 1350..1360;


/// Window ▸ Sort By: +0 name A-Z, +1 name Z-A, +2 path A-Z, +3 path Z-A,
/// +4 type A-Z, +5 type Z-A, +6 length asc, +7 length desc, +8 mtime asc,
/// +9 mtime desc
pub const WINDOW_SORT_BASE: isize = 1500;
pub const WINDOW_WINDOWS: isize = 1510;
pub const WINDOW_RECENT: isize = 1511;

// Panel commands
pub const DOCK_SELECT_BASE: isize = 16000;
pub const PANEL_EXPAND_ALL: isize = 16050;
pub const PANEL_COLLAPSE_ALL: isize = 16051;
pub const FUNCLIST_RELOAD: isize = 16100;
pub const FUNCLIST_SORT: isize = 16101;
pub const FUNCLIST_FILTER: isize = 16102;
pub const FUNCLIST_COPY: isize = 16103;
pub const DOCLIST_CLOSE: isize = 16104;
pub const WS_ADD_FOLDER: isize = 16110;
pub const WS_REMOVE_ALL: isize = 16111;
pub const WS_REFRESH: isize = 16112;
pub const WS_REMOVE: isize = 16113;
pub const WS_COPY_PATH: isize = 16114;
pub const WS_COPY_NAME: isize = 16115;
pub const WS_REVEAL: isize = 16116;
pub const WS_FIND_IN_FILES: isize = 16117;
pub const WS_OPEN: isize = 16118;
pub const WS_TERMINAL: isize = 16119;
pub const PROJ_NEW_WS: isize = 16130;
pub const PROJ_OPEN_WS: isize = 16131;
pub const PROJ_RELOAD_WS: isize = 16132;
pub const PROJ_SAVE_WS: isize = 16133;
pub const PROJ_SAVEAS_WS: isize = 16134;
pub const PROJ_SAVECOPY_WS: isize = 16135;
pub const PROJ_ADD_PROJECT: isize = 16136;
pub const PROJ_RENAME: isize = 16137;
pub const PROJ_ADD_FOLDER: isize = 16138;
pub const PROJ_ADD_FILES: isize = 16139;
pub const PROJ_ADD_DIR: isize = 16140;
pub const PROJ_REMOVE: isize = 16141;
pub const PROJ_MOVE_UP: isize = 16142;
pub const PROJ_MOVE_DOWN: isize = 16143;
pub const PROJ_OPEN_FILE: isize = 16144;
pub const PROJ_MODIFY_PATH: isize = 16145;
pub const CLIP_CLEAR: isize = 16150;
pub const CLIP_INSERT: isize = 16151;
pub const CLIP_REMOVE: isize = 16152;
pub const PROJ_MENU_BASE: isize = 16160;
pub const PROJ_EDIT_MENU_BASE: isize = 16170;
pub const INCSEARCH_BASE: isize = 16200;

/// Macro ▸ saved macros
pub const MACRO_SAVED_BASE: isize = 17000;
/// Language ▸ User Defined Language ▸ (index)
pub const LANG_UDL_BASE: isize = 18000;
pub const LANG_UDL_FOLDER: isize = 17999;

pub fn is_panel_command(id: isize) -> bool {
    id == DOCK_CLOSE || (DOCK_SELECT_BASE..MACRO_SAVED_BASE).contains(&id)
}

/// Commands whose effect can be recorded in a macro (like Notepad++, which
/// records menu commands of the Edit menu along with Scintilla messages).
pub fn is_recordable(id: isize) -> bool {
    (200..278).contains(&id) && !matches!(id, EDIT_COLUMN_EDITOR | EDIT_SET_READONLY | EDIT_COPY_FULLPATH | EDIT_COPY_FILENAME | EDIT_COPY_DIRPATH | EDIT_SEARCH_ON_INTERNET | EDIT_OPEN_SELECTED_FILE | EDIT_INSERT_DATETIME_CUSTOM)
        || matches!(id, SEARCH_FIND_NEXT | SEARCH_FIND_PREV | SEARCH_SELECT_FIND_NEXT | SEARCH_SELECT_FIND_PREV)
}
