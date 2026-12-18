#![allow(dead_code)]
//! Plugin host — the Rust counterpart of Notepad++'s `PluginsManager`
//! (PowerEditor/src/MISC/PluginsManager/PluginsManager.cpp).
//!
//! Plugins are macOS dynamic libraries laid out as `<dir>/<Name>/<Name>.dylib`
//! and written against `plugins/include/RustyNotepadPlugin.h`, which mirrors
//! Notepad++'s `PluginInterface.h` + `Notepad_plus_msgs.h` (same exports,
//! same `NPPM_*` / `NPPN_*` numbers, UTF-8 strings instead of `wchar_t`).
//!
//! Since there is no Win32 `SendMessage`, the `NppData` handed to `setInfo`
//! carries a `sendMessage` function pointer ([`host_send_message`]). The three
//! handles in `NppData` are opaque tokens ([`handle_of`]); every message a
//! plugin sends is routed to the message handler the application installs
//! with [`set_shared_message_handler`] (re-entrant, recommended) or
//! [`set_message_handler`] (an `FnMut`, not re-entrant).
//!
//! The manager does not own the application: the app answers `NPPM_*`
//! messages (and forwards `SCI_*` ones to the right Scintilla view) in its
//! handler, calls [`PluginManager::notify`] for `NPPN_*` events and
//! [`PluginManager::forward_sci_notification`] for Scintilla notifications,
//! and builds the Plugins menu from [`PluginManager::plugins`].
//!
//! All of this is main-thread only (handlers are thread-local).

use crate::sci::SCNotification;
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

// ---------------------------------------------------------------------------
// Notepad++ message / notification numbers
// ---------------------------------------------------------------------------

