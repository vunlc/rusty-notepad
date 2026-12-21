# Rusty Notepad

A macOS port of [Notepad++](https://notepad-plus-plus.org/) (8.9.9.1), written in Rust.

Notepad++ is built on the Scintilla editing component and is Windows-only. This port keeps that same editing core and rewrites the application layer in Rust on native Cocoa (AppKit). The application layer covers the window, tabs, menus, dialogs, file handling and commands.

- **Scintilla 5 + Lexilla** are compiled from `vendor/` together with Scintilla's own Cocoa backend. Editing, folding, multi-caret editing and the roughly 100 syntax highlighters therefore behave as they do in Notepad++.
- **Notepad++'s own data files** drive languages and colours: `langs.model.xml` supplies keywords, extensions and comment tokens, `stylers.model.xml` supplies the default theme, and the bundled themes (Monokai, Obsidian, Solarized, Zenburn, …) are included.
- **The application logic is ported to Rust from `PowerEditor/src`**: buffers and encodings, Find/Replace, line operations, session snapshots and the rest of the menu commands.

## Features

| Area | What works |
|------|------------|
| Documents | Tabs with modified/read-only indicators, drag to reorder, middle-click to close, right-click menu, drop files onto the tab bar, *new 1…n* untitled documents, recent files, reopen closed file, rename, move to Trash, reveal in Finder |
| Session | Remembers open files, caret, scroll position, language, encoding and bookmarks. Unsaved changes are snapshotted (on quit and every 30 s) and restored on the next launch, like Notepad++'s *session snapshot & periodic backup*. Load/save session files |
| Hex editor | Binary files (NUL bytes in the first 8 KB, and not UTF-16 text) open in a hex editor; **View ▸ Hex Editor** (⌥⇧⌘H) switches any document between text and hex. Offset, hex and text columns (Tab moves between them), overwrite or insert mode (**View ▸ Hex Editor Insert Mode**), typing hex digits or characters, Delete/Backspace, cut, copy and paste (as hex digits or text), undo and redo, mouse selection. **Find** searches for bytes (`DE AD BE EF`) or quoted text, **Go to** takes an offset (`0x1F0`, `496`, `+16`). The status bar shows the offset, the byte's value and the selection length. Saving writes the bytes exactly; unsaved bytes survive a restart like text does. Turn off **Preferences ▸ Open binary files in the hex editor** to open them as text |
| Large files | Files of hundreds of megabytes open in well under a second and stay responsive while editing: the file is read and decoded straight into the editor a few megabytes at a time (about 600 MB of memory for a 520 MB log), unchanged documents are not rewritten by the session snapshot, and search, saving and the status bar work on the editor's buffer without copying it. From 200 MB (**Settings ▸ Preferences ▸ Large file restriction**) a file opens like under Notepad++'s large file restriction: without syntax highlighting, word wrap, brace matching, word completion, Function List or Markdown preview, and with 64-bit positions (files over 2 GB) |
| Encodings | Detects the BOM, UTF-16 without a BOM, UTF-8 and legacy code pages. *Encode in* (reinterpret) and *Convert to* ANSI, UTF-8, UTF-8-BOM, UTF-16 LE/BE BOM and about 35 character sets. Warns before saving characters that can't be represented |
| EOL | Detected per file and shown in the status bar. Convert between Windows (CR LF), Unix (LF) and Macintosh (CR) |
| Languages | Every language in Notepad++'s language menu. Detected by extension, well-known file names, shebang and first line |
| Highlighting | Notepad++ themes, smart highlighting of the selected word, brace matching, indent guides, current line, change-history margin, *Style all occurrences* (5 styles) |
| Find / Replace | Normal / Extended (`\n \t \x41 \u00e9 …`) / Regex (Perl syntax: back-references, look-around, `\U \L \E` in replacements), match case, whole word, wrap, in selection, backward. Find Next/Previous, Count, Replace, Replace All, Replace All in all open documents, Mark All (with bookmarking), Find All in current/all documents, **Find in Files** and **Replace in Files** with filters (`*.rs *.toml !target`), plus a **search results panel** you can click through (F4 / ⇧F4 to step) |
| Line operations | Duplicate, delete, move up/down, transpose, join, split, insert blank line above/below, remove (consecutive) duplicates, remove empty lines, sort (lexicographic, case-insensitive, integer, decimal comma/dot, ascending/descending), reverse, randomize |
| Editing | Case conversions (UPPER, lower, Proper, Sentence, iNVERT, ranDOm), toggle/line/block comments, trim leading/trailing, EOL↔space, TAB↔space, indent/unindent, insert date/time, Column Editor (text or number sequence in dec/hex/oct/bin), word completion, multi-caret and column (⌥-drag) selection, auto-indent, optional auto-close of brackets, read-only mode |
| Navigation | Go To line, go to/select matching brace, bookmarks (toggle, next/previous, cut/copy/remove bookmarked lines, remove unmarked, inverse), fold/unfold all, current level, or levels 1–8 |
| View | Word wrap, show whitespace/EOL/all characters, zoom, line numbers / bookmark / fold / change-history margins, vertical edge, always on top, full screen, summary, toggle tab bar and status bar |
| Macros | Record, play back, run *N* times or until the end of the file, save named macros with shortcuts (Macro menu), delete/rename them. Scintilla actions and Edit-menu commands are both recorded |
| Split view | Move or clone a document to the other view (also by dragging a tab), clones share one buffer, focus the other view, synchronized vertical/horizontal scrolling, zoom sync, draggable splitter; both views are saved in the session |
| Docking panels | Function List (Notepad++'s `functionList/*.xml` parsers, class tree, sort, search), Document Map, Document List, Folder as Workspace, Project panels 1–3 (`.workspace` files), Clipboard History, Character Panel (ASCII codes, HTML entities), Markdown Preview |
| Markdown Preview | **View ▸ Markdown Preview** renders the current Markdown document (`.md`, `.markdown`, … or the Markdown UDL) beside the editor: CommonMark with tables, task lists, strikethrough and footnotes, **Mermaid diagrams** from ```` ```mermaid ```` blocks, local images, live updates while typing and scrolling that follows the editor. Follows the light/dark theme. Web links open in the browser, links to local files open in the editor; the HTML is sanitized and the page cannot run a document's scripts |
| Auto-completion | Function and word completion from Notepad++'s `autoCompletion/*.xml` API files, function call tips with overloads, path completion, auto-close of HTML/XML tags, settings in Preferences |
| User Defined Languages | Notepad++'s UDL format (`userDefineLangs/*.xml`, the bundled samples included), the User Defined Language dialog, import/export, detection by extension |
| Search extras | Incremental search bar, volatile find next/previous, change-history navigation, Find characters in range, Style one token, jump to styled tokens, copy styled text, paste to bookmarked lines |
| Editing extras | Multi-select all/next (with case/whole-word variants), undo/skip a selection, Begin/End Select (also in column mode), Paste HTML/RTF, copy/cut/paste binary content, redact selection, sort by locale and length, read-only for all documents, the file system's locked attribute |
| View extras | Post-It and Distraction Free modes, hide lines, non-printing and Unicode control characters, wrap symbol, right-to-left text, Monitoring (`tail -f`), view in browser, pinned and coloured tabs, go to tab 1–9 |
| Tools | MD5 / SHA-1 / SHA-256 / SHA-512 of text, files or the selection |
| JSON tools | **Tools ▸ JSON** (also in the editor's right-click menu): format, compress, sort keys, validate (error position, duplicate-key warnings), validate against a JSON Schema (drafts 4 – 2020-12; problems listed in the results panel, click to jump), generate a JSON Schema from data, copy the JSONPath / JSON Pointer at the caret, go to a path, escape/unescape a JSON string, convert to YAML. Formatting keeps numbers, escapes and key order exactly as written, and uses the document's indentation |
| YAML tools | **Tools ▸ YAML** (also in the right-click menu): format, sort keys, validate, validate against a JSON Schema, generate a JSON Schema, copy the path at the caret, go to a path, convert to JSON. Multi-document files are supported; formatting rewrites the YAML from its data, so it warns first when the file has comments |
| XML tools | **Tools ▸ XML** (also in the right-click menu): format (keeps text, mixed content, CDATA and `xml:space="preserve"` as written), linearize, check well-formedness, validate against an XML Schema (XSD), DTD (including the document's own DOCTYPE) or RELAX NG schema with problems in the results panel, evaluate XPath 1.0 (namespace prefixes from the document; matches listed and selectable), copy the XPath at the caret, escape/unescape entities, convert to JSON. Uses the system libxml2; only local schema files are loaded, nothing from the network |
| Settings | Preferences, Style Configurator, Shortcut Mapper, editable right-click menu (`contextMenu.xml`), import of themes and UDLs, menus in any of Notepad++'s ~90 languages (`nativeLang`) |
| Printing | Print and Print Now (the selection if there is one), with syntax colours, Scintilla's colour modes, line numbers and a header/footer with Notepad++'s variables (**Settings ▸ Print Settings…**) |
| Other | Detects files changed or deleted by other programs (asks to reload), Window ▸ Windows… and Sort By, dark theme switches the window to dark appearance |

## Build and run

Requirements: macOS 11 or newer, the Xcode command-line tools (`xcode-select --install`) and Rust (stable).

```sh
cargo run --release                       # run from the terminal
./scripts/bundle.sh                       # build dist/Rusty Notepad.app
open "dist/Rusty Notepad.app"
```

The first build compiles Scintilla and Lexilla, about 200 C++ / Objective-C++ files, which takes under a minute.

Settings, the session and unsaved-document snapshots are stored in `~/Library/Application Support/Rusty Notepad/`. **Settings ▸ Open Settings Folder** opens it.

## Tests

```sh
cargo test                                          # unit tests (encodings, search, line ops, languages, themes, …)
cargo run -- --selftest /tmp/rusty-notepad-selftest # end-to-end test driving the real editor
cargo run --release -- --perftest big.log /tmp/perf   # time opening, editing, searching and saving a large file
```

The self-test starts the real application with a live Scintilla view and runs about 140 checks without user interaction. It covers the editor scroll views (no rubber-band overscroll), line operations, find/replace and regex replacement, the results panel, bookmarks, encodings and saving, language detection and lexing, folding, comments, auto-indent, tab state, macros, session snapshot/restore, split view, docking panels, the Function List, incremental search, hashing, hidden lines, multi-selection, User Defined Languages, shortcut overrides, the right-click menu, style overrides and themes. It exits with a non-zero status if any check fails. Both tests use their own settings folder inside the given directory, never the user's.

The perf test opens the given file in the real editor and prints the time and memory of each step (open, paint, page down, typing, select all, find, word wrap, panels, snapshot, save, close).

## Keyboard shortcuts

macOS conventions replace Notepad++'s Ctrl-based shortcuts where the two conflict (for example, ⌘H hides apps on macOS).

| Action | Notepad++ | Rusty Notepad |
|--------|-----------|---------------|
| Find / Replace / Find in Files / Mark | Ctrl+F / Ctrl+H / Ctrl+Shift+F / – | ⌘F / ⌥⌘F / ⇧⌘F / ⌥⌘M |
| Find next / previous | F3 / Shift+F3 | ⌘G / ⇧⌘G |
| Select and find next / previous | Ctrl+F3 / Ctrl+Shift+F3 | ⌘F3 / ⇧⌘F3 |
| Go to line | Ctrl+G | ⌘L |
| Go to matching brace | Ctrl+B | ⌘B |
| Toggle bookmark / next / previous | Ctrl+F2 / F2 / Shift+F2 | ⌘F2 / F2 / ⇧F2 |
| Search results window / next result | F7 / F4 | F7 / F4 |
| Duplicate line / delete line | Ctrl+D / Ctrl+Shift+L | ⌘D / ⇧⌘K |
| Move line up / down | Ctrl+Shift+↑ / ↓ | ⌃⇧↑ / ⌃⇧↓ |
| Join lines | Ctrl+J | ⌘J |
| Toggle comment / block comment | Ctrl+Q / Ctrl+Shift+Q | ⌘/ / ⇧⌘/ |
| UPPERCASE / lowercase | Ctrl+Shift+U / Ctrl+U | ⇧⌘U / ⌃⌘U |
| Column editor | Alt+C | ⌥⌘C |
| Word completion | Ctrl+Enter | ⌃↩ |
| Fold all / unfold all | Alt+0 / Alt+Shift+0 | ⌥⌘0 / ⇧⌥⌘0 |
| Collapse / uncollapse level N | Alt+N / Alt+Shift+N | ⌥⌘N / ⇧⌥⌘N |
| Next / previous tab | Ctrl+Tab / Ctrl+Shift+Tab | ⌃⇥ / ⌃⇧⇥ |
| Switch to tab N | – | ⌘1 … ⌘9 |
| Record / stop / play macro | Ctrl+Shift+R / – / Ctrl+Shift+P | ⇧⌘R / ⌥⇧⌘R / ⇧⌘P |
| Word wrap / zoom | – / Ctrl+wheel | ⌥⌘W / ⌘= ⌘- ⌘0 |

## How the source maps to Notepad++

| Notepad++ (`PowerEditor/src`) | Rusty Notepad (`src/`) |
|---|---|
| `Notepad_plus.cpp`, `NppIO.cpp`, `NppNotification.cpp`, `ScintillaComponent/Buffer.cpp` | `app.rs`: documents, open/save/close, session, notifications, auto-indent, brace match, smart highlight |
| `NppCommands.cpp`, `menuCmdID.h` | `commands.rs`, `cmd.rs` |
| `ScintillaComponent/ScintillaEditView.cpp` (lexers, keywords, styles) | `app.rs` (`apply_language`, `apply_theme_to`), `lang_table.rs`, `langs.rs`, `styles.rs` |
| `ScintillaComponent/FindReplaceDlg.cpp`, search results panel | `find.rs`, `search.rs` |
| `Utf8_16.cpp`, `EncodingMapper.cpp`, uchardet | `encoding.rs` (`encoding_rs` + `chardetng`) |
| Line/blank/case operations in `ScintillaEditView.cpp` | `textops.rs` |
| `ScintillaComponent/GoToLineDlg.cpp`, `columnEditor.cpp`, `WinControls/Preference` | `dialogs.rs` |
| `WinControls/TabBar`, `ScintillaComponent/DocTabView.cpp`, `WinControls/StatusBar` | `ui.rs` |
| `Notepad_plus.rc` menus | `menu.rs` |
| `Parameters.cpp` (`config.xml`, `session.xml`) | `config.rs` |
| `ScintillaEditView::execute` | `sci.rs` (Scintilla direct-call function) |
| `Notepad_plus::docGotoAnotherEditView`, `switchEditViewTo`, `DocTabView` ×2 | `views.rs` |
| `WinControls/DockingWnd`, `DocumentMap`, `VerticalFileSwitcher`, `FileBrowser`, `ClipboardHistory`, `AnsiCharPanel` | `panels.rs` |
| `WinControls/ProjectPanel` | `project.rs` |
| `WinControls/FunctionList` | `functionlist.rs` (parser engine), `panels.rs` (panel) |
| `ScintillaComponent/AutoCompletion.cpp`, `FunctionCallTip.cpp` | `autocomplete.rs`, `completion.rs` |
| `ScintillaComponent/UserDefineDialog.cpp`, `Parameters.cpp` (UDL) | `udl.rs`, `udl_ui.rs` |
| `localization.cpp` | `localization.rs` |
| `ScintillaComponent/Printer.cpp` | `printing.rs` |
| `WinControls/ColourPicker/WordStyleDlg.cpp` | `style_config.rs` |
| `WinControls/Grid/ShortcutMapper.cpp`, `ContextMenu.cpp` | `shortcuts.rs`, `context_menu.rs` |
| `FindIncrementDlg`, `RunMacroDlg`, `WindowsDlg` | `incsearch.rs`, `tools.rs` |
| — (new: Markdown Preview) | `markdown.rs` (pulldown-cmark + ammonia), `mdpreview.rs` (WKWebView panel) |
| — (new: JSON / YAML tools) | `jsontools.rs` (JSON parser with positions, yaml-rust2, boon for JSON Schema), `jsoncmd.rs` (commands) |
| — (new: XML tools) | `xmltools.rs` (formatter, caret XPath, XML→JSON), `xmllib.rs` (libxml2 bindings: validation, XPath), `xmlcmd.rs` (commands) |
| Remaining Edit/Search/View/Tools commands (`NppCommands.cpp`) | `extras.rs` |

`src/scintilla_consts.rs` and `src/lang_table.rs` are generated from `Scintilla.h`/`SciLexer.h` and from Notepad++'s `_langNameInfoArray`.

## Differences from Notepad++

- **Plugins, Plugins Admin, the Run menu, the Help menu and command-line options are not included.** Files open from Finder, the Dock, `open -a "Rusty Notepad" file` or File ▸ Open; command-line arguments are ignored (`--selftest` remains as a test hook). Notepad++ plugins are Windows DLLs that can't load on macOS. *About Rusty Notepad* is in the application menu.
- Windows-only features have no equivalent: the system tray, Windows Explorer/cmd integration (replaced by Finder and Terminal), shell extensions, the updater and the DOS OEM code pages other than 866 (not available in `encoding_rs`).
- Shortcuts follow macOS conventions (see above) and can be changed in the Shortcut Mapper.

## Vendored code

- `vendor/scintilla`: Scintilla 5.6.9 from Notepad++ 8.9.9.1 (`include`, `src`, `cocoa`). The only change: `EditView::PaintText` and `MarginView::PaintOneMargin` start painting at line 0 when the paint area begins above the document. Before this, a negative line was laid out, which wrote one byte before a `LineLayout` buffer and corrupted the heap (macOS asks for such areas during elastic overscroll).
- `vendor/lexilla`: Lexilla 5.5.5 from Notepad++ 8.9.9.1, including Notepad++'s own `LexSearchResult.cxx` and `LexUser.cxx`. The only change is in `LexUser.cxx`, which drops the unused `#include <windows.h>` and adds a portable `_itoa`.
- `resources/mermaid`: Mermaid 13.0.0 (`dist/mermaid.min.js` from the npm package, unmodified), with its `LICENSE` and `THIRD_PARTY_NOTICES`. It is embedded in the binary and runs only inside the Markdown Preview.
- `resources/`: `langs.model.xml`, `stylers.model.xml`, the themes, `functionList`, `autoCompletion`, `nativeLang`, `userDefineLangs`, `contextMenu.xml` and the icon, all from Notepad++.

## Icon and trademarks

The application icon is Notepad++'s icon, taken from the Notepad++ source tree. "Notepad++" and its logo belong to Don Ho; Rusty Notepad is an independent port and is not affiliated with or endorsed by the Notepad++ project.

## License

Rusty Notepad is free software under the **GNU General Public License v3 or later** (see `LICENSE`), as is Notepad++, from which it is derived.

- Notepad++ © Don Ho and contributors, GPL v3.
- Scintilla and Lexilla © Neil Hodgson, licensed under the Historical Permission Notice and Disclaimer (`vendor/*/License.txt`).
- Mermaid © Knut Sveidqvist and contributors, MIT License (`resources/mermaid/LICENSE`, bundled third-party notices in `resources/mermaid/THIRD_PARTY_NOTICES`).
