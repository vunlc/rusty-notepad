# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

A macOS-only port of Notepad++ 8.9.9.1: the Scintilla 5 + Lexilla editing core (compiled from `vendor/` with Scintilla's own Cocoa backend) plus an application layer rewritten in Rust on AppKit via `objc2`. Logic is ported from Notepad++'s `PowerEditor/src`; the README's "How the source maps to Notepad++" table says which `src/*.rs` file corresponds to which Notepad++ source file. Check that table before looking for where something lives.

## Commands

```sh
cargo build                                   # first build compiles ~200 C++/ObjC++ files (Scintilla/Lexilla), <1 min
cargo run --release                           # run the app
cargo test                                    # unit tests
cargo test <name>                             # single test, e.g. cargo test localization_table_consistency
cargo run -- --selftest /tmp/rn-selftest      # end-to-end: real app, live Scintilla, ~140 checks, non-zero exit on failure
cargo run --release -- --perftest big.log /tmp/perf   # timings + memory for open/edit/search/save of a large file
./scripts/bundle.sh                           # build dist/Rusty Notepad.app (ad-hoc signed)
```

- `build.rs` panics on non-macOS targets. `.cargo/config.toml` sets `MACOSX_DEPLOYMENT_TARGET=11.0`.
- `--selftest` and `--perftest` set `RUSTY_NOTEPAD_CONFIG_DIR` to `<dir>/config`, so they never touch the user's settings in `~/Library/Application Support/Rusty Notepad/`. Building a session deletes snapshot files it doesn't recognise, so keep any new test mode isolated the same way.
- The self-test needs a GUI session (it opens a real window). It lives in `src/selftest.rs` as one long `run()` using `t.check(name, ok, || detail)`. Add end-to-end checks there for behaviour that needs a live editor; pure logic gets `#[cfg(test)]` unit tests in its own module.

## Architecture

**Single-threaded global state.** `main.rs` installs `ui::AppDelegate` and runs the NSApplication loop. All app state is one `App` struct (`app.rs`) held in a `thread_local! RefCell<Option<App>>`. Reach it from callbacks with `app::with_app(|a| ...)`. That returns `None` if `App` is already borrowed (re-entrant Scintilla notifications, nested modal run loops), so callbacks must tolerate being skipped. After each call `with_app` flushes deferred work (`mark_pending(PENDING_CHROME | PENDING_UI)` → `refresh_chrome` / `on_update_ui`). Other modules (`sci.rs`, `shortcuts.rs`, `localization.rs`, `mdpreview.rs`, `xmllib.rs`, …) keep their own thread-locals.

**Documents and views.** `App.docs: Vec<Doc>`; each `Doc` owns a Scintilla document pointer (`sci_doc`) that gets swapped into the shared `ScintillaView` (`App.sci`) when it becomes active. Per-doc view state (caret, scroll) is saved in `Doc.state`. Split view (`views.rs`) keeps the inactive view's docs in `App.other: Pane` and swaps panes. `with_other_pane` runs code against the other view. A doc in hex mode (`Doc.hex`) is shown in `App.hex_view` instead of `sci`.

**Scintilla access.** `sci.rs` wraps a `ScintillaView` and calls Scintilla through its direct function pointer (`Sci::send(msg, w, l)`, `send_str`, `send_bytes` and typed helpers such as `text()`, `set_sel()`). Message and lexer constants are in `scintilla_consts.rs`, which is generated from `Scintilla.h`/`SciLexer.h`. `lang_table.rs` is generated from Notepad++'s `_langNameInfoArray`. Regenerate these files; don't edit them by hand.

**Commands.** Every menu item's tag is a command id from `cmd.rs` (the counterpart of Notepad++'s `menuCmdID.h`; families use `*_BASE + index` or `*_RANGE`). The flow is: menu/shortcut → `ui.rs` `command:` selector → `app::dispatch(id)` (records into the macro if `cmd::is_recordable`) → `App::run_command` (`commands.rs`). That function first offers the id to `hex_command`, then matches the core ids, then falls through to `run_command_ext` (`extras.rs`), which forwards `TOOL_JSON_YAML_RANGE` to `jsoncmd.rs` and `TOOL_XML_RANGE` to `xmlcmd.rs`. A new command usually touches:
1. `cmd.rs`: the id
2. `menu.rs` (`build_main_menu`): the item and its default key equivalent
3. the right `match` arm in the dispatch chain
4. `localization.rs`: map it to a Notepad++ IDM in `CMD_TO_NPP` or an `english.xml` path in `CMD_TO_XML` so menus translate. The `localization_table_consistency` test parses `cmd.rs` and checks these tables.
5. optionally `resources/contextMenu.xml` (the editor's right-click menu) and `hexcmd::hex_refuses` if it is text-only

**Resources are compiled in.** `langs.model.xml`, `stylers.model.xml`, every theme, `contextMenu.xml` and Mermaid are `include_str!`'d. `build.rs` generates `$OUT_DIR/embedded.rs` from `resources/{functionList,autoCompletion,nativeLang,userDefineLangs}`, read through `embedded::get/text/list`. New files in those directories are picked up automatically. A new theme must be added to the list in `styles.rs`.

**Large files and hex.** Files are streamed into Scintilla in 4 MB chunks. At or above the large-file threshold (`Settings.large_file_size_mb`, default 200; sets `Doc.large_file`), styling, wrap, brace matching, completion, Function List and Markdown preview are off. Whole-document colourising stops at `COLOURISE_ALL_MAX` (4 MB). Search, save and status-bar code work on Scintilla's buffer directly (no full-text copy), and the session snapshot skips docs whose `doc_generation` hasn't changed. Keep new whole-document features within these limits and check them with `--perftest`.

**Local file access from document content.** Any file the app reads because a document points at it (Markdown images and links, JSON `$schema`/`$ref`, schema files) must go through `markdown::safe_local_path` (or `jsoncmd::local_schema_path`, which builds on it). That check resolves `..` lexically and refuses network and autofs mounts before and after symlink resolution. YAML is pre-scanned (alias expansion and depth limits) before loading. XML validation uses the system `libxml2` (`xmllib.rs`, `#[link(name = "xml2")]`) and loads only local schemas, never anything from the network.

## Conventions

- Module doc comments name the Notepad++ source they port. Keep that link when adding or porting code, and match Notepad++'s behaviour unless macOS conventions require otherwise (shortcuts use ⌘ where Notepad++ uses Ctrl; see the README table).
- `vendor/scintilla` is unmodified upstream. `vendor/lexilla` differs only in `LexUser.cxx`. Avoid changing vendored code; if you must, record the change in the README's "Vendored code" section.
- When behaviour changes, update the README's feature table and test description.
- Commit messages: an imperative summary line, then a body that explains what changed and why (bullets are fine), with measurements for performance work.