/// Every `#define` of `RustyNotepadPlugin.h` (i.e. of Notepad++'s
/// `Notepad_plus_msgs.h`) as a Rust constant, with identical values.
#[allow(non_upper_case_globals)]
pub mod nppm {
    pub const WM_USER: u32 = 1024; // 0x0400
    pub const MB_OK: u32 = 0; // 0x00000000U
    pub const MB_OKCANCEL: u32 = 1; // 0x00000001U
    pub const MB_YESNOCANCEL: u32 = 3; // 0x00000003U
    pub const MB_YESNO: u32 = 4; // 0x00000004U
    pub const MB_ICONERROR: u32 = 16; // 0x00000010U
    pub const MB_ICONSTOP: u32 = 16; // MB_ICONERROR
    pub const MB_ICONQUESTION: u32 = 32; // 0x00000020U
    pub const MB_ICONWARNING: u32 = 48; // 0x00000030U
    pub const MB_ICONEXCLAMATION: u32 = 48; // MB_ICONWARNING
    pub const MB_ICONINFORMATION: u32 = 64; // 0x00000040U
    pub const IDOK: u32 = 1; // 1
    pub const IDCANCEL: u32 = 2; // 2
    pub const IDYES: u32 = 6; // 6
    pub const IDNO: u32 = 7; // 7
    pub const NPPMSG: u32 = 2024; // (WM_USER + 1000)
    pub const NPPM_GETCURRENTSCINTILLA: u32 = 2028; // (NPPMSG + 4)
    pub const NPPM_GETCURRENTLANGTYPE: u32 = 2029; // (NPPMSG + 5)
    pub const NPPM_SETCURRENTLANGTYPE: u32 = 2030; // (NPPMSG + 6)
    pub const NPPM_GETNBOPENFILES: u32 = 2031; // (NPPMSG + 7)
    pub const ALL_OPEN_FILES: u32 = 0; // 0
    pub const PRIMARY_VIEW: u32 = 1; // 1
    pub const SECOND_VIEW: u32 = 2; // 2
    pub const NPPM_GETOPENFILENAMES_DEPRECATED: u32 = 2032; // (NPPMSG + 8)
    pub const NPPM_MODELESSDIALOG: u32 = 2036; // (NPPMSG + 12)
    pub const MODELESSDIALOGADD: u32 = 0; // 0
    pub const MODELESSDIALOGREMOVE: u32 = 1; // 1
    pub const NPPM_GETNBSESSIONFILES: u32 = 2037; // (NPPMSG + 13)
    pub const NPPM_GETSESSIONFILES: u32 = 2038; // (NPPMSG + 14)
    pub const NPPM_SAVESESSION: u32 = 2039; // (NPPMSG + 15)
    pub const NPPM_SAVECURRENTSESSION: u32 = 2040; // (NPPMSG + 16)
    pub const NPPM_GETOPENFILENAMESPRIMARY_DEPRECATED: u32 = 2041; // (NPPMSG + 17)
    pub const NPPM_GETOPENFILENAMESSECOND_DEPRECATED: u32 = 2042; // (NPPMSG + 18)
    pub const NPPM_CREATESCINTILLAHANDLE: u32 = 2044; // (NPPMSG + 20)
    pub const NPPM_DESTROYSCINTILLAHANDLE_DEPRECATED: u32 = 2045; // (NPPMSG + 21)
    pub const NPPM_GETNBUSERLANG: u32 = 2046; // (NPPMSG + 22)
    pub const NPPM_GETCURRENTDOCINDEX: u32 = 2047; // (NPPMSG + 23)
    pub const MAIN_VIEW: u32 = 0; // 0
    pub const SUB_VIEW: u32 = 1; // 1
    pub const NPPM_SETSTATUSBAR: u32 = 2048; // (NPPMSG + 24)
    pub const STATUSBAR_DOC_TYPE: u32 = 0; // 0
    pub const STATUSBAR_DOC_SIZE: u32 = 1; // 1
    pub const STATUSBAR_CUR_POS: u32 = 2; // 2
    pub const STATUSBAR_EOF_FORMAT: u32 = 3; // 3
    pub const STATUSBAR_UNICODE_TYPE: u32 = 4; // 4
    pub const STATUSBAR_TYPING_MODE: u32 = 5; // 5
    pub const NPPM_GETMENUHANDLE: u32 = 2049; // (NPPMSG + 25)
    pub const NPPPLUGINMENU: u32 = 0; // 0
    pub const NPPMAINMENU: u32 = 1; // 1
    pub const NPPM_ENCODESCI: u32 = 2050; // (NPPMSG + 26)
    pub const NPPM_DECODESCI: u32 = 2051; // (NPPMSG + 27)
    pub const NPPM_ACTIVATEDOC: u32 = 2052; // (NPPMSG + 28)
    pub const NPPM_LAUNCHFINDINFILESDLG: u32 = 2053; // (NPPMSG + 29)
    pub const NPPM_DMMSHOW: u32 = 2054; // (NPPMSG + 30)
    pub const NPPM_DMMHIDE: u32 = 2055; // (NPPMSG + 31)
    pub const NPPM_DMMUPDATEDISPINFO: u32 = 2056; // (NPPMSG + 32)
    pub const NPPM_DMMREGASDCKDLG: u32 = 2057; // (NPPMSG + 33)
    pub const NPPM_LOADSESSION: u32 = 2058; // (NPPMSG + 34)
    pub const NPPM_DMMVIEWOTHERTAB: u32 = 2059; // (NPPMSG + 35)
    pub const NPPM_RELOADFILE: u32 = 2060; // (NPPMSG + 36)
    pub const NPPM_SWITCHTOFILE: u32 = 2061; // (NPPMSG + 37)
    pub const NPPM_SAVECURRENTFILE: u32 = 2062; // (NPPMSG + 38)
    pub const NPPM_SAVEALLFILES: u32 = 2063; // (NPPMSG + 39)
    pub const NPPM_SETMENUITEMCHECK: u32 = 2064; // (NPPMSG + 40)
    pub const NPPM_ADDTOOLBARICON_DEPRECATED: u32 = 2065; // (NPPMSG + 41)
    pub const NPPM_GETWINDOWSVERSION: u32 = 2066; // (NPPMSG + 42)
    pub const NPPM_DMMGETPLUGINHWNDBYNAME: u32 = 2067; // (NPPMSG + 43)
    pub const NPPM_MAKECURRENTBUFFERDIRTY: u32 = 2068; // (NPPMSG + 44)
    pub const NPPM_GETENABLETHEMETEXTUREFUNC_DEPRECATED: u32 = 2069; // (NPPMSG + 45)
    pub const NPPM_GETPLUGINSCONFIGDIR: u32 = 2070; // (NPPMSG + 46)
    pub const NPPM_MSGTOPLUGIN: u32 = 2071; // (NPPMSG + 47)
    pub const NPPM_MENUCOMMAND: u32 = 2072; // (NPPMSG + 48)
    pub const NPPM_TRIGGERTABBARCONTEXTMENU: u32 = 2073; // (NPPMSG + 49)
    pub const NPPM_GETNPPVERSION: u32 = 2074; // (NPPMSG + 50)
    pub const NPPM_HIDETABBAR: u32 = 2075; // (NPPMSG + 51)
    pub const NPPM_ISTABBARHIDDEN: u32 = 2076; // (NPPMSG + 52)
    pub const NPPM_GETPOSFROMBUFFERID: u32 = 2081; // (NPPMSG + 57)
    pub const NPPM_GETFULLPATHFROMBUFFERID: u32 = 2082; // (NPPMSG + 58)
    pub const NPPM_GETBUFFERIDFROMPOS: u32 = 2083; // (NPPMSG + 59)
    pub const NPPM_GETCURRENTBUFFERID: u32 = 2084; // (NPPMSG + 60)
    pub const NPPM_RELOADBUFFERID: u32 = 2085; // (NPPMSG + 61)
    pub const NPPM_GETBUFFERLANGTYPE: u32 = 2088; // (NPPMSG + 64)
    pub const NPPM_SETBUFFERLANGTYPE: u32 = 2089; // (NPPMSG + 65)
    pub const NPPM_GETBUFFERENCODING: u32 = 2090; // (NPPMSG + 66)
    pub const NPPM_SETBUFFERENCODING: u32 = 2091; // (NPPMSG + 67)
    pub const NPPM_GETBUFFERFORMAT: u32 = 2092; // (NPPMSG + 68)
    pub const NPPM_SETBUFFERFORMAT: u32 = 2093; // (NPPMSG + 69)
    pub const NPPM_HIDETOOLBAR: u32 = 2094; // (NPPMSG + 70)
    pub const NPPM_ISTOOLBARHIDDEN: u32 = 2095; // (NPPMSG + 71)
    pub const NPPM_HIDEMENU: u32 = 2096; // (NPPMSG + 72)
    pub const NPPM_ISMENUHIDDEN: u32 = 2097; // (NPPMSG + 73)
    pub const NPPM_HIDESTATUSBAR: u32 = 2098; // (NPPMSG + 74)
    pub const NPPM_ISSTATUSBARHIDDEN: u32 = 2099; // (NPPMSG + 75)
    pub const NPPM_GETSHORTCUTBYCMDID: u32 = 2100; // (NPPMSG + 76)
    pub const NPPM_DOOPEN: u32 = 2101; // (NPPMSG + 77)
    pub const NPPM_SAVECURRENTFILEAS: u32 = 2102; // (NPPMSG + 78)
    pub const NPPM_GETCURRENTNATIVELANGENCODING: u32 = 2103; // (NPPMSG + 79)
    pub const NPPM_ALLOCATESUPPORTED_DEPRECATED: u32 = 2104; // (NPPMSG + 80)
    pub const NPPM_ALLOCATECMDID: u32 = 2105; // (NPPMSG + 81)
    pub const NPPM_ALLOCATEMARKER: u32 = 2106; // (NPPMSG + 82)
    pub const NPPM_GETLANGUAGENAME: u32 = 2107; // (NPPMSG + 83)
    pub const NPPM_GETLANGUAGEDESC: u32 = 2108; // (NPPMSG + 84)
    pub const NPPM_SHOWDOCLIST: u32 = 2109; // (NPPMSG + 85)
    pub const NPPM_ISDOCLISTSHOWN: u32 = 2110; // (NPPMSG + 86)
    pub const NPPM_GETAPPDATAPLUGINSALLOWED: u32 = 2111; // (NPPMSG + 87)
    pub const NPPM_GETCURRENTVIEW: u32 = 2112; // (NPPMSG + 88)
    pub const NPPM_DOCLISTDISABLEEXTCOLUMN: u32 = 2113; // (NPPMSG + 89)
    pub const NPPM_DOCLISTDISABLEPATHCOLUMN: u32 = 2126; // (NPPMSG + 102)
    pub const NPPM_GETEDITORDEFAULTFOREGROUNDCOLOR: u32 = 2114; // (NPPMSG + 90)
    pub const NPPM_GETEDITORDEFAULTBACKGROUNDCOLOR: u32 = 2115; // (NPPMSG + 91)
    pub const NPPM_SETSMOOTHFONT: u32 = 2116; // (NPPMSG + 92)
    pub const NPPM_SETEDITORBORDEREDGE: u32 = 2117; // (NPPMSG + 93)
    pub const NPPM_SAVEFILE: u32 = 2118; // (NPPMSG + 94)
    pub const NPPM_DISABLEAUTOUPDATE: u32 = 2119; // (NPPMSG + 95)
    pub const NPPM_REMOVESHORTCUTBYCMDID: u32 = 2120; // (NPPMSG + 96)
    pub const NPPM_GETPLUGINHOMEPATH: u32 = 2121; // (NPPMSG + 97)
    pub const NPPM_GETSETTINGSONCLOUDPATH: u32 = 2122; // (NPPMSG + 98)
    pub const NPPM_SETLINENUMBERWIDTHMODE: u32 = 2123; // (NPPMSG + 99)
    pub const LINENUMWIDTH_DYNAMIC: u32 = 0; // 0
    pub const LINENUMWIDTH_CONSTANT: u32 = 1; // 1
    pub const NPPM_GETLINENUMBERWIDTHMODE: u32 = 2124; // (NPPMSG + 100)
    pub const NPPM_ADDTOOLBARICON_FORDARKMODE: u32 = 2125; // (NPPMSG + 101)
    pub const NPPM_GETEXTERNALLEXERAUTOINDENTMODE: u32 = 2127; // (NPPMSG + 103)
    pub const NPPM_SETEXTERNALLEXERAUTOINDENTMODE: u32 = 2128; // (NPPMSG + 104)
    pub const NPPM_ISAUTOINDENTON: u32 = 2129; // (NPPMSG + 105)
    pub const NPPM_GETCURRENTMACROSTATUS: u32 = 2130; // (NPPMSG + 106)
    pub const NPPM_ISDARKMODEENABLED: u32 = 2131; // (NPPMSG + 107)
    pub const NPPM_GETDARKMODECOLORS: u32 = 2132; // (NPPMSG + 108)
    pub const NPPM_GETCURRENTCMDLINE: u32 = 2133; // (NPPMSG + 109)
    pub const NPPM_CREATELEXER: u32 = 2134; // (NPPMSG + 110)
    pub const NPPM_GETBOOKMARKID: u32 = 2135; // (NPPMSG + 111)
    pub const NPPM_DARKMODESUBCLASSANDTHEME: u32 = 2136; // (NPPMSG + 112)
    pub const NPPM_ALLOCATEINDICATOR: u32 = 2137; // (NPPMSG + 113)
    pub const NPPM_GETTABCOLORID: u32 = 2138; // (NPPMSG + 114)
    pub const NPPM_SETUNTITLEDNAME: u32 = 2139; // (NPPMSG + 115)
    pub const NPPM_GETNATIVELANGFILENAME: u32 = 2140; // (NPPMSG + 116)
    pub const NPPM_ADDSCNMODIFIEDFLAGS: u32 = 2141; // (NPPMSG + 117)
    pub const NPPM_GETTOOLBARICONSETCHOICE: u32 = 2142; // (NPPMSG + 118)
    pub const NPPM_GETNPPSETTINGSDIRPATH: u32 = 2143; // (NPPMSG + 119)
    pub const VAR_NOT_RECOGNIZED: u32 = 0; // 0
    pub const FULL_CURRENT_PATH: u32 = 1; // 1
    pub const CURRENT_DIRECTORY: u32 = 2; // 2
    pub const FILE_NAME: u32 = 3; // 3
    pub const NAME_PART: u32 = 4; // 4
    pub const EXT_PART: u32 = 5; // 5
    pub const CURRENT_WORD: u32 = 6; // 6
    pub const NPP_DIRECTORY: u32 = 7; // 7
    pub const CURRENT_LINE: u32 = 8; // 8
    pub const CURRENT_COLUMN: u32 = 9; // 9
    pub const NPP_FULL_FILE_PATH: u32 = 10; // 10
    pub const GETFILENAMEATCURSOR: u32 = 11; // 11
    pub const CURRENT_LINESTR: u32 = 12; // 12
    pub const RUNCOMMAND_USER: u32 = 4024; // (WM_USER + 3000)
    pub const NPPM_GETFULLCURRENTPATH: u32 = 4025; // (RUNCOMMAND_USER + FULL_CURRENT_PATH)
    pub const NPPM_GETCURRENTDIRECTORY: u32 = 4026; // (RUNCOMMAND_USER + CURRENT_DIRECTORY)
    pub const NPPM_GETFILENAME: u32 = 4027; // (RUNCOMMAND_USER + FILE_NAME)
    pub const NPPM_GETNAMEPART: u32 = 4028; // (RUNCOMMAND_USER + NAME_PART)
    pub const NPPM_GETEXTPART: u32 = 4029; // (RUNCOMMAND_USER + EXT_PART)
    pub const NPPM_GETCURRENTWORD: u32 = 4030; // (RUNCOMMAND_USER + CURRENT_WORD)
    pub const NPPM_GETNPPDIRECTORY: u32 = 4031; // (RUNCOMMAND_USER + NPP_DIRECTORY)
    pub const NPPM_GETNPPFULLFILEPATH: u32 = 4034; // (RUNCOMMAND_USER + NPP_FULL_FILE_PATH)
    pub const NPPM_GETFILENAMEATCURSOR: u32 = 4035; // (RUNCOMMAND_USER + GETFILENAMEATCURSOR)
    pub const NPPM_GETCURRENTLINESTR: u32 = 4036; // (RUNCOMMAND_USER + CURRENT_LINESTR)
    pub const NPPM_GETCURRENTLINE: u32 = 4032; // (RUNCOMMAND_USER + CURRENT_LINE)
    pub const NPPM_GETCURRENTCOLUMN: u32 = 4033; // (RUNCOMMAND_USER + CURRENT_COLUMN)
    pub const NPPN_FIRST: u32 = 1000; // 1000
    pub const NPPN_READY: u32 = 1001; // (NPPN_FIRST + 1)
    pub const NPPN_TBMODIFICATION: u32 = 1002; // (NPPN_FIRST + 2)
    pub const NPPN_FILEBEFORECLOSE: u32 = 1003; // (NPPN_FIRST + 3)
    pub const NPPN_FILEOPENED: u32 = 1004; // (NPPN_FIRST + 4)
    pub const NPPN_FILECLOSED: u32 = 1005; // (NPPN_FIRST + 5)
    pub const NPPN_FILEBEFOREOPEN: u32 = 1006; // (NPPN_FIRST + 6)
    pub const NPPN_FILEBEFORESAVE: u32 = 1007; // (NPPN_FIRST + 7)
    pub const NPPN_FILESAVED: u32 = 1008; // (NPPN_FIRST + 8)
    pub const NPPN_SHUTDOWN: u32 = 1009; // (NPPN_FIRST + 9)
    pub const NPPN_BUFFERACTIVATED: u32 = 1010; // (NPPN_FIRST + 10)
    pub const NPPN_LANGCHANGED: u32 = 1011; // (NPPN_FIRST + 11)
    pub const NPPN_WORDSTYLESUPDATED: u32 = 1012; // (NPPN_FIRST + 12)
    pub const NPPN_SHORTCUTREMAPPED: u32 = 1013; // (NPPN_FIRST + 13)
    pub const NPPN_FILEBEFORELOAD: u32 = 1014; // (NPPN_FIRST + 14)
    pub const NPPN_FILELOADFAILED: u32 = 1015; // (NPPN_FIRST + 15)
    pub const NPPN_READONLYCHANGED: u32 = 1016; // (NPPN_FIRST + 16)
    pub const DOCSTATUS_READONLY: u32 = 1; // 1
    pub const DOCSTATUS_BUFFERDIRTY: u32 = 2; // 2
    pub const NPPN_DOCORDERCHANGED: u32 = 1017; // (NPPN_FIRST + 17)
    pub const NPPN_SNAPSHOTDIRTYFILELOADED: u32 = 1018; // (NPPN_FIRST + 18)
    pub const NPPN_BEFORESHUTDOWN: u32 = 1019; // (NPPN_FIRST + 19)
    pub const NPPN_CANCELSHUTDOWN: u32 = 1020; // (NPPN_FIRST + 20)
    pub const NPPN_FILEBEFORERENAME: u32 = 1021; // (NPPN_FIRST + 21)
    pub const NPPN_FILERENAMECANCEL: u32 = 1022; // (NPPN_FIRST + 22)
    pub const NPPN_FILERENAMED: u32 = 1023; // (NPPN_FIRST + 23)
    pub const NPPN_FILEBEFOREDELETE: u32 = 1024; // (NPPN_FIRST + 24)
    pub const NPPN_FILEDELETEFAILED: u32 = 1025; // (NPPN_FIRST + 25)
    pub const NPPN_FILEDELETED: u32 = 1026; // (NPPN_FIRST + 26)
    pub const NPPN_DARKMODECHANGED: u32 = 1027; // (NPPN_FIRST + 27)
    pub const NPPN_CMDLINEPLUGINMSG: u32 = 1028; // (NPPN_FIRST + 28)
    pub const NPPN_EXTERNALLEXERBUFFER: u32 = 1029; // (NPPN_FIRST + 29)
    pub const NPPN_GLOBALMODIFIED: u32 = 1030; // (NPPN_FIRST + 30)
    pub const NPPN_NATIVELANGCHANGED: u32 = 1031; // (NPPN_FIRST + 31)
    pub const NPPN_TOOLBARICONSETCHANGED: u32 = 1032; // (NPPN_FIRST + 32)
    pub const RNPPM_FIRST: u32 = 6024; // (WM_USER + 5000)
    pub const RNPPM_MESSAGEBOX: u32 = 6025; // (RNPPM_FIRST + 1)
    // enum LangType
    pub const L_TEXT: i32 = 0;
    pub const L_PHP: i32 = 1;
    pub const L_C: i32 = 2;
    pub const L_CPP: i32 = 3;
    pub const L_CS: i32 = 4;
    pub const L_OBJC: i32 = 5;
    pub const L_JAVA: i32 = 6;
    pub const L_RC: i32 = 7;
    pub const L_HTML: i32 = 8;
    pub const L_XML: i32 = 9;
    pub const L_MAKEFILE: i32 = 10;
    pub const L_PASCAL: i32 = 11;
    pub const L_BATCH: i32 = 12;
    pub const L_INI: i32 = 13;
    pub const L_ASCII: i32 = 14;
    pub const L_USER: i32 = 15;
    pub const L_ASP: i32 = 16;
    pub const L_SQL: i32 = 17;
    pub const L_VB: i32 = 18;
    pub const L_JS_EMBEDDED: i32 = 19;
    pub const L_CSS: i32 = 20;
    pub const L_PERL: i32 = 21;
    pub const L_PYTHON: i32 = 22;
    pub const L_LUA: i32 = 23;
    pub const L_TEX: i32 = 24;
    pub const L_FORTRAN: i32 = 25;
    pub const L_BASH: i32 = 26;
    pub const L_FLASH: i32 = 27;
    pub const L_NSIS: i32 = 28;
    pub const L_TCL: i32 = 29;
    pub const L_LISP: i32 = 30;
    pub const L_SCHEME: i32 = 31;
    pub const L_ASM: i32 = 32;
    pub const L_DIFF: i32 = 33;
    pub const L_PROPS: i32 = 34;
    pub const L_PS: i32 = 35;
    pub const L_RUBY: i32 = 36;
    pub const L_SMALLTALK: i32 = 37;
    pub const L_VHDL: i32 = 38;
    pub const L_KIX: i32 = 39;
    pub const L_AU3: i32 = 40;
    pub const L_CAML: i32 = 41;
    pub const L_ADA: i32 = 42;
    pub const L_VERILOG: i32 = 43;
    pub const L_MATLAB: i32 = 44;
    pub const L_HASKELL: i32 = 45;
    pub const L_INNO: i32 = 46;
    pub const L_SEARCHRESULT: i32 = 47;
    pub const L_CMAKE: i32 = 48;
    pub const L_YAML: i32 = 49;
    pub const L_COBOL: i32 = 50;
    pub const L_GUI4CLI: i32 = 51;
    pub const L_D: i32 = 52;
    pub const L_POWERSHELL: i32 = 53;
    pub const L_R: i32 = 54;
    pub const L_JSP: i32 = 55;
    pub const L_COFFEESCRIPT: i32 = 56;
    pub const L_JSON: i32 = 57;
    pub const L_JAVASCRIPT: i32 = 58;
    pub const L_FORTRAN_77: i32 = 59;
    pub const L_BAANC: i32 = 60;
    pub const L_SREC: i32 = 61;
    pub const L_IHEX: i32 = 62;
    pub const L_TEHEX: i32 = 63;
    pub const L_SWIFT: i32 = 64;
    pub const L_ASN1: i32 = 65;
    pub const L_AVS: i32 = 66;
    pub const L_BLITZBASIC: i32 = 67;
    pub const L_PUREBASIC: i32 = 68;
    pub const L_FREEBASIC: i32 = 69;
    pub const L_CSOUND: i32 = 70;
    pub const L_ERLANG: i32 = 71;
    pub const L_ESCRIPT: i32 = 72;
    pub const L_FORTH: i32 = 73;
    pub const L_LATEX: i32 = 74;
    pub const L_MMIXAL: i32 = 75;
    pub const L_NIM: i32 = 76;
    pub const L_NNCRONTAB: i32 = 77;
    pub const L_OSCRIPT: i32 = 78;
    pub const L_REBOL: i32 = 79;
    pub const L_REGISTRY: i32 = 80;
    pub const L_RUST: i32 = 81;
    pub const L_SPICE: i32 = 82;
    pub const L_TXT2TAGS: i32 = 83;
    pub const L_VISUALPROLOG: i32 = 84;
    pub const L_TYPESCRIPT: i32 = 85;
    pub const L_JSON5: i32 = 86;
    pub const L_MSSQL: i32 = 87;
    pub const L_GDSCRIPT: i32 = 88;
    pub const L_HOLLYWOOD: i32 = 89;
    pub const L_GOLANG: i32 = 90;
    pub const L_RAKU: i32 = 91;
    pub const L_TOML: i32 = 92;
    pub const L_SAS: i32 = 93;
    pub const L_ERRORLIST: i32 = 94;
    pub const L_ESCSEQ: i32 = 95;
    pub const L_STTXT: i32 = 96;
    pub const L_EXTERNAL: i32 = 97;
    /// (name, value) of every NPPM_* / NPPN_* / RNPPM_* constant above, for checks and debugging.
    pub const ALL_MESSAGES: &[(&str, u32)] = &[
        ("NPPMSG", NPPMSG),
        ("NPPM_GETCURRENTSCINTILLA", NPPM_GETCURRENTSCINTILLA),
        ("NPPM_GETCURRENTLANGTYPE", NPPM_GETCURRENTLANGTYPE),
        ("NPPM_SETCURRENTLANGTYPE", NPPM_SETCURRENTLANGTYPE),
        ("NPPM_GETNBOPENFILES", NPPM_GETNBOPENFILES),
        ("NPPM_GETOPENFILENAMES_DEPRECATED", NPPM_GETOPENFILENAMES_DEPRECATED),
        ("NPPM_MODELESSDIALOG", NPPM_MODELESSDIALOG),
        ("NPPM_GETNBSESSIONFILES", NPPM_GETNBSESSIONFILES),
        ("NPPM_GETSESSIONFILES", NPPM_GETSESSIONFILES),
        ("NPPM_SAVESESSION", NPPM_SAVESESSION),
        ("NPPM_SAVECURRENTSESSION", NPPM_SAVECURRENTSESSION),
        ("NPPM_GETOPENFILENAMESPRIMARY_DEPRECATED", NPPM_GETOPENFILENAMESPRIMARY_DEPRECATED),
        ("NPPM_GETOPENFILENAMESSECOND_DEPRECATED", NPPM_GETOPENFILENAMESSECOND_DEPRECATED),
        ("NPPM_CREATESCINTILLAHANDLE", NPPM_CREATESCINTILLAHANDLE),
        ("NPPM_DESTROYSCINTILLAHANDLE_DEPRECATED", NPPM_DESTROYSCINTILLAHANDLE_DEPRECATED),
        ("NPPM_GETNBUSERLANG", NPPM_GETNBUSERLANG),
        ("NPPM_GETCURRENTDOCINDEX", NPPM_GETCURRENTDOCINDEX),
        ("NPPM_SETSTATUSBAR", NPPM_SETSTATUSBAR),
        ("NPPM_GETMENUHANDLE", NPPM_GETMENUHANDLE),
        ("NPPM_ENCODESCI", NPPM_ENCODESCI),
        ("NPPM_DECODESCI", NPPM_DECODESCI),
        ("NPPM_ACTIVATEDOC", NPPM_ACTIVATEDOC),
        ("NPPM_LAUNCHFINDINFILESDLG", NPPM_LAUNCHFINDINFILESDLG),
        ("NPPM_DMMSHOW", NPPM_DMMSHOW),
        ("NPPM_DMMHIDE", NPPM_DMMHIDE),
        ("NPPM_DMMUPDATEDISPINFO", NPPM_DMMUPDATEDISPINFO),
        ("NPPM_DMMREGASDCKDLG", NPPM_DMMREGASDCKDLG),
        ("NPPM_LOADSESSION", NPPM_LOADSESSION),
        ("NPPM_DMMVIEWOTHERTAB", NPPM_DMMVIEWOTHERTAB),
        ("NPPM_RELOADFILE", NPPM_RELOADFILE),
        ("NPPM_SWITCHTOFILE", NPPM_SWITCHTOFILE),
        ("NPPM_SAVECURRENTFILE", NPPM_SAVECURRENTFILE),
        ("NPPM_SAVEALLFILES", NPPM_SAVEALLFILES),
        ("NPPM_SETMENUITEMCHECK", NPPM_SETMENUITEMCHECK),
        ("NPPM_ADDTOOLBARICON_DEPRECATED", NPPM_ADDTOOLBARICON_DEPRECATED),
        ("NPPM_GETWINDOWSVERSION", NPPM_GETWINDOWSVERSION),
        ("NPPM_DMMGETPLUGINHWNDBYNAME", NPPM_DMMGETPLUGINHWNDBYNAME),
        ("NPPM_MAKECURRENTBUFFERDIRTY", NPPM_MAKECURRENTBUFFERDIRTY),
        ("NPPM_GETENABLETHEMETEXTUREFUNC_DEPRECATED", NPPM_GETENABLETHEMETEXTUREFUNC_DEPRECATED),
        ("NPPM_GETPLUGINSCONFIGDIR", NPPM_GETPLUGINSCONFIGDIR),
        ("NPPM_MSGTOPLUGIN", NPPM_MSGTOPLUGIN),
        ("NPPM_MENUCOMMAND", NPPM_MENUCOMMAND),
        ("NPPM_TRIGGERTABBARCONTEXTMENU", NPPM_TRIGGERTABBARCONTEXTMENU),
        ("NPPM_GETNPPVERSION", NPPM_GETNPPVERSION),
        ("NPPM_HIDETABBAR", NPPM_HIDETABBAR),
        ("NPPM_ISTABBARHIDDEN", NPPM_ISTABBARHIDDEN),
        ("NPPM_GETPOSFROMBUFFERID", NPPM_GETPOSFROMBUFFERID),
        ("NPPM_GETFULLPATHFROMBUFFERID", NPPM_GETFULLPATHFROMBUFFERID),
        ("NPPM_GETBUFFERIDFROMPOS", NPPM_GETBUFFERIDFROMPOS),
        ("NPPM_GETCURRENTBUFFERID", NPPM_GETCURRENTBUFFERID),
        ("NPPM_RELOADBUFFERID", NPPM_RELOADBUFFERID),
        ("NPPM_GETBUFFERLANGTYPE", NPPM_GETBUFFERLANGTYPE),
        ("NPPM_SETBUFFERLANGTYPE", NPPM_SETBUFFERLANGTYPE),
        ("NPPM_GETBUFFERENCODING", NPPM_GETBUFFERENCODING),
        ("NPPM_SETBUFFERENCODING", NPPM_SETBUFFERENCODING),
        ("NPPM_GETBUFFERFORMAT", NPPM_GETBUFFERFORMAT),
        ("NPPM_SETBUFFERFORMAT", NPPM_SETBUFFERFORMAT),
        ("NPPM_HIDETOOLBAR", NPPM_HIDETOOLBAR),
        ("NPPM_ISTOOLBARHIDDEN", NPPM_ISTOOLBARHIDDEN),
        ("NPPM_HIDEMENU", NPPM_HIDEMENU),
        ("NPPM_ISMENUHIDDEN", NPPM_ISMENUHIDDEN),
        ("NPPM_HIDESTATUSBAR", NPPM_HIDESTATUSBAR),
        ("NPPM_ISSTATUSBARHIDDEN", NPPM_ISSTATUSBARHIDDEN),
        ("NPPM_GETSHORTCUTBYCMDID", NPPM_GETSHORTCUTBYCMDID),
        ("NPPM_DOOPEN", NPPM_DOOPEN),
        ("NPPM_SAVECURRENTFILEAS", NPPM_SAVECURRENTFILEAS),
        ("NPPM_GETCURRENTNATIVELANGENCODING", NPPM_GETCURRENTNATIVELANGENCODING),
        ("NPPM_ALLOCATESUPPORTED_DEPRECATED", NPPM_ALLOCATESUPPORTED_DEPRECATED),
        ("NPPM_ALLOCATECMDID", NPPM_ALLOCATECMDID),
        ("NPPM_ALLOCATEMARKER", NPPM_ALLOCATEMARKER),
        ("NPPM_GETLANGUAGENAME", NPPM_GETLANGUAGENAME),
        ("NPPM_GETLANGUAGEDESC", NPPM_GETLANGUAGEDESC),
        ("NPPM_SHOWDOCLIST", NPPM_SHOWDOCLIST),
        ("NPPM_ISDOCLISTSHOWN", NPPM_ISDOCLISTSHOWN),
        ("NPPM_GETAPPDATAPLUGINSALLOWED", NPPM_GETAPPDATAPLUGINSALLOWED),
        ("NPPM_GETCURRENTVIEW", NPPM_GETCURRENTVIEW),
        ("NPPM_DOCLISTDISABLEEXTCOLUMN", NPPM_DOCLISTDISABLEEXTCOLUMN),
        ("NPPM_DOCLISTDISABLEPATHCOLUMN", NPPM_DOCLISTDISABLEPATHCOLUMN),
        ("NPPM_GETEDITORDEFAULTFOREGROUNDCOLOR", NPPM_GETEDITORDEFAULTFOREGROUNDCOLOR),
        ("NPPM_GETEDITORDEFAULTBACKGROUNDCOLOR", NPPM_GETEDITORDEFAULTBACKGROUNDCOLOR),
        ("NPPM_SETSMOOTHFONT", NPPM_SETSMOOTHFONT),
        ("NPPM_SETEDITORBORDEREDGE", NPPM_SETEDITORBORDEREDGE),
        ("NPPM_SAVEFILE", NPPM_SAVEFILE),
        ("NPPM_DISABLEAUTOUPDATE", NPPM_DISABLEAUTOUPDATE),
        ("NPPM_REMOVESHORTCUTBYCMDID", NPPM_REMOVESHORTCUTBYCMDID),
        ("NPPM_GETPLUGINHOMEPATH", NPPM_GETPLUGINHOMEPATH),
        ("NPPM_GETSETTINGSONCLOUDPATH", NPPM_GETSETTINGSONCLOUDPATH),
        ("NPPM_SETLINENUMBERWIDTHMODE", NPPM_SETLINENUMBERWIDTHMODE),
        ("NPPM_GETLINENUMBERWIDTHMODE", NPPM_GETLINENUMBERWIDTHMODE),
        ("NPPM_ADDTOOLBARICON_FORDARKMODE", NPPM_ADDTOOLBARICON_FORDARKMODE),
        ("NPPM_GETEXTERNALLEXERAUTOINDENTMODE", NPPM_GETEXTERNALLEXERAUTOINDENTMODE),
        ("NPPM_SETEXTERNALLEXERAUTOINDENTMODE", NPPM_SETEXTERNALLEXERAUTOINDENTMODE),
        ("NPPM_ISAUTOINDENTON", NPPM_ISAUTOINDENTON),
        ("NPPM_GETCURRENTMACROSTATUS", NPPM_GETCURRENTMACROSTATUS),
        ("NPPM_ISDARKMODEENABLED", NPPM_ISDARKMODEENABLED),
        ("NPPM_GETDARKMODECOLORS", NPPM_GETDARKMODECOLORS),
        ("NPPM_GETCURRENTCMDLINE", NPPM_GETCURRENTCMDLINE),
        ("NPPM_CREATELEXER", NPPM_CREATELEXER),
        ("NPPM_GETBOOKMARKID", NPPM_GETBOOKMARKID),
        ("NPPM_DARKMODESUBCLASSANDTHEME", NPPM_DARKMODESUBCLASSANDTHEME),
        ("NPPM_ALLOCATEINDICATOR", NPPM_ALLOCATEINDICATOR),
        ("NPPM_GETTABCOLORID", NPPM_GETTABCOLORID),
        ("NPPM_SETUNTITLEDNAME", NPPM_SETUNTITLEDNAME),
        ("NPPM_GETNATIVELANGFILENAME", NPPM_GETNATIVELANGFILENAME),
        ("NPPM_ADDSCNMODIFIEDFLAGS", NPPM_ADDSCNMODIFIEDFLAGS),
        ("NPPM_GETTOOLBARICONSETCHOICE", NPPM_GETTOOLBARICONSETCHOICE),
        ("NPPM_GETNPPSETTINGSDIRPATH", NPPM_GETNPPSETTINGSDIRPATH),
        ("RUNCOMMAND_USER", RUNCOMMAND_USER),
        ("NPPM_GETFULLCURRENTPATH", NPPM_GETFULLCURRENTPATH),
        ("NPPM_GETCURRENTDIRECTORY", NPPM_GETCURRENTDIRECTORY),
        ("NPPM_GETFILENAME", NPPM_GETFILENAME),
        ("NPPM_GETNAMEPART", NPPM_GETNAMEPART),
        ("NPPM_GETEXTPART", NPPM_GETEXTPART),
        ("NPPM_GETCURRENTWORD", NPPM_GETCURRENTWORD),
        ("NPPM_GETNPPDIRECTORY", NPPM_GETNPPDIRECTORY),
        ("NPPM_GETNPPFULLFILEPATH", NPPM_GETNPPFULLFILEPATH),
        ("NPPM_GETFILENAMEATCURSOR", NPPM_GETFILENAMEATCURSOR),
        ("NPPM_GETCURRENTLINESTR", NPPM_GETCURRENTLINESTR),
        ("NPPM_GETCURRENTLINE", NPPM_GETCURRENTLINE),
        ("NPPM_GETCURRENTCOLUMN", NPPM_GETCURRENTCOLUMN),
        ("NPPN_FIRST", NPPN_FIRST),
        ("NPPN_READY", NPPN_READY),
        ("NPPN_TBMODIFICATION", NPPN_TBMODIFICATION),
        ("NPPN_FILEBEFORECLOSE", NPPN_FILEBEFORECLOSE),
        ("NPPN_FILEOPENED", NPPN_FILEOPENED),
        ("NPPN_FILECLOSED", NPPN_FILECLOSED),
        ("NPPN_FILEBEFOREOPEN", NPPN_FILEBEFOREOPEN),
        ("NPPN_FILEBEFORESAVE", NPPN_FILEBEFORESAVE),
        ("NPPN_FILESAVED", NPPN_FILESAVED),
        ("NPPN_SHUTDOWN", NPPN_SHUTDOWN),
        ("NPPN_BUFFERACTIVATED", NPPN_BUFFERACTIVATED),
        ("NPPN_LANGCHANGED", NPPN_LANGCHANGED),
        ("NPPN_WORDSTYLESUPDATED", NPPN_WORDSTYLESUPDATED),
        ("NPPN_SHORTCUTREMAPPED", NPPN_SHORTCUTREMAPPED),
        ("NPPN_FILEBEFORELOAD", NPPN_FILEBEFORELOAD),
        ("NPPN_FILELOADFAILED", NPPN_FILELOADFAILED),
        ("NPPN_READONLYCHANGED", NPPN_READONLYCHANGED),
        ("NPPN_DOCORDERCHANGED", NPPN_DOCORDERCHANGED),
        ("NPPN_SNAPSHOTDIRTYFILELOADED", NPPN_SNAPSHOTDIRTYFILELOADED),
        ("NPPN_BEFORESHUTDOWN", NPPN_BEFORESHUTDOWN),
        ("NPPN_CANCELSHUTDOWN", NPPN_CANCELSHUTDOWN),
        ("NPPN_FILEBEFORERENAME", NPPN_FILEBEFORERENAME),
        ("NPPN_FILERENAMECANCEL", NPPN_FILERENAMECANCEL),
        ("NPPN_FILERENAMED", NPPN_FILERENAMED),
        ("NPPN_FILEBEFOREDELETE", NPPN_FILEBEFOREDELETE),
        ("NPPN_FILEDELETEFAILED", NPPN_FILEDELETEFAILED),
        ("NPPN_FILEDELETED", NPPN_FILEDELETED),
        ("NPPN_DARKMODECHANGED", NPPN_DARKMODECHANGED),
        ("NPPN_CMDLINEPLUGINMSG", NPPN_CMDLINEPLUGINMSG),
        ("NPPN_EXTERNALLEXERBUFFER", NPPN_EXTERNALLEXERBUFFER),
        ("NPPN_GLOBALMODIFIED", NPPN_GLOBALMODIFIED),
        ("NPPN_NATIVELANGCHANGED", NPPN_NATIVELANGCHANGED),
        ("NPPN_TOOLBARICONSETCHANGED", NPPN_TOOLBARICONSETCHANGED),
        ("RNPPM_FIRST", RNPPM_FIRST),
        ("RNPPM_MESSAGEBOX", RNPPM_MESSAGEBOX),
    ];
    pub const ALL_LANG_TYPES: &[(&str, i32)] = &[
        ("L_TEXT", L_TEXT),
        ("L_PHP", L_PHP),
        ("L_C", L_C),
        ("L_CPP", L_CPP),
        ("L_CS", L_CS),
        ("L_OBJC", L_OBJC),
        ("L_JAVA", L_JAVA),
        ("L_RC", L_RC),
        ("L_HTML", L_HTML),
        ("L_XML", L_XML),
        ("L_MAKEFILE", L_MAKEFILE),
        ("L_PASCAL", L_PASCAL),
        ("L_BATCH", L_BATCH),
        ("L_INI", L_INI),
        ("L_ASCII", L_ASCII),
        ("L_USER", L_USER),
        ("L_ASP", L_ASP),
        ("L_SQL", L_SQL),
        ("L_VB", L_VB),
        ("L_JS_EMBEDDED", L_JS_EMBEDDED),
        ("L_CSS", L_CSS),
        ("L_PERL", L_PERL),
        ("L_PYTHON", L_PYTHON),
        ("L_LUA", L_LUA),
        ("L_TEX", L_TEX),
        ("L_FORTRAN", L_FORTRAN),
        ("L_BASH", L_BASH),
        ("L_FLASH", L_FLASH),
        ("L_NSIS", L_NSIS),
        ("L_TCL", L_TCL),
        ("L_LISP", L_LISP),
        ("L_SCHEME", L_SCHEME),
        ("L_ASM", L_ASM),
        ("L_DIFF", L_DIFF),
        ("L_PROPS", L_PROPS),
        ("L_PS", L_PS),
        ("L_RUBY", L_RUBY),
        ("L_SMALLTALK", L_SMALLTALK),
        ("L_VHDL", L_VHDL),
        ("L_KIX", L_KIX),
        ("L_AU3", L_AU3),
        ("L_CAML", L_CAML),
        ("L_ADA", L_ADA),
        ("L_VERILOG", L_VERILOG),
        ("L_MATLAB", L_MATLAB),
        ("L_HASKELL", L_HASKELL),
        ("L_INNO", L_INNO),
        ("L_SEARCHRESULT", L_SEARCHRESULT),
        ("L_CMAKE", L_CMAKE),
        ("L_YAML", L_YAML),
        ("L_COBOL", L_COBOL),
        ("L_GUI4CLI", L_GUI4CLI),
        ("L_D", L_D),
        ("L_POWERSHELL", L_POWERSHELL),
        ("L_R", L_R),
        ("L_JSP", L_JSP),
        ("L_COFFEESCRIPT", L_COFFEESCRIPT),
        ("L_JSON", L_JSON),
        ("L_JAVASCRIPT", L_JAVASCRIPT),
        ("L_FORTRAN_77", L_FORTRAN_77),
        ("L_BAANC", L_BAANC),
        ("L_SREC", L_SREC),
        ("L_IHEX", L_IHEX),
        ("L_TEHEX", L_TEHEX),
        ("L_SWIFT", L_SWIFT),
        ("L_ASN1", L_ASN1),
        ("L_AVS", L_AVS),
        ("L_BLITZBASIC", L_BLITZBASIC),
        ("L_PUREBASIC", L_PUREBASIC),
        ("L_FREEBASIC", L_FREEBASIC),
        ("L_CSOUND", L_CSOUND),
        ("L_ERLANG", L_ERLANG),
        ("L_ESCRIPT", L_ESCRIPT),
        ("L_FORTH", L_FORTH),
        ("L_LATEX", L_LATEX),
        ("L_MMIXAL", L_MMIXAL),
        ("L_NIM", L_NIM),
        ("L_NNCRONTAB", L_NNCRONTAB),
        ("L_OSCRIPT", L_OSCRIPT),
        ("L_REBOL", L_REBOL),
        ("L_REGISTRY", L_REGISTRY),
        ("L_RUST", L_RUST),
        ("L_SPICE", L_SPICE),
        ("L_TXT2TAGS", L_TXT2TAGS),
        ("L_VISUALPROLOG", L_VISUALPROLOG),
        ("L_TYPESCRIPT", L_TYPESCRIPT),
        ("L_JSON5", L_JSON5),
        ("L_MSSQL", L_MSSQL),
        ("L_GDSCRIPT", L_GDSCRIPT),
        ("L_HOLLYWOOD", L_HOLLYWOOD),
        ("L_GOLANG", L_GOLANG),
        ("L_RAKU", L_RAKU),
        ("L_TOML", L_TOML),
        ("L_SAS", L_SAS),
        ("L_ERRORLIST", L_ERRORLIST),
        ("L_ESCSEQ", L_ESCSEQ),
        ("L_STTXT", L_STTXT),
        ("L_EXTERNAL", L_EXTERNAL),
    ];

