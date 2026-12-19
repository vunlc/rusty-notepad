//! Large-file performance harness, run with
//! `rusty-notepad --perftest <file> [<dir>]`.
//!
//! Drives the real editor (live Scintilla view, documents, panels) on a big
//! file and prints how long each user-visible step takes: opening, typing,
//! the status bar / UI update after an edit, selecting a word, searching,
//! switching tabs, the periodic snapshot, saving and closing. Nothing here
//! touches the user's session: settings are reset to defaults and the save
//! goes to a copy in `<dir>`.

use crate::app::App;
use crate::scintilla_consts::*;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub fn perftest_args() -> Option<(PathBuf, PathBuf)> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--perftest" {
            let file = PathBuf::from(args.next()?);
            let dir = args.next().map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("rusty-notepad-perftest"));
            return Some((file, dir));
        }
    }
    None
}

fn time<R>(label: &str, f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let r = f();
    eprintln!("  {:>9.1} ms  {:>6.0} MiB  {label}", t.elapsed().as_secs_f64() * 1000.0, footprint_mb());
    r
}

/// Current physical footprint (what Activity Monitor shows as Memory).
pub fn footprint_mb() -> f64 {
    #[repr(C)]
    struct RusageInfoV0 {
        uuid: [u8; 16],
        user_time: u64,
        system_time: u64,
        pkg_idle_wkups: u64,
        interrupt_wkups: u64,
        pageins: u64,
        wired_size: u64,
        resident_size: u64,
        phys_footprint: u64,
        proc_start_abstime: u64,
        proc_exit_abstime: u64,
    }
    extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut RusageInfoV0) -> i32;
    }
    let mut info: RusageInfoV0 = unsafe { std::mem::zeroed() };
    if unsafe { proc_pid_rusage(std::process::id() as i32, 0, &mut info) } != 0 {
        return 0.0;
    }
    info.phys_footprint as f64 / 1048576.0
}

fn rss_mb() -> f64 {
    // ru_maxrss is in bytes on macOS.
    let mut u: libc_rusage = unsafe { std::mem::zeroed() };
    unsafe { getrusage(0, &mut u) };
    u.ru_maxrss as f64 / (1024.0 * 1024.0)
}

#[repr(C)]
struct libc_rusage {
    ru_utime: [i64; 2],
    ru_stime: [i64; 2],
    ru_maxrss: i64,
    _rest: [i64; 13],
}

extern "C" {
    fn getrusage(who: i32, usage: *mut libc_rusage) -> i32;
}

pub fn run(app: &mut App, file: &Path, dir: &Path) -> i32 {
    let _ = std::fs::create_dir_all(dir);
    let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    eprintln!("Rusty Notepad perf test: {} ({:.1} MiB)", file.display(), size as f64 / 1048576.0);
    let t0 = Instant::now();
    let idx = match time("open file", || app.open_file(file)) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("open failed: {e}");
            return 1;
        }
    };
    time("first UI update + paint", || {
        app.on_update_ui(true);
        app.window.display();
    });
    eprintln!(
        "  lines: {}  length: {}  lexer: {}  large-file mode: {}  peak RSS {:.0} MiB",
        app.sci.line_count(),
        app.sci.length(),
        app.docs[idx].lang,
        app.is_large_doc(idx),
        rss_mb()
    );
    let mid = app.sci.line_start(app.sci.line_count() / 2);
    time("go to middle + paint", || {
        app.sci.goto_pos(mid);
        app.on_update_ui(true);
        app.window.display();
    });
    time("20 x page down + paint", || {
        for _ in 0..20 {
            app.sci.call(SCI_PAGEDOWN);
            app.on_update_ui(true);
            app.window.display();
        }
    });
    time("type 20 chars in the middle (each with UI update + paint)", || {
        for _ in 0..20 {
            app.sci.send_str(SCI_REPLACESEL, 0, "x");
            app.on_update_ui(true);
            app.panels_content_changed();
            app.window.display();
        }
    });
    time("undo 20", || {
        for _ in 0..20 {
            app.sci.call(SCI_UNDO);
        }
        app.on_update_ui(true);
    });
    time("select word + smart highlight", || {
        let p = app.sci.current_pos();
        let ws = app.sci.send(SCI_WORDSTARTPOSITION, p + 30, 1) as usize;
        let we = app.sci.send(SCI_WORDENDPOSITION, p + 30, 1) as usize;
        app.sci.set_sel(ws, we);
        app.on_update_ui(true);
    });
    time("select all + status", || {
        app.sci.call(SCI_SELECTALL);
        app.on_update_ui(true);
    });
    time("extend select-all by one (status again)", || {
        app.sci.call(SCI_CHARLEFTEXTEND);
        app.on_update_ui(true);
        app.sci.goto_pos(mid);
    });
    time("find next (literal, from middle)", || {
        app.sci.goto_pos(mid);
        app.settings.find_history.insert(0, "TIMEOUT session".into());
        app.find_next(true)
    });
    time("go to end + paint", || {
        app.sci.call(SCI_DOCUMENTEND);
        app.on_update_ui(true);
        app.window.display();
    });
    time("word wrap on + paint", || {
        app.settings.word_wrap = true;
        app.apply_view_settings();
        app.sci.goto_pos(mid);
        app.window.display();
    });
    time("word wrap off + paint", || {
        app.settings.word_wrap = false;
        app.apply_view_settings();
        app.window.display();
    });
    time("show Document Map + paint", || {
        app.show_panel(crate::panels::DOCMAP);
        app.window.display();
    });
    time("show Function List", || {
        app.show_panel(crate::panels::FUNCLIST);
        app.panels_tick();
    });
    time("new tab + switch back", || {
        let n = app.new_doc();
        app.switch_to(idx);
        app.window.display();
        n
    });
    time("panels tick", || app.panels_tick());
    app.sci.send_str(SCI_REPLACESEL, 0, "x");
    time("periodic snapshot (dirty doc)", || {
        app.settings.remember_session = true;
        app.settings.backup_unsaved = true;
        app.periodic_backup()
    });
    app.sci.call(SCI_UNDO);
    let copy = dir.join(file.file_name().unwrap_or_default());
    let ok = time("save (to copy)", || app.write_doc(idx, &copy).is_ok());
    let same = ok && files_equal(file, &copy);
    eprintln!("  saved copy is byte-identical: {same}");
    let _ = std::fs::remove_file(&copy);
    time("switch to the other tab", || app.switch_to(1 - idx.min(1)));
    time("close", || app.close_doc_silently(idx));
    for _ in 0..2 {
        let i = time("open again", || app.open_file(file).unwrap_or(0));
        time("close again", || app.close_doc_silently(i));
    }
    eprintln!("  total {:.1} s, peak RSS {:.0} MiB", t0.elapsed().as_secs_f64(), rss_mb());
    0
}

/// Compare two files a megabyte at a time (reading both whole would skew
/// the memory figures).
fn files_equal(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let (Ok(fa), Ok(fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ra, mut rb) = (std::io::BufReader::new(fa), std::io::BufReader::new(fb));
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        let na = ra.read(&mut ba).unwrap_or(0);
        if na == 0 {
            return rb.read(&mut bb[..1]).unwrap_or(1) == 0;
        }
        if rb.read_exact(&mut bb[..na]).is_err() || ba[..na] != bb[..na] {
            return false;
        }
    }
}
