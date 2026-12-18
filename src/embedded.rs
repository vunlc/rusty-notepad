//! Notepad++ data files embedded at build time (see build.rs):
//! functionList/, autoCompletion/, nativeLang/, userDefineLangs/.

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

/// Bytes of an embedded file, e.g. `get("functionList/c.xml")`.
pub fn get(path: &str) -> Option<&'static [u8]> {
    FILES.iter().find(|(p, _)| *p == path).map(|(_, b)| *b)
}

/// UTF-8 text of an embedded file (a leading BOM is removed).
pub fn text(path: &str) -> Option<&'static str> {
    let b = get(path)?;
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    std::str::from_utf8(b).ok()
}

/// Files in an embedded directory: (file name, bytes).
pub fn list(dir: &str) -> impl Iterator<Item = (&'static str, &'static [u8])> + '_ {
    FILES.iter().filter_map(move |(p, b)| {
        let rest = p.strip_prefix(dir)?.strip_prefix('/')?;
        Some((rest, *b))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_dirs_present() {
        assert!(super::text("functionList/overrideMap.xml").is_some());
        assert!(super::list("autoCompletion").count() > 20);
        assert!(super::list("nativeLang").count() > 50);
        assert!(super::list("userDefineLangs").count() > 0);
    }
}