    /// Notepad++ resource.h ranges used by the plugin manager.
    pub const ID_PLUGINS_CMD: i32 = 22000;
    pub const ID_PLUGINS_CMD_LIMIT: i32 = 22999;
    pub const ID_PLUGINS_CMD_DYNAMIC: i32 = 23000;
    pub const ID_PLUGINS_CMD_DYNAMIC_LIMIT: i32 = 24999;
    pub const MARKER_PLUGINS: i32 = 1;
    pub const MARKER_PLUGINS_LIMIT: i32 = 15;
    pub const INDICATOR_PLUGINS: i32 = 9;
    pub const INDICATOR_PLUGINS_LIMIT: i32 = 20;
    /// `menuItemSize` of PluginInterface.h.
    pub const MENU_ITEM_SIZE: usize = 64;
}

// ---------------------------------------------------------------------------
// C ABI mirrors of RustyNotepadPlugin.h
// ---------------------------------------------------------------------------

/// `NppData::sendMessage`.
pub type SendMessageFn = unsafe extern "C" fn(*mut c_void, u32, usize, isize) -> isize;

/// `struct NppData` (PluginInterface.h + the Rusty Notepad `sendMessage` member).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NppData {
    pub npp_handle: *mut c_void,
    pub scintilla_main_handle: *mut c_void,
    pub scintilla_second_handle: *mut c_void,
    pub send_message: Option<SendMessageFn>,
}

