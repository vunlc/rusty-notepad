//! Compiles the Scintilla editing component (with its native Cocoa backend)
//! and the Lexilla lexer library — the same engine Notepad++ is built on —
//! into a static library that the Rust application links against.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|x| x == ext).unwrap_or(false))
        .collect();
    v.sort();
    v
}

fn main() {
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target != "macos" {
        panic!("rusty-notepad only targets macOS (Scintilla Cocoa backend)");
    }

    let sci = Path::new("vendor/scintilla");
    let lex = Path::new("vendor/lexilla");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=build.rs");

    // ---- Lexilla (pure C++17) -------------------------------------------
    let mut lexilla = cc::Build::new();
    lexilla
        .cpp(true)
        .std("c++17")
        .include(sci.join("include"))
        .include(lex.join("include"))
        .include(lex.join("lexlib"))
        .define("NDEBUG", None)
        .warnings(false)
        .flag_if_supported("-Wno-everything")
        .opt_level(2);
    lexilla.files(sources(&lex.join("lexlib"), "cxx"));
    lexilla.files(sources(&lex.join("lexers"), "cxx"));
    lexilla.file(lex.join("src/Lexilla.cxx"));
    lexilla.compile("lexilla");

    // ---- Scintilla core + Cocoa platform layer (Objective-C++, ARC) -------
    let mut scintilla = cc::Build::new();
    scintilla
        .cpp(true)
        .std("c++17")
        .include(sci.join("include"))
        .include(sci.join("src"))
        .include(sci.join("cocoa"))
        .define("NDEBUG", None)
        .define("SCI_LEXER", None)
        .warnings(false)
        .flag_if_supported("-Wno-everything")
        .opt_level(2);
    scintilla.files(sources(&sci.join("src"), "cxx"));
    scintilla.compile("scintilla_core");

    let mut cocoa = cc::Build::new();
    cocoa
        .cpp(true)
        .std("c++17")
        .include(sci.join("include"))
        .include(sci.join("src"))
        .include(sci.join("cocoa"))
        .define("NDEBUG", None)
        .flag("-x")
        .flag("objective-c++")
        .flag("-fobjc-arc")
        .warnings(false)
        .flag_if_supported("-Wno-everything")
        .opt_level(2);
    cocoa.files(sources(&sci.join("cocoa"), "mm"));
    cocoa.compile("scintilla_cocoa");

    embed_resources();

    for fw in ["Cocoa", "QuartzCore", "CoreText", "CoreGraphics", "Foundation", "AppKit"] {
        println!("cargo:rustc-link-lib=framework={fw}");
    }
    println!("cargo:rustc-link-lib=c++");
    // Keep the Objective-C classes (ScintillaView) from the static library.
    println!("cargo:rustc-link-arg=-ObjC");
}

/// Embed the Notepad++ data directories (function list parsers, auto
/// completion APIs, translations, user defined languages) into the binary
/// as a table of (relative path, bytes).
fn embed_resources() {
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("embedded.rs");
    let root = std::fs::canonicalize("resources").expect("resources dir");
    let mut entries = Vec::new();
    for dir in ["functionList", "autoCompletion", "nativeLang", "userDefineLangs"] {
        let d = root.join(dir);
        println!("cargo:rerun-if-changed=resources/{dir}");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&d)
            .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()).collect())
            .unwrap_or_default();
        files.sort();
        for f in files {
            let rel = format!("{dir}/{}", f.file_name().unwrap().to_string_lossy());
            entries.push(format!("    ({rel:?}, include_bytes!({:?})),", f.to_string_lossy()));
        }
    }
    let code = format!("pub static FILES: &[(&str, &[u8])] = &[\n{}\n];\n", entries.join("\n"));
    std::fs::write(out, code).unwrap();
}
