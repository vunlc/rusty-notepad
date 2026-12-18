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
| Encodings | Detects the BOM, UTF-16 without a BOM, UTF-8 and legacy code pages. *Encode in* (reinterpret) and *Convert to* ANSI, UTF-8, UTF-8-BOM, UTF-16 LE/BE BOM and about 35 character sets. Warns before saving characters that can't be represented |
| EOL | Detected per file and shown in the status bar. Convert between Windows (CR LF), Unix (LF) and Macintosh (CR) |
| Languages | Every language in Notepad++'s language menu. Detected by extension, well-known file names, shebang and first line |
| Highlighting | Notepad++ themes, smart highlighting of the selected word, brace matching, indent guides, current line, change-history margin, *Style all occurrences* (5 styles) |
| Find / Replace | Normal / Extended (`\n \t \x41 \u00e9 …`) / Regex (Perl syntax: back-references, look-around, `\U \L \E` in replacements), match case, whole word, wrap, in selection, backward. Find Next/Previous, Count, Replace, Replace All, Replace All in all open documents, Mark All (with bookmarking), Find All in current/all documents, **Find in Files** and **Replace in Files** with filters (`*.rs *.toml !target`), plus a **search results panel** you can click through (F4 / ⇧F4 to step) |
| Line operations | Duplicate, delete, move up/down, transpose, join, split, insert blank line above/below, remove (consecutive) duplicates, remove empty lines, sort (lexicographic, case-insensitive, integer, decimal comma/dot, ascending/descending), reverse, randomize |
| Editing | Case conversions (UPPER, lower, Proper, Sentence, iNVERT, ranDOm), toggle/line/block comments, trim leading/trailing, EOL↔space, TAB↔space, indent/unindent, insert date/time, Column Editor (text or number sequence in dec/hex/oct/bin), word completion, multi-caret and column (⌥-drag) selection, auto-indent, optional auto-close of brackets, read-only mode |
| Navigation | Go To line, go to/select matching brace, bookmarks (toggle, next/previous, cut/copy/remove bookmarked lines, remove unmarked, inverse), fold/unfold all, current level, or levels 1–8 |
| View | Word wrap, show whitespace/EOL/all characters, zoom, line numbers / bookmark / fold / change-history margins, vertical edge, always on top, full screen, summary, toggle tab bar and status bar |
| Macros | Record, play back, and run *N* times or until the end of the file. Scintilla actions and Edit-menu commands are both recorded |
| Other | Detects files changed or deleted by other programs (asks to reload), Preferences dialog, dark theme switches the window to dark appearance |

## Build and run

Requirements: macOS 11 or newer, the Xcode command-line tools (`xcode-select --install`) and Rust (stable).

```sh
cargo run --release -- path/to/file.txt   # run from the terminal
./scripts/bundle.sh                       # build dist/Rusty Notepad.app
open "dist/Rusty Notepad.app"
```

The first build compiles Scintilla and Lexilla, about 200 C++ / Objective-C++ files, which takes under a minute.

Settings, the session and unsaved-document snapshots are stored in `~/Library/Application Support/Rusty Notepad/`. **Settings ▸ Open Settings Folder** opens it.

## Tests

```sh
cargo test                                          # unit tests (encodings, search, line ops, languages, themes, …)
cargo run -- --selftest /tmp/rusty-notepad-selftest # end-to-end test driving the real editor
```

The self-test starts the real application with a live Scintilla view and runs about 45 checks without user interaction. It covers line operations, find/replace and regex replacement, the results panel, bookmarks, encodings and saving, language detection and lexing, folding, comments, auto-indent, tab state, macros, session snapshot/restore and themes. It exits with a non-zero status if any check fails.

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

`src/scintilla_consts.rs` and `src/lang_table.rs` are generated from `Scintilla.h`/`SciLexer.h` and from Notepad++'s `_langNameInfoArray`.

## Not ported (yet)

Plugins and Plugins Admin; the User Defined Language editor (`LexUser` is compiled but there is no UDL dialog); split/cloned views; Document Map; Function List; Folder as Workspace; Project panels; Clipboard History; Character Panel; printing; the Shortcut Mapper; the API-based function auto-completion and call tips; localisation; the Style Configurator dialog (themes can be chosen, not edited); incremental search; Run menu. DOS OEM code pages other than 866 aren't available in `encoding_rs`.

## Vendored code

- `vendor/scintilla`: Scintilla 5.6.9 from Notepad++ 8.9.9.1 (`include`, `src`, `cocoa`), unmodified.
- `vendor/lexilla`: Lexilla 5.5.5 from Notepad++ 8.9.9.1, including Notepad++'s own `LexSearchResult.cxx` and `LexUser.cxx`. The only change is in `LexUser.cxx`, which drops the unused `#include <windows.h>` and adds a portable `_itoa`.
- `resources/`: `langs.model.xml`, `stylers.model.xml` and the theme files from Notepad++.

## License

Rusty Notepad is free software under the **GNU General Public License v3 or later** (see `LICENSE`), as is Notepad++, from which it is derived.

- Notepad++ © Don Ho and contributors, GPL v3.
- Scintilla and Lexilla © Neil Hodgson, licensed under the Historical Permission Notice and Disclaimer (`vendor/*/License.txt`).