/// `struct ShortcutKey` (bools read as bytes: a plugin may store any value).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ShortcutKey {
    pub is_ctrl: u8,
    pub is_alt: u8,
    pub is_shift: u8,
    pub key: u8,
}

/// `struct FuncItem`.
#[repr(C)]
pub struct FuncItem {
    pub item_name: [c_char; nppm::MENU_ITEM_SIZE],
    pub p_func: Option<unsafe extern "C" fn()>,
    pub cmd_id: c_int,
    pub init2check: u8,
    pub p_sh_key: *mut ShortcutKey,
}

/// `struct RnppMessageBox` — lParam of `RNPPM_MESSAGEBOX`.
#[repr(C)]
pub struct RnppMessageBox {
    pub text: *const c_char,
    pub caption: *const c_char,
    pub kind: u32,
}

type SetInfoFn = unsafe extern "C" fn(NppData);
type GetNameFn = unsafe extern "C" fn() -> *const c_char;
type GetFuncsArrayFn = unsafe extern "C" fn(*mut c_int) -> *mut FuncItem;
type BeNotifiedFn = unsafe extern "C" fn(*mut SCNotification);
type MessageProcFn = unsafe extern "C" fn(u32, usize, isize) -> isize;
/// `BOOL isUnicode()`: read only the low byte, which is correct whether the
/// plugin returns a C `int` or an Objective-C `BOOL` (bool / signed char).
type IsUnicodeFn = unsafe extern "C" fn() -> u8;

