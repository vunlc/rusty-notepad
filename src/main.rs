//! Rusty Notepad — a macOS port of Notepad++ written in Rust.
//!
//! Notepad++ is © Don Ho and contributors (GPL v3). This port keeps its
//! editing core (Scintilla + Lexilla, built from vendor/ with the native
//! Cocoa backend) and re-implements the application layer in Rust.

mod app;
mod autocomplete;
mod cmd;
mod commands;
mod config;
mod dialogs;
mod embedded;
mod encoding;
mod find;
mod lang_table;
mod langs;
mod localization;
mod menu;
mod plugins;
mod sci;
#[allow(dead_code)]
mod scintilla_consts;
mod search;
mod selftest;
mod styles;
mod textops;
mod udl;
mod ui;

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
