//! Rusty Notepad — a macOS port of Notepad++ written in Rust.
//!
//! Notepad++ is © Don Ho and contributors (GPL v3). This port keeps its
//! editing core (Scintilla + Lexilla, built from vendor/ with the native
//! Cocoa backend) and re-implements the application layer in Rust.

mod app;
mod autocomplete;
mod cmd;
mod commands;
mod completion;
mod config;
mod context_menu;
mod dialogs;
mod embedded;
mod encoding;
mod extras;
mod find;
mod incsearch;
mod jsoncmd;
mod jsontools;
mod functionlist;
mod lang_table;
mod langs;
mod localization;
mod markdown;
mod mdpreview;
mod menu;
mod npc;
mod panels;
mod printing;
mod project;
mod sci;
mod shortcuts;
#[allow(dead_code)]
mod scintilla_consts;
mod search;
mod selftest;
mod style_config;
mod styles;
mod textops;
mod tools;
mod udl;
mod udl_ui;
mod ui;
mod views;
mod xmltools;
mod xmlcmd;
mod xmllib;

use objc2::runtime::ProtocolObject;
use objc2_app_kit::NSApplication;
use objc2_foundation::MainThreadMarker;

fn main() {
    let mtm = MainThreadMarker::new().expect("must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    let delegate = ui::AppDelegate::new(mtm);
    app::DELEGATE.with(|d| {
        let _ = d.set(delegate.clone());
    });
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}