// ---------------------------------------------------------------------------
// dlopen
// ---------------------------------------------------------------------------

const RTLD_NOW: c_int = 0x2;
const RTLD_LOCAL: c_int = 0x4;

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn dlclose(handle: *mut c_void) -> c_int;
}

fn last_dl_error() -> String {
    unsafe {
        let e = dlerror();
        if e.is_null() {
            "unknown dlopen error".to_string()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

// ---------------------------------------------------------------------------
// Handles and message routing
// ---------------------------------------------------------------------------

/// Destination of a message sent by a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// `NppData::_nppHandle` — an `NPPM_*` (or `RNPPM_*`) message for the app.
    Npp,
    /// `NppData::_scintillaMainHandle` — a `SCI_*` message for the main view.
    SciMain,
    /// `NppData::_scintillaSecondHandle` — a `SCI_*` message for the second view.
    SciSecond,
}

/// Re-entrant-unsafe handler: `(target, msg, wParam, lParam) -> result`.
pub type MessageHandler = Box<dyn FnMut(Target, u32, usize, isize) -> isize>;
/// Re-entrant handler (may itself trigger plugin code that sends messages).
pub type SharedMessageHandler = Rc<dyn Fn(Target, u32, usize, isize) -> isize>;

/// Backing storage of the three handle tokens: one array, so the addresses are
/// guaranteed distinct, non-null and stable for the life of the process.
static HANDLE_TOKENS: [u8; 3] = [b'N', b'1', b'2'];

/// The opaque handle given to plugins for `t` (non-null, distinct per target).
pub fn handle_of(t: Target) -> *mut c_void {
    let i = match t {
        Target::Npp => 0,
        Target::SciMain => 1,
        Target::SciSecond => 2,
    };
    HANDLE_TOKENS[i..].as_ptr() as *mut c_void
}

/// Inverse of [`handle_of`]; `None` for any other pointer.
pub fn target_of(h: *const c_void) -> Option<Target> {
    [Target::Npp, Target::SciMain, Target::SciSecond]
        .into_iter()
        .find(|&t| handle_of(t) as *const c_void == h)
}

/// The `NppData` every plugin receives in `setInfo`.
pub fn npp_data() -> NppData {
    NppData {
        npp_handle: handle_of(Target::Npp),
        scintilla_main_handle: handle_of(Target::SciMain),
        scintilla_second_handle: handle_of(Target::SciSecond),
        send_message: Some(host_send_message),
    }
}

thread_local! {
    static MUT_HANDLER: RefCell<Option<MessageHandler>> = const { RefCell::new(None) };
    static SHARED_HANDLER: RefCell<Option<SharedMessageHandler>> = const { RefCell::new(None) };
    /// Bumped whenever a handler is installed / cleared, so a handler that
    /// replaces itself while running is not overwritten when it returns.
    static HANDLER_GEN: Cell<u64> = const { Cell::new(0) };
    static MUT_HANDLER_BUSY: Cell<bool> = const { Cell::new(false) };
    static NESTED_WARNED: Cell<bool> = const { Cell::new(false) };
}

fn bump_gen() {
    HANDLER_GEN.with(|g| g.set(g.get().wrapping_add(1)));
}

/// Install the application's message handler (`FnMut`). It is taken out of
/// its slot while it runs, so it may freely borrow app state; a message sent
/// *while it is running* (plugin code re-entered from inside the handler)
/// cannot reach it and gets 0 — use [`set_shared_message_handler`] when the
/// handler can call back into plugins (NPPM_SAVECURRENTFILE -> NPPN_FILESAVED
/// -> plugin -> sendMessage, NPPM_MSGTOPLUGIN, NPPM_MENUCOMMAND, ...).
pub fn set_message_handler(h: MessageHandler) {
    bump_gen();
    SHARED_HANDLER.with(|s| *s.borrow_mut() = None);
    MUT_HANDLER.with(|m| *m.borrow_mut() = Some(h));
}

/// Install a re-entrant handler (takes precedence over the `FnMut` one).
/// No borrow is held while it runs, so nested `sendMessage` calls reach it.
pub fn set_shared_message_handler(h: SharedMessageHandler) {
    bump_gen();
    MUT_HANDLER.with(|m| *m.borrow_mut() = None);
    SHARED_HANDLER.with(|s| *s.borrow_mut() = Some(h));
}

/// Remove any installed handler; plugin messages then return 0.
pub fn clear_message_handler() {
    bump_gen();
    MUT_HANDLER.with(|m| *m.borrow_mut() = None);
    SHARED_HANDLER.with(|s| *s.borrow_mut() = None);
}

/// Route one message to the installed handler (what `sendMessage` does once
/// the handle is resolved). Panics in the handler are caught and give 0.
pub fn dispatch(target: Target, msg: u32, w: usize, l: isize) -> isize {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    if let Some(h) = SHARED_HANDLER.with(|s| s.borrow().clone()) {
        return catch_unwind(AssertUnwindSafe(|| h(target, msg, w, l))).unwrap_or_else(|_| {
            eprintln!("plugins: message handler panicked on msg {msg}");
            0
        });
    }

    let gen = HANDLER_GEN.with(|g| g.get());
    let taken = MUT_HANDLER.with(|m| m.borrow_mut().take());
    let Some(mut h) = taken else {
        if MUT_HANDLER_BUSY.with(|b| b.get()) && !NESTED_WARNED.with(|w| w.replace(true)) {
            eprintln!(
                "plugins: nested sendMessage (msg {msg}) while the FnMut message handler is running; \
                 returning 0 (install a re-entrant handler with set_shared_message_handler)"
            );
        }
        return 0;
    };
    let was_busy = MUT_HANDLER_BUSY.with(|b| b.replace(true));
    let r = catch_unwind(AssertUnwindSafe(|| h(target, msg, w, l)));
    MUT_HANDLER_BUSY.with(|b| b.set(was_busy));
    if HANDLER_GEN.with(|g| g.get()) == gen {
        MUT_HANDLER.with(|m| {
            let mut slot = m.borrow_mut();
            if slot.is_none() {
                *slot = Some(h);
            }
        });
    }
    r.unwrap_or_else(|_| {
        eprintln!("plugins: message handler panicked on msg {msg}");
        0
    })
}

/// `NppData::sendMessage` — the function plugins call instead of Win32
/// `SendMessage`. Unknown handles answer 0.
pub unsafe extern "C" fn host_send_message(handle: *mut c_void, msg: u32, w: usize, l: isize) -> isize {
    match target_of(handle) {
        Some(t) => dispatch(t, msg, w, l),
        None => 0,
    }
}

// ---------------------------------------------------------------------------
// Helpers for the app's message handler
// ---------------------------------------------------------------------------

/// Copy `s` + NUL into `buf` (capacity `cap` bytes). False if it doesn't fit.
pub unsafe fn write_c_string(buf: *mut c_char, cap: usize, s: &str) -> bool {
    if buf.is_null() || s.len() >= cap {
        return false;
    }
    std::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, buf, s.len());
    *buf.add(s.len()) = 0;
    true
}

/// Answer an `NPPM_GETFULLCURRENTPATH`-style query (`RUNCOMMAND_USER + x`:
/// wParam = buffer size, lParam = buffer): TRUE on success, FALSE if the
/// buffer is too small. wParam 0 means "unknown size": the copy is then
/// limited to `UNSIZED_BUFFER_CAP` bytes (Notepad++ plugins use MAX_PATH
/// buffers there), never unbounded.
pub unsafe fn answer_string_bool(s: &str, w: usize, l: isize) -> isize {
    if l == 0 {
        return 0;
    }
    let cap = if w == 0 { UNSIZED_BUFFER_CAP } else { w };
    write_c_string(l as *mut c_char, cap, s) as isize
}

/// Largest copy into a plugin buffer whose size the message doesn't carry
/// (Windows MAX_PATH, what Notepad++ plugins allocate for such queries).
pub const UNSIZED_BUFFER_CAP: usize = 260;

/// Answer a "call with NULL to get the length" query (`NPPM_GETPLUGINHOMEPATH`,
/// `NPPM_GETNPPSETTINGSDIRPATH`, ...): returns the byte length, copies when
/// lParam != 0, and returns 0 if the buffer is too small.
pub unsafe fn answer_string_len(s: &str, w: usize, l: isize) -> isize {
    if l != 0 && !write_c_string(l as *mut c_char, w, s) {
        return 0;
    }
    s.len() as isize
}

/// Read a NUL-terminated UTF-8 string passed by a plugin (lossy).
pub unsafe fn read_c_string(p: isize) -> Option<String> {
    if p == 0 {
        None
    } else {
        Some(CStr::from_ptr(p as *const c_char).to_string_lossy().into_owned())
    }
}

/// Decode the lParam of `RNPPM_MESSAGEBOX`: `(text, caption, MB_* flags)`.
pub unsafe fn read_message_box(l: isize) -> Option<(String, String, u32)> {
    if l == 0 {
        return None;
    }
    let p = &*(l as *const RnppMessageBox);
    Some((
        read_c_string(p.text as isize).unwrap_or_default(),
        read_c_string(p.caption as isize).unwrap_or_default(),
        p.kind,
    ))
}

/// `~/Library/Application Support/Rusty Notepad/plugins`.
pub fn default_plugins_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Rusty Notepad").join("plugins"))
}

