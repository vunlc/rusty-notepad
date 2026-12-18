# Rusty Notepad plugins

Rusty Notepad loads plugins written against the Notepad++ plugin interface,
recompiled as macOS dynamic libraries (`.dylib`). Windows plugin DLLs cannot run
on macOS, but their **source code** can usually be rebuilt with few changes.

| Path | What |
|------|------|
| `include/RustyNotepadPlugin.h` | The interface: Notepad++'s `PluginInterface.h` + `Notepad_plus_msgs.h` in one C/C++ header |
| `sample/HelloPlugin.c` | A complete sample plugin (C) |
| `sample/build.sh` | Builds `sample/build/HelloPlugin.dylib` |
| `../src/plugins.rs` | The host side (loader, message routing) |

## Installing a plugin

Each plugin lives in its own folder, named after the dylib:

```
~/Library/Application Support/Rusty Notepad/plugins/<Name>/<Name>.dylib
```

for example

```sh
plugins/sample/build.sh
mkdir -p ~/Library/Application\ Support/Rusty\ Notepad/plugins/HelloPlugin
cp plugins/sample/build/HelloPlugin.dylib \
   ~/Library/Application\ Support/Rusty\ Notepad/plugins/HelloPlugin/
```

Restart Rusty Notepad; the plugin's commands appear in the **Plugins** menu.
Plugin settings belong in `~/Library/Application Support/Rusty Notepad/plugins/Config/`
(the answer of `NPPM_GETPLUGINSCONFIGDIR`).

A plugin that fails to load (not a dylib, wrong architecture, missing export,
`isUnicode()` returning TRUE, empty `FuncItem` array) is skipped and reported.
Unsigned dylibs downloaded from the internet may need
`xattr -d com.apple.quarantine <Name>.dylib` before macOS lets them load.

## Building the sample

```sh
plugins/sample/build.sh            # -> plugins/sample/build/HelloPlugin.dylib
plugins/sample/build.sh /some/dir  # -> /some/dir/HelloPlugin.dylib
```

It builds a universal (arm64 + x86_64) dylib when the toolchain allows,
otherwise a native one. The essential command is:

```sh
cc -dynamiclib -fvisibility=hidden -I plugins/include HelloPlugin.c -o HelloPlugin.dylib
```

The sample has five menu items: *Insert Hello* (asks `NPPM_GETCURRENTSCINTILLA`,
then sends `SCI_REPLACESEL` to that view; default shortcut Cmd+Option+H),
*Show Current File Path* (`NPPM_GETFULLCURRENTPATH` + `MessageBox`), a separator,
*About Hello Plugin* (shows how many `NPPN_READY` / `NPPN_FILESAVED` it received
in `beNotified`) and *Toggle Check Mark* (`NPPM_SETMENUITEMCHECK` with its
`_cmdID`).

## Differences from Windows Notepad++

1. **Strings are UTF-8 `char`.** Every `wchar_t*` / `TCHAR*` of the Notepad++
   API (`getName()`, `FuncItem::_itemName`, `NPPM_GETFULLCURRENTPATH`,
   `NPPM_DOOPEN`, ...) is a NUL-terminated UTF-8 `char*`. Buffer sizes are in
   bytes. `TCHAR` is `char`, `TEXT()` / `_T()` are no-ops, and `isUnicode()`
   must return `FALSE`.
2. **Handles are opaque.** `HWND`, `HMENU`, `HICON`, ... are `void*`.
   `_nppHandle`, `_scintillaMainHandle`, `_scintillaSecondHandle` are tokens
   that are only meaningful as the first argument of `SendMessage()` and for
   comparing with `SCNotification::nmhdr.hwndFrom`.
3. **`SendMessage` comes from the host.** `NppData` has a fourth member,
   `intptr_t (*sendMessage)(void *handle, unsigned msg, uintptr_t wParam, intptr_t lParam)`.
   The header defines `SendMessage` / `::SendMessage` on top of it (through the
   weak global `rnpp_host`, filled in by the host before `setInfo()`; you can
   also call `RNPP_SET_HOST(nppData)` in `setInfo()`), so existing calls compile
   unchanged. Call it on the main thread only.
4. **Messages to Scintilla handles** go straight to the view's Scintilla direct
   function, so all `SCI_*` messages work as on Windows.
5. **No Win32 UI.** Win32 dialogs, docking panels (`NPPM_DMM*`), toolbar icons,
   `HMENU` manipulation, `GetDlgItem`, etc. do not exist. Write any UI with
   Cocoa (Objective-C/Swift in the same dylib) or keep to menu commands.
   `MessageBox()` is provided and maps to the Rusty-Notepad-only message
   `RNPPM_MESSAGEBOX`. Messages without a macOS meaning keep their numbers but
   may answer 0/FALSE.
6. **Exports** use `__attribute__((visibility("default")))` (`RNPP_EXPORT`);
   `__declspec(dllexport)` and `__cdecl` are defined as compatible macros.
7. `MAX_PATH` is 1024. `ShortcutKey::_key` is still a Windows virtual-key code;
   `_isCtrl` means the Command key.
8. **Module names** for `NPPM_MSGTOPLUGIN` are `<Name>.dylib` (a `<Name>.dll`
   destination is accepted too).
9. **Scintilla header.** The vendored, Notepad++-patched `Scintilla.h` is C++
   only. C++ plugins may add `-I vendor/scintilla/include` and get it included
   automatically; otherwise (and in C) `RustyNotepadPlugin.h` provides an
   identical `SCNotification` and you define the `SCI_*` numbers you use.

All `NPPM_*`, `NPPN_*`, `LangType`, `FuncItem`, `ShortcutKey` and `SCNotification`
values and layouts are otherwise identical to Notepad++ 8.9.9.1.

## Porting an existing Notepad++ plugin

1. Replace `#include "PluginInterface.h"` / `"Notepad_plus_msgs.h"` /
   `<windows.h>` with `#include "RustyNotepadPlugin.h"`.
2. Change `wchar_t` / `std::wstring` / `L"..."` to `char` / `std::string` /
   `"..."` (or `TCHAR` / `TEXT("...")`), and `wcs*` / `_tcs*` / `swprintf` to their
   narrow equivalents. Remember that strings are now UTF-8.
3. Make `isUnicode()` return `FALSE` and `getName()` return `const char*`.
4. Keep `setInfo(NppData)`; `nppData._nppHandle` and the two Scintilla handles
   work as before with `SendMessage`.
5. Remove or rewrite Win32-only code (dialogs, `DllMain`, resources, registry,
   docking). `DllMain`'s `DLL_PROCESS_ATTACH` work can move to `setInfo()`,
   `DLL_PROCESS_DETACH` work to the `NPPN_SHUTDOWN` notification.
6. Build: `c++ -std=c++17 -dynamiclib -fvisibility=hidden -I<repo>/plugins/include
   [-I<repo>/vendor/scintilla/include] *.cpp -o <Name>.dylib`
   (add `-arch arm64 -arch x86_64` for a universal binary,
   `-framework Cocoa` if you use AppKit), and install it as shown above.

The full documentation of each message is kept next to its `#define` in
`RustyNotepadPlugin.h`; see also <https://npp-user-manual.org/docs/plugin-communication/>.