// ---------------------------------------------------------------------------
// Loaded plugins
// ---------------------------------------------------------------------------

/// A plugin command's default shortcut (`ShortcutKey`). `key` is a Windows
/// virtual-key code; `ctrl` should be mapped to the Command key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: u8,
}

/// One entry of a plugin's `FuncItem` array (= one Plugins-submenu item).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginCommand {
    pub name: String,
    /// `_pFunc == NULL`: the item is a menu separator (Notepad++ rule).
    pub separator: bool,
    /// `_init2Check`: show the item checked initially.
    pub init_checked: bool,
    /// `_pShKey` with a non-zero key.
    pub shortcut: Option<Shortcut>,
    /// `_cmdID` assigned by the host (`ID_PLUGINS_CMD + n`, 0 for separators);
    /// plugins pass it back in `NPPM_SETMENUITEMCHECK` etc.
    pub cmd_id: i32,
}

pub struct LoadedPlugin {
    /// `getName()`, the submenu title.
    pub name: String,
    /// Full path of the `.dylib`.
    pub path: PathBuf,
    /// File name, e.g. `HelloPlugin.dylib` (`NPPM_MSGTOPLUGIN` destination).
    pub module_name: String,
    pub commands: Vec<PluginCommand>,
    lib: *mut c_void,
    funcs: *mut FuncItem,
    nb_funcs: usize,
    be_notified: BeNotifiedFn,
    message_proc: MessageProcFn,
}

impl LoadedPlugin {
    /// Folder / module name without extension (`HelloPlugin`).
    pub fn folder_name(&self) -> &str {
        self.module_name.strip_suffix(".dylib").unwrap_or(&self.module_name)
    }
}

/// Owns the loaded plugins. Plugins are never unloaded (as in Notepad++).
/// Every method takes `&self`, so the app can keep the manager in a `RefCell`
/// and only take shared borrows while plugin code runs.
pub struct PluginManager {
    plugins: Vec<LoadedPlugin>,
    dir: PathBuf,
    no_more_notification: Cell<bool>,
    next_dynamic_id: Cell<i32>,
    next_marker: Cell<i32>,
    next_indicator: Cell<i32>,
    /// Native `hwndFrom` values of Scintilla notifications for (main, second).
    sci_sources: Cell<(*mut c_void, *mut c_void)>,
}

impl Default for PluginManager {
    fn default() -> Self {
        PluginManager {
            plugins: Vec::new(),
            dir: PathBuf::new(),
            no_more_notification: Cell::new(false),
            next_dynamic_id: Cell::new(nppm::ID_PLUGINS_CMD_DYNAMIC),
            next_marker: Cell::new(nppm::MARKER_PLUGINS),
            next_indicator: Cell::new(nppm::INDICATOR_PLUGINS),
            sci_sources: Cell::new((std::ptr::null_mut(), std::ptr::null_mut())),
        }
    }
}

/// `IDAllocator::allocate`: returns the first id or `None`.
fn allocate(next: &Cell<i32>, maximum: i32, quantity: i32) -> Option<i32> {
    let n = next.get();
    if quantity > 0 && n.checked_add(quantity).is_some_and(|end| end <= maximum) {
        next.set(n + quantity);
        Some(n)
    } else {
        None
    }
}

unsafe fn sym<T>(lib: *mut c_void, name: &CStr) -> Option<T> {
    let p = dlsym(lib, name.as_ptr());
    if p.is_null() {
        None
    } else {
        Some(std::mem::transmute_copy::<*mut c_void, T>(&p))
    }
}

unsafe fn load_plugin(path: &Path) -> Result<LoadedPlugin, String> {
    let cpath = CString::new(path.as_os_str().as_bytes()).map_err(|_| "invalid path".to_string())?;
    let lib = dlopen(cpath.as_ptr(), RTLD_NOW | RTLD_LOCAL);
    if lib.is_null() {
        return Err(last_dl_error());
    }
    let fail = |msg: String| -> Result<LoadedPlugin, String> {
        dlclose(lib);
        Err(msg)
    };

    if let Some(is_unicode) = sym::<IsUnicodeFn>(lib, c"isUnicode") {
        if is_unicode() != 0 {
            return fail(
                "isUnicode() returned TRUE: this plugin uses wchar_t strings; Rusty Notepad plugins use UTF-8 char strings (isUnicode must return FALSE)".into(),
            );
        }
    }
    let Some(set_info) = sym::<SetInfoFn>(lib, c"setInfo") else {
        return fail("Missing \"setInfo\" function".into());
    };
    let Some(get_name) = sym::<GetNameFn>(lib, c"getName") else {
        return fail("Missing \"getName\" function".into());
    };
    let name = {
        let p = get_name();
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    let Some(be_notified) = sym::<BeNotifiedFn>(lib, c"beNotified") else {
        return fail("Missing \"beNotified\" function".into());
    };
    let Some(message_proc) = sym::<MessageProcFn>(lib, c"messageProc") else {
        return fail("Missing \"messageProc\" function".into());
    };

    // Feed the header's SendMessage()/MessageBox() shims before setInfo().
    let data = npp_data();
    let host = dlsym(lib, c"rnpp_host".as_ptr()) as *mut NppData;
    if !host.is_null() {
        host.write(data);
    }
    set_info(data);

    let Some(get_funcs) = sym::<GetFuncsArrayFn>(lib, c"getFuncsArray") else {
        return fail("Missing \"getFuncsArray\" function".into());
    };
    let mut nb: c_int = 0;
    let funcs = get_funcs(&mut nb);
    if funcs.is_null() || nb <= 0 {
        return fail("Missing \"FuncItems\" array, or the nb of Function Item is not set correctly".into());
    }
    let nb_funcs = nb as usize;
    let commands = (0..nb_funcs)
        .map(|i| {
            let f = &*funcs.add(i);
            let bytes: Vec<u8> = f.item_name.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
            let shortcut = if f.p_sh_key.is_null() {
                None
            } else {
                let k = *f.p_sh_key;
                (k.key != 0).then_some(Shortcut {
                    ctrl: k.is_ctrl != 0,
                    alt: k.is_alt != 0,
                    shift: k.is_shift != 0,
                    key: k.key,
                })
            };
            PluginCommand {
                name: String::from_utf8_lossy(&bytes).into_owned(),
                separator: f.p_func.is_none(),
                init_checked: f.init2check != 0,
                shortcut,
                cmd_id: 0,
            }
        })
        .collect();

    Ok(LoadedPlugin {
        name,
        path: path.to_path_buf(),
        module_name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        commands,
        lib,
        funcs,
        nb_funcs,
        be_notified,
        message_proc,
    })
}

impl PluginManager {
    /// Load every `<dir>/<Name>/<Name>.dylib` (folders in case-insensitive
    /// alphabetical order). Folders without a matching dylib are ignored; a
    /// missing `dir` is not an error. Returns the load errors as
    /// `"<path>: <reason>"`.
    pub fn load_dir(dir: &Path) -> (PluginManager, Vec<String>) {
        let mut pm = PluginManager { dir: dir.to_path_buf(), ..Default::default() };
        let mut errors = Vec::new();

        let mut folders: Vec<PathBuf> = match std::fs::read_dir(dir) {
            Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir()).collect(),
            Err(_) => Vec::new(),
        };
        folders.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default());

        for folder in folders {
            let Some(stem) = folder.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            let dylib = folder.join(format!("{stem}.dylib"));
            if !dylib.is_file() {
                continue;
            }
            match unsafe { load_plugin(&dylib) } {
                Ok(p) => pm.plugins.push(p),
                Err(e) => errors.push(format!("{}: {}", dylib.display(), e)),
            }
        }

        // PluginsManager::addInMenuFromPMIndex: number the commands and tell
        // the plugins their ids through FuncItem::_cmdID.
        let mut next = nppm::ID_PLUGINS_CMD;
        for p in &mut pm.plugins {
            for (j, c) in p.commands.iter_mut().enumerate() {
                if c.separator {
                    continue;
                }
                c.cmd_id = next;
                unsafe { (*p.funcs.add(j)).cmd_id = next };
                next += 1;
            }
        }
        (pm, errors)
    }

    /// [`load_dir`](Self::load_dir) on [`default_plugins_dir`].
    pub fn load_default() -> (PluginManager, Vec<String>) {
        match default_plugins_dir() {
            Some(d) => Self::load_dir(&d),
            None => (PluginManager::default(), Vec::new()),
        }
    }

    pub fn plugins(&self) -> &[LoadedPlugin] {
        &self.plugins
    }

    /// The directory given to `load_dir` (answer of `NPPM_GETPLUGINHOMEPATH`).
    pub fn plugins_dir(&self) -> &Path {
        &self.dir
    }

    /// `<plugins dir>/Config` (answer of `NPPM_GETPLUGINSCONFIGDIR`).
    pub fn config_dir(&self) -> PathBuf {
        self.dir.join("Config")
    }

    /// Call `FuncItem[command]._pFunc` of plugin `plugin` (no-op for
    /// separators and out-of-range indices).
    pub fn run_command(&self, plugin: usize, command: usize) {
        let Some(p) = self.plugins.get(plugin) else { return };
        if command >= p.nb_funcs {
            return;
        }
        // Read the live array: the plugin owns it and may update it.
        if let Some(f) = unsafe { (*p.funcs.add(command)).p_func } {
            unsafe { f() };
        }
    }

    /// `(plugin, command)` indices of a `cmd_id`.
    pub fn command_by_id(&self, cmd_id: i32) -> Option<(usize, usize)> {
        self.plugins.iter().enumerate().find_map(|(i, p)| {
            p.commands.iter().position(|c| !c.separator && c.cmd_id == cmd_id).map(|j| (i, j))
        })
    }

    /// Run the command with this `cmd_id`; false if unknown.
    pub fn run_command_by_id(&self, cmd_id: i32) -> bool {
        match self.command_by_id(cmd_id) {
            Some((i, j)) => {
                self.run_command(i, j);
                true
            }
            None => false,
        }
    }

    /// Broadcast an `NPPN_*` notification: `nmhdr.code = code`,
    /// `nmhdr.hwndFrom = ` the Npp handle, `nmhdr.idFrom = id_from` (buffer id,
    /// or 0 — see the comment of each NPPN_* in the header).
    pub fn notify(&self, code: u32, id_from: usize) {
        self.notify_from(handle_of(Target::Npp), code, id_from);
    }

    /// Like [`notify`](Self::notify) with an explicit `hwndFrom`, for the
    /// notifications that put something else there (NPPN_READONLYCHANGED and
    /// NPPN_GLOBALMODIFIED: buffer id, NPPN_DOCORDERCHANGED: new index, ...).
    pub fn notify_from(&self, hwnd_from: *mut c_void, code: u32, id_from: usize) {
        let mut n: SCNotification = unsafe { std::mem::zeroed() };
        n.hwnd_from = hwnd_from;
        n.id_from = id_from;
        n.code = code;
        self.notify_scn(&n);
    }

    /// `PluginsManager::notify(const SCNotification*)`: give every plugin its
    /// own copy; nothing is delivered after NPPN_SHUTDOWN.
    pub fn notify_scn(&self, n: &SCNotification) {
        if self.no_more_notification.get() {
            return;
        }
        self.no_more_notification.set(n.code == nppm::NPPN_SHUTDOWN);
        for p in &self.plugins {
            // SCNotification is plain old data.
            let mut copy: SCNotification = unsafe { std::ptr::read(n) };
            unsafe { (p.be_notified)(&mut copy) };
        }
    }

    /// Tell the manager which native `hwndFrom` values the two Scintilla views
    /// put in their notifications, so they can be replaced by the handles the
    /// plugins know (`_scintillaMainHandle` / `_scintillaSecondHandle`).
    pub fn set_scintilla_sources(&self, main: *mut c_void, second: *mut c_void) {
        self.sci_sources.set((main, second));
    }

    /// Forward a Scintilla notification to all plugins, as Notepad++ does for
    /// every WM_NOTIFY from its views. `hwndFrom` is mapped to the plugin-side
    /// handle when it matches [`set_scintilla_sources`](Self::set_scintilla_sources).
    pub fn forward_sci_notification(&self, n: &SCNotification) {
        let (main, second) = self.sci_sources.get();
        let target = if !main.is_null() && n.hwnd_from == main {
            Some(Target::SciMain)
        } else if !second.is_null() && n.hwnd_from == second {
            Some(Target::SciSecond)
        } else {
            None
        };
        match target {
            Some(t) => self.forward_sci_notification_from(t, n),
            None => self.notify_scn(n),
        }
    }

    /// Forward a Scintilla notification known to come from `view`.
    pub fn forward_sci_notification_from(&self, view: Target, n: &SCNotification) {
        let mut copy: SCNotification = unsafe { std::ptr::read(n) };
        copy.hwnd_from = handle_of(view);
        self.notify_scn(&copy);
    }

    /// `PluginsManager::relayNppMessages`: call every plugin's `messageProc`.
    pub fn message_proc(&self, msg: u32, w: usize, l: isize) {
        for p in &self.plugins {
            unsafe { (p.message_proc)(msg, w, l) };
        }
    }

    /// Call one plugin's `messageProc` and return its result.
    pub fn send_to_plugin(&self, plugin: usize, msg: u32, w: usize, l: isize) -> isize {
        match self.plugins.get(plugin) {
            Some(p) => unsafe { (p.message_proc)(msg, w, l) },
            None => 0,
        }
    }

    /// Index of the plugin whose module is `name` (case-insensitive; also
    /// accepts the bare folder name or a Windows `.dll` name).
    pub fn find_plugin_by_module(&self, name: &str) -> Option<usize> {
        let want = name.to_lowercase();
        let want_stem = want.strip_suffix(".dll").or_else(|| want.strip_suffix(".dylib")).unwrap_or(&want);
        self.plugins.iter().position(|p| p.folder_name().to_lowercase() == want_stem)
    }

    /// `PluginsManager::relayPluginMessages` (NPPM_MSGTOPLUGIN): wParam is the
    /// destination module name (`const char*`), lParam a `CommunicationInfo*`.
    pub fn relay_plugin_message(&self, msg: u32, w: usize, l: isize) -> bool {
        if w == 0 || l == 0 {
            return false;
        }
        let Some(name) = (unsafe { read_c_string(w as isize) }) else { return false };
        match self.find_plugin_by_module(&name) {
            Some(i) if !name.is_empty() => {
                self.send_to_plugin(i, msg, w, l);
                true
            }
            _ => false,
        }
    }

    /// NPPM_ALLOCATECMDID: `quantity` consecutive menu ids.
    pub fn allocate_cmd_id(&self, quantity: i32) -> Option<i32> {
        allocate(&self.next_dynamic_id, nppm::ID_PLUGINS_CMD_DYNAMIC_LIMIT, quantity)
    }

    /// True if `id` was handed out by [`allocate_cmd_id`](Self::allocate_cmd_id).
    pub fn in_dynamic_range(&self, id: i32) -> bool {
        id >= nppm::ID_PLUGINS_CMD_DYNAMIC && id < self.next_dynamic_id.get()
    }

    /// NPPM_ALLOCATEMARKER.
    pub fn allocate_marker(&self, quantity: i32) -> Option<i32> {
        allocate(&self.next_marker, nppm::MARKER_PLUGINS_LIMIT, quantity)
    }

    /// NPPM_ALLOCATEINDICATOR.
    pub fn allocate_indicator(&self, quantity: i32) -> Option<i32> {
        allocate(&self.next_indicator, nppm::INDICATOR_PLUGINS_LIMIT + 1, quantity)
    }

    /// The declared shortcut of a plugin command (NPPM_GETSHORTCUTBYCMDID).
    pub fn shortcut_of(&self, cmd_id: i32) -> Option<Shortcut> {
        let (i, j) = self.command_by_id(cmd_id)?;
        self.plugins[i].commands[j].shortcut
    }

    /// Answer the NPPM messages that belong to the plugin manager itself.
    /// Call it first in the app's handler for `Target::Npp`; `None` means
    /// "not mine". Handles NPPM_MSGTOPLUGIN, NPPM_ALLOCATESUPPORTED_DEPRECATED,
    /// NPPM_ALLOCATECMDID, NPPM_ALLOCATEMARKER, NPPM_ALLOCATEINDICATOR,
    /// NPPM_GETSHORTCUTBYCMDID, NPPM_GETPLUGINHOMEPATH, NPPM_GETPLUGINSCONFIGDIR.
    pub fn handle_manager_message(&self, msg: u32, w: usize, l: isize) -> Option<isize> {
        use nppm::*;
        let out_start = |r: Option<i32>| -> isize {
            if l == 0 {
                return 0;
            }
            unsafe { *(l as *mut c_int) = r.unwrap_or(0) };
            r.is_some() as isize
        };
        Some(match msg {
            NPPM_MSGTOPLUGIN => self.relay_plugin_message(msg, w, l) as isize,
            NPPM_ALLOCATESUPPORTED_DEPRECATED => 1,
            NPPM_ALLOCATECMDID => out_start(self.allocate_cmd_id(w as i32)),
            NPPM_ALLOCATEMARKER => out_start(self.allocate_marker(w as i32)),
            NPPM_ALLOCATEINDICATOR => {
                // N++ leaves *start untouched on failure here.
                match (l != 0).then(|| self.allocate_indicator(w as i32)).flatten() {
                    Some(start) => {
                        unsafe { *(l as *mut c_int) = start };
                        1
                    }
                    None => 0,
                }
            }
            NPPM_GETSHORTCUTBYCMDID => match self.shortcut_of(w as i32) {
                Some(s) if l != 0 => {
                    unsafe {
                        *(l as *mut ShortcutKey) = ShortcutKey {
                            is_ctrl: s.ctrl as u8,
                            is_alt: s.alt as u8,
                            is_shift: s.shift as u8,
                            key: s.key,
                        }
                    };
                    1
                }
                _ => 0,
            },
            NPPM_GETPLUGINHOMEPATH => unsafe { answer_string_len(&self.dir.to_string_lossy(), w, l) },
            NPPM_GETPLUGINSCONFIGDIR => {
                let s = self.config_dir().to_string_lossy().into_owned();
                if l == 0 {
                    s.len() as isize
                } else {
                    unsafe { write_c_string(l as *mut c_char, w, &s) as isize }
                }
            }
            _ => return None,
        })
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::nppm::*;
    use super::*;
    use std::process::Command;

    /// HelloPlugin's private messageProc query (see HelloPlugin.c).
    const HELLOPLUGIN_GETCOUNTER: u32 = WM_USER + 7001;

    fn have_cc() -> bool {
        Command::new("cc").arg("--version").output().map(|o| o.status.success()).unwrap_or(false)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("rnpp-plugins-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn manifest_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    #[derive(Debug, Clone, PartialEq)]
    struct Call {
        target: Target,
        msg: u32,
        w: usize,
        l: isize,
        text: Option<String>,
    }

    fn counter(pm: &PluginManager, which: usize) -> isize {
        let mut v: isize = -1;
        pm.message_proc(HELLOPLUGIN_GETCOUNTER, which, &mut v as *mut isize as isize);
        v
    }

    #[test]
    fn plugins_tokens_are_distinct_and_round_trip() {
        let all = [Target::Npp, Target::SciMain, Target::SciSecond];
        for t in all {
            assert!(!handle_of(t).is_null());
            assert_eq!(target_of(handle_of(t)), Some(t));
        }
        assert_ne!(handle_of(Target::Npp), handle_of(Target::SciMain));
        assert_ne!(handle_of(Target::SciMain), handle_of(Target::SciSecond));
        assert_eq!(target_of(std::ptr::null()), None);
        clear_message_handler();
        assert_eq!(unsafe { host_send_message(handle_of(Target::Npp), NPPM_GETCURRENTSCINTILLA, 0, 0) }, 0);
        assert_eq!(unsafe { host_send_message(std::ptr::null_mut(), NPPM_GETCURRENTSCINTILLA, 0, 0) }, 0);
    }

    #[test]
    fn plugins_handler_reentrancy() {
        // FnMut handler: a nested message cannot reach it and answers 0,
        // but the handler survives and keeps working afterwards.
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        set_message_handler(Box::new(move |t, m, _w, _l| {
            s.borrow_mut().push(m);
            if m == 1 {
                let nested = dispatch(t, 2, 0, 0);
                assert_eq!(nested, 0);
            }
            10 + m as isize
        }));
        assert_eq!(dispatch(Target::Npp, 1, 0, 0), 11);
        assert_eq!(dispatch(Target::Npp, 3, 0, 0), 13);
        assert_eq!(*seen.borrow(), vec![1, 3]);

        // A handler that replaces itself while running is not resurrected.
        set_message_handler(Box::new(|_, _, _, _| {
            set_message_handler(Box::new(|_, _, _, _| 99));
            1
        }));
        assert_eq!(dispatch(Target::Npp, 0, 0, 0), 1);
        assert_eq!(dispatch(Target::Npp, 0, 0, 0), 99);

        // Shared handler: nested calls are delivered.
        let depth = Rc::new(Cell::new(0));
        let d = depth.clone();
        set_shared_message_handler(Rc::new(move |t, m, _w, _l| {
            d.set(d.get() + 1);
            if m < 3 {
                return dispatch(t, m + 1, 0, 0) + 1;
            }
            100
        }));
        assert_eq!(dispatch(Target::SciMain, 0, 0, 0), 103);
        assert_eq!(depth.get(), 4);

        // Panics are contained.
        set_message_handler(Box::new(|_, _, _, _| panic!("boom")));
        assert_eq!(dispatch(Target::Npp, 0, 0, 0), 0);
        clear_message_handler();
    }

    #[test]
    fn plugins_missing_dir_is_empty() {
        let (pm, errors) = PluginManager::load_dir(Path::new("/nonexistent/rusty-notepad/plugins"));
        assert!(pm.plugins().is_empty());
        assert!(errors.is_empty());
    }

    #[test]
    fn plugins_allocators_match_notepad_plus_plus() {
        let pm = PluginManager::default();
        assert_eq!(pm.allocate_cmd_id(4), Some(23000));
        assert_eq!(pm.allocate_cmd_id(1), Some(23004));
        assert!(pm.in_dynamic_range(23004) && !pm.in_dynamic_range(23005));
        assert_eq!(pm.allocate_cmd_id(0), None);
        assert_eq!(pm.allocate_marker(3), Some(1));
        assert_eq!(pm.allocate_marker(11), Some(4));
        assert_eq!(pm.allocate_marker(1), None); // 15 is the exclusive limit
        assert_eq!(pm.allocate_indicator(12), Some(9));
        assert_eq!(pm.allocate_indicator(1), None);
        let mut start: c_int = -1;
        assert_eq!(pm.handle_manager_message(NPPM_ALLOCATECMDID, 2, &mut start as *mut c_int as isize), Some(1));
        assert_eq!(start, 23005);
        assert_eq!(pm.handle_manager_message(NPPM_GETCURRENTSCINTILLA, 0, 0), None);
    }

    /// The C header and the Rust constants / struct layouts agree.
    #[test]
    fn plugins_header_matches_rust() {
        if !have_cc() {
            eprintln!("note: `cc` not found; skipping plugins_header_matches_rust");
            return;
        }
        let tmp = temp_dir("header");
        let mut src = String::from(
            "#include <stdio.h>\n#include <stddef.h>\n#include \"RustyNotepadPlugin.h\"\nint main(void) {\n",
        );
        for (name, _) in ALL_MESSAGES {
            src += &format!("  printf(\"{name} %ld\\n\", (long)({name}));\n");
        }
        for (name, _) in ALL_LANG_TYPES {
            src += &format!("  printf(\"{name} %ld\\n\", (long)({name}));\n");
        }
        let layout = [
            "sizeof(NppData)",
            "offsetof(NppData, sendMessage)",
            "sizeof(ShortcutKey)",
            "sizeof(FuncItem)",
            "offsetof(FuncItem, _pFunc)",
            "offsetof(FuncItem, _cmdID)",
            "offsetof(FuncItem, _init2Check)",
            "offsetof(FuncItem, _pShKey)",
            "sizeof(SCNotification)",
            "offsetof(SCNotification, text)",
            "offsetof(SCNotification, wParam)",
            "offsetof(SCNotification, annotationLinesAdded)",
            "offsetof(SCNotification, characterSource)",
            "sizeof(RnppMessageBox)",
        ];
        for e in layout {
            src += &format!("  printf(\"{e} %ld\\n\", (long)({e}));\n");
        }
        src += "  return 0;\n}\n";
        let c = tmp.join("check.c");
        let exe = tmp.join("check");
        std::fs::write(&c, src).unwrap();
        let st = Command::new("cc")
            .arg("-std=c11")
            .arg("-Wall")
            .arg("-I")
            .arg(manifest_dir().join("plugins/include"))
            .arg(&c)
            .arg("-o")
            .arg(&exe)
            .status()
            .unwrap();
        assert!(st.success(), "compiling the header check failed");
        let out = Command::new(&exe).output().unwrap();
        let out = String::from_utf8(out.stdout).unwrap();
        let got: std::collections::HashMap<&str, i64> = out
            .lines()
            .filter_map(|l| l.rsplit_once(' ').map(|(k, v)| (k, v.parse().unwrap())))
            .collect();

        for (name, v) in ALL_MESSAGES {
            assert_eq!(got[name], *v as i64, "{name}");
        }
        for (name, v) in ALL_LANG_TYPES {
            assert_eq!(got[name], *v as i64, "{name}");
        }
        use std::mem::{offset_of, size_of};
        let rust: [(&str, usize); 14] = [
            ("sizeof(NppData)", size_of::<NppData>()),
            ("offsetof(NppData, sendMessage)", offset_of!(NppData, send_message)),
            ("sizeof(ShortcutKey)", size_of::<ShortcutKey>()),
            ("sizeof(FuncItem)", size_of::<FuncItem>()),
            ("offsetof(FuncItem, _pFunc)", offset_of!(FuncItem, p_func)),
            ("offsetof(FuncItem, _cmdID)", offset_of!(FuncItem, cmd_id)),
            ("offsetof(FuncItem, _init2Check)", offset_of!(FuncItem, init2check)),
            ("offsetof(FuncItem, _pShKey)", offset_of!(FuncItem, p_sh_key)),
            ("sizeof(SCNotification)", size_of::<SCNotification>()),
            ("offsetof(SCNotification, text)", offset_of!(SCNotification, text)),
            ("offsetof(SCNotification, wParam)", offset_of!(SCNotification, w_param)),
            ("offsetof(SCNotification, annotationLinesAdded)", offset_of!(SCNotification, annotation_lines_added)),
            ("offsetof(SCNotification, characterSource)", offset_of!(SCNotification, character_source)),
            ("sizeof(RnppMessageBox)", size_of::<RnppMessageBox>()),
        ];
        for (e, v) in rust {
            assert_eq!(got[e], v as i64, "{e}");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Build the sample, load it, drive every entry point.
    #[test]
    fn plugins_hello_plugin_end_to_end() {
        if !have_cc() {
            eprintln!("note: `cc` not found; skipping plugins_hello_plugin_end_to_end");
            return;
        }
        let tmp = temp_dir("hello");
        let build = tmp.join("build");
        let st = Command::new("sh")
            .arg(manifest_dir().join("plugins/sample/build.sh"))
            .arg(&build)
            .status()
            .expect("run build.sh");
        assert!(st.success(), "build.sh failed");

        let dir = tmp.join("plugins");
        std::fs::create_dir_all(dir.join("HelloPlugin")).unwrap();
        std::fs::copy(build.join("HelloPlugin.dylib"), dir.join("HelloPlugin/HelloPlugin.dylib")).unwrap();
        // A broken plugin is reported, a folder without its dylib is ignored.
        std::fs::create_dir_all(dir.join("Broken")).unwrap();
        std::fs::write(dir.join("Broken/Broken.dylib"), b"not a mach-o file").unwrap();
        std::fs::create_dir_all(dir.join("Empty")).unwrap();

        let (pm, errors) = PluginManager::load_dir(&dir);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("Broken.dylib"), "{errors:?}");
        assert_eq!(pm.plugins().len(), 1);

        let p = &pm.plugins()[0];
        assert_eq!(p.name, "Hello Plugin");
        assert_eq!(p.module_name, "HelloPlugin.dylib");
        assert_eq!(p.folder_name(), "HelloPlugin");
        assert_eq!(p.path, dir.join("HelloPlugin/HelloPlugin.dylib"));
        // The header's SendMessage() shim was wired up before setInfo().
        let host = unsafe { dlsym(p.lib, c"rnpp_host".as_ptr()) } as *const NppData;
        assert!(!host.is_null());
        assert_eq!(unsafe { (*host).npp_handle }, handle_of(Target::Npp));
        assert_eq!(unsafe { (*host).scintilla_second_handle }, handle_of(Target::SciSecond));
        let names: Vec<&str> = p.commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["Insert Hello", "Show Current File Path", "", "About Hello Plugin", "Toggle Check Mark"]
        );
        let seps: Vec<bool> = p.commands.iter().map(|c| c.separator).collect();
        assert_eq!(seps, [false, false, true, false, false]);
        assert_eq!(p.commands[0].shortcut, Some(Shortcut { ctrl: true, alt: true, shift: false, key: b'H' }));
        assert_eq!(p.commands[1].shortcut, None);
        assert!(p.commands[4].init_checked && !p.commands[0].init_checked);
        let ids: Vec<i32> = p.commands.iter().map(|c| c.cmd_id).collect();
        assert_eq!(ids, [22000, 22001, 0, 22002, 22003]);
        assert_eq!(pm.command_by_id(22003), Some((0, 4)));
        assert_eq!(pm.find_plugin_by_module("helloplugin.DLL"), Some(0));
        assert_eq!(pm.find_plugin_by_module("HelloPlugin.dylib"), Some(0));

        // Fake application.
        let calls: Rc<RefCell<Vec<Call>>> = Rc::default();
        let c = calls.clone();
        set_message_handler(Box::new(move |target, msg, w, l| {
            let mut text = None;
            let r = match (target, msg) {
                (Target::Npp, NPPM_GETCURRENTSCINTILLA) => {
                    unsafe { *(l as *mut c_int) = 1 }; // second view is current
                    1
                }
                (Target::Npp, NPPM_GETFULLCURRENTPATH) => unsafe { answer_string_bool("/tmp/héllo world.txt", w, l) },
                (Target::Npp, RNPPM_MESSAGEBOX) => {
                    let (t, cap, kind) = unsafe { read_message_box(l) }.unwrap();
                    text = Some(format!("{cap}|{t}|{kind}"));
                    IDOK as isize
                }
                (Target::SciMain | Target::SciSecond, m) if m == crate::scintilla_consts::SCI_REPLACESEL as u32 => {
                    text = unsafe { read_c_string(l) };
                    0
                }
                _ => 0,
            };
            c.borrow_mut().push(Call { target, msg, w, l, text });
            r
        }));

        // "Insert Hello": asks for the current Scintilla, then SCI_REPLACESEL there.
        pm.run_command(0, 0);
        {
            let log = calls.borrow();
            assert_eq!(log.len(), 2, "{log:?}");
            assert_eq!((log[0].target, log[0].msg), (Target::Npp, NPPM_GETCURRENTSCINTILLA));
            assert_eq!(log[1].target, Target::SciSecond);
            assert_eq!(log[1].msg, crate::scintilla_consts::SCI_REPLACESEL as u32);
            assert_eq!(log[1].w, 0);
            assert_eq!(log[1].text.as_deref(), Some("Hello, Rusty Notepad!"));
        }
        calls.borrow_mut().clear();

        // "Show Current File Path": NPPM_GETFULLCURRENTPATH then RNPPM_MESSAGEBOX.
        pm.run_command(0, 1);
        {
            let log = calls.borrow();
            assert_eq!(log.len(), 2, "{log:?}");
            assert_eq!((log[0].msg, log[0].w), (NPPM_GETFULLCURRENTPATH, 1024));
            assert_eq!(log[1].msg, RNPPM_MESSAGEBOX);
            assert_eq!(
                log[1].text.as_deref(),
                Some(format!("Current file path|/tmp/héllo world.txt|{}", MB_OK | MB_ICONINFORMATION).as_str())
            );
        }
        calls.borrow_mut().clear();

        // Separator / out of range: nothing happens.
        pm.run_command(0, 2);
        pm.run_command(0, 99);
        pm.run_command(7, 0);
        assert!(calls.borrow().is_empty());

        // "Toggle Check Mark" uses the _cmdID the host assigned.
        assert!(pm.run_command_by_id(22003));
        {
            let log = calls.borrow();
            assert_eq!(log.len(), 1);
            assert_eq!((log[0].msg, log[0].w, log[0].l), (NPPM_SETMENUITEMCHECK, 22003, 0));
        }
        calls.borrow_mut().clear();

        // "About" shows the notification counters.
        pm.notify(NPPN_READY, 0);
        pm.notify(NPPN_FILESAVED, 42);
        pm.notify(NPPN_FILESAVED, 43);
        pm.notify(NPPN_BUFFERACTIVATED, 43);
        assert_eq!(counter(&pm, 0), 1);
        assert_eq!(counter(&pm, 1), 2);
        assert_eq!(counter(&pm, 3), 43);
        pm.run_command(0, 3);
        {
            let log = calls.borrow();
            let t = log[0].text.as_deref().unwrap();
            assert!(t.starts_with("About Hello Plugin|"), "{t}");
            assert!(t.contains("NPPN_READY received: 1") && t.contains("NPPN_FILESAVED received: 2"), "{t}");
        }

        // Scintilla notifications: hwndFrom is mapped to the plugin handles.
        let fake_main = 0x1000usize as *mut c_void;
        let fake_second = 0x2000usize as *mut c_void;
        pm.set_scintilla_sources(fake_main, fake_second);
        let mut n: SCNotification = unsafe { std::mem::zeroed() };
        n.code = crate::scintilla_consts::SCN_UPDATEUI as u32;
        n.hwnd_from = fake_second;
        pm.forward_sci_notification(&n);
        assert_eq!((counter(&pm, 2), counter(&pm, 4)), (1, 1));
        n.hwnd_from = fake_main;
        pm.forward_sci_notification(&n);
        assert_eq!((counter(&pm, 2), counter(&pm, 4)), (2, 0));
        pm.forward_sci_notification_from(Target::SciSecond, &n);
        assert_eq!((counter(&pm, 2), counter(&pm, 4)), (3, 1));
        assert_eq!(n.hwnd_from, fake_main, "the caller's notification is not modified");

        // Manager-owned messages.
        let mut sk = ShortcutKey { is_ctrl: 0, is_alt: 0, is_shift: 0, key: 0 };
        assert_eq!(pm.handle_manager_message(NPPM_GETSHORTCUTBYCMDID, 22000, &mut sk as *mut _ as isize), Some(1));
        assert_eq!((sk.is_ctrl, sk.is_alt, sk.is_shift, sk.key), (1, 1, 0, b'H'));
        let home_len = pm.handle_manager_message(NPPM_GETPLUGINHOMEPATH, 0, 0).unwrap();
        assert_eq!(home_len as usize, dir.to_string_lossy().len());

        // Nothing is delivered after NPPN_SHUTDOWN.
        pm.notify(NPPN_SHUTDOWN, 0);
        pm.notify(NPPN_SHUTDOWN, 0);
        pm.notify(NPPN_FILESAVED, 44);
        assert_eq!(counter(&pm, 5), 1);
        assert_eq!(counter(&pm, 1), 2);

        clear_message_handler();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
