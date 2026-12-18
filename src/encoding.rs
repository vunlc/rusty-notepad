//! Text encoding detection and conversion.
//!
//! Mirrors the behaviour of Notepad++'s `Utf8_16_Read` / `Utf8_16_Write`
//! (PowerEditor/src/Utf8_16.cpp) and its use of uchardet: a byte order mark
//! wins, then UTF-16 without BOM is guessed from the NUL-byte pattern, then
//! valid UTF-8 is assumed, and finally a legacy code page is guessed.
//! Internally every document is held as UTF-8 (Scintilla `SC_CP_UTF8`).

use encoding_rs::Encoding;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    /// UTF-8 without BOM ("UTF-8" in the Encoding menu).
    Utf8,
    /// UTF-8 with BOM ("UTF-8-BOM").
    Utf8Bom,
    /// UTF-16 little endian with BOM ("UTF-16 LE BOM").
    Utf16LeBom,
    /// UTF-16 big endian with BOM ("UTF-16 BE BOM").
    Utf16BeBom,
    /// Any single/multi byte legacy code page ("ANSI" / character sets).
    Legacy(&'static Encoding),
}

impl Default for TextEncoding {
    fn default() -> Self {
        TextEncoding::Utf8
    }
}

impl TextEncoding {
    /// Name shown in the status bar (follows Notepad++ wording).
    pub fn display_name(&self) -> String {
        match self {
            TextEncoding::Utf8 => "UTF-8".into(),
            TextEncoding::Utf8Bom => "UTF-8-BOM".into(),
            TextEncoding::Utf16LeBom => "UTF-16 LE BOM".into(),
            TextEncoding::Utf16BeBom => "UTF-16 BE BOM".into(),
            TextEncoding::Legacy(e) => {
                if *e == encoding_rs::WINDOWS_1252 {
                    "ANSI".into()
                } else {
                    e.name().to_string()
                }
            }
        }
    }

    /// Stable identifier used in the session file.
    pub fn id(&self) -> String {
        match self {
            TextEncoding::Utf8 => "utf-8".into(),
            TextEncoding::Utf8Bom => "utf-8-bom".into(),
            TextEncoding::Utf16LeBom => "utf-16le-bom".into(),
            TextEncoding::Utf16BeBom => "utf-16be-bom".into(),
            TextEncoding::Legacy(e) => e.name().to_ascii_lowercase(),
        }
    }

    pub fn from_id(id: &str) -> Option<TextEncoding> {
        match id {
            "utf-8" => Some(TextEncoding::Utf8),
            "utf-8-bom" => Some(TextEncoding::Utf8Bom),
            "utf-16le-bom" => Some(TextEncoding::Utf16LeBom),
            "utf-16be-bom" => Some(TextEncoding::Utf16BeBom),
            other => Encoding::for_label(other.as_bytes()).map(TextEncoding::Legacy),
        }
    }

    fn bom(&self) -> &'static [u8] {
        match self {
            TextEncoding::Utf8Bom => &[0xEF, 0xBB, 0xBF],
            TextEncoding::Utf16LeBom => &[0xFF, 0xFE],
            TextEncoding::Utf16BeBom => &[0xFE, 0xFF],
            _ => &[],
        }
    }
}

/// Result of decoding raw file bytes.
#[derive(Debug)]
pub struct Decoded {
    pub text: String,
    pub encoding: TextEncoding,
    /// True when some bytes could not be represented and were replaced.
    #[allow(dead_code)]
    pub had_errors: bool,
}

/// Port of `Utf8_16_Read::determineEncoding` + the uchardet fallback.
pub fn detect_encoding(bytes: &[u8]) -> TextEncoding {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return TextEncoding::Utf8Bom;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return TextEncoding::Utf16LeBom;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return TextEncoding::Utf16BeBom;
    }
    if let Some(e) = guess_utf16_without_bom(bytes) {
        return e;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return TextEncoding::Utf8;
    }
    let mut det = chardetng::EncodingDetector::new();
    det.feed(bytes, true);
    let enc = det.guess(None, true);
    if enc == encoding_rs::UTF_8 {
        TextEncoding::Utf8
    } else {
        TextEncoding::Legacy(enc)
    }
}

/// Notepad++ treats a file as UTF-16 without BOM when, in the first bytes,
/// nearly every second byte is NUL (ASCII text in UTF-16).
fn guess_utf16_without_bom(bytes: &[u8]) -> Option<TextEncoding> {
    let n = bytes.len().min(1024) & !1;
    if n < 4 {
        return None;
    }
    let (mut even_nul, mut odd_nul) = (0usize, 0usize);
    for i in (0..n).step_by(2) {
        if bytes[i] == 0 {
            even_nul += 1;
        }
        if bytes[i + 1] == 0 {
            odd_nul += 1;
        }
    }
    let pairs = n / 2;
    // Treat as UTF-16 only if the pattern is very strong; without a BOM we
    // still save it back as UTF-16 with BOM (Notepad++ does the same for
    // its "uni16LE_NoBOM" detection when saving with BOM is preferred).
    if odd_nul * 10 >= pairs * 9 && even_nul == 0 {
        return Some(TextEncoding::Utf16LeBom);
    }
    if even_nul * 10 >= pairs * 9 && odd_nul == 0 {
        return Some(TextEncoding::Utf16BeBom);
    }
    None
}

/// Decode with automatic detection.
pub fn decode(bytes: &[u8]) -> Decoded {
    let enc = detect_encoding(bytes);
    decode_as(bytes, enc)
}

/// Decode bytes with a given encoding ("Encode in ..." in the menu).
pub fn decode_as(bytes: &[u8], enc: TextEncoding) -> Decoded {
    let (text, had_errors) = match enc {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
            let body = strip_prefix(bytes, &[0xEF, 0xBB, 0xBF]);
            let (cow, errs) = encoding_rs::UTF_8.decode_without_bom_handling(body);
            (cow.into_owned(), errs)
        }
        TextEncoding::Utf16LeBom => {
            let body = strip_prefix(bytes, &[0xFF, 0xFE]);
            let (cow, errs) = encoding_rs::UTF_16LE.decode_without_bom_handling(body);
            (cow.into_owned(), errs)
        }
        TextEncoding::Utf16BeBom => {
            let body = strip_prefix(bytes, &[0xFE, 0xFF]);
            let (cow, errs) = encoding_rs::UTF_16BE.decode_without_bom_handling(body);
            (cow.into_owned(), errs)
        }
        TextEncoding::Legacy(e) => {
            let (cow, errs) = e.decode_without_bom_handling(bytes);
            (cow.into_owned(), errs)
        }
    };
    Decoded { text, encoding: enc, had_errors }
}

fn strip_prefix<'a>(bytes: &'a [u8], prefix: &[u8]) -> &'a [u8] {
    bytes.strip_prefix(prefix).unwrap_or(bytes)
}

/// Encode UTF-8 text for writing to disk. Returns the bytes and whether some
/// characters could not be represented in the target encoding.
pub fn encode(text: &str, enc: TextEncoding) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(text.len() + 4);
    out.extend_from_slice(enc.bom());
    match enc {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
            out.extend_from_slice(text.as_bytes());
            (out, false)
        }
        TextEncoding::Utf16LeBom => {
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_le_bytes());
            }
            (out, false)
        }
        TextEncoding::Utf16BeBom => {
            for u in text.encode_utf16() {
                out.extend_from_slice(&u.to_be_bytes());
            }
            (out, false)
        }
        TextEncoding::Legacy(e) => {
            let (cow, _, unmappable) = e.encode(text);
            out.extend_from_slice(&cow);
            (out, unmappable)
        }
    }
}

/// Character set groups offered in Encoding ▸ Character sets, as in the
/// Notepad++ menu. Only code pages supported by `encoding_rs` are listed
/// (the DOS OEM code pages other than 866 are not available).
pub fn charset_groups() -> Vec<(&'static str, Vec<(&'static str, &'static Encoding)>)> {
    use encoding_rs::*;
    vec![
        ("Arabic", vec![("ISO 8859-6", ISO_8859_6), ("Windows-1256", WINDOWS_1256)]),
        ("Baltic", vec![("ISO 8859-4", ISO_8859_4), ("ISO 8859-13", ISO_8859_13), ("Windows-1257", WINDOWS_1257)]),
        ("Celtic", vec![("ISO 8859-14", ISO_8859_14)]),
        (
            "Cyrillic",
            vec![
                ("ISO 8859-5", ISO_8859_5),
                ("KOI8-R", KOI8_R),
                ("KOI8-U", KOI8_U),
                ("Macintosh", X_MAC_CYRILLIC),
                ("OEM 866", IBM866),
                ("Windows-1251", WINDOWS_1251),
            ],
        ),
        ("Central European", vec![("Windows-1250", WINDOWS_1250)]),
        ("Chinese", vec![("Big5 (Traditional)", BIG5), ("GB2312 (Simplified)", GBK), ("GB18030", GB18030)]),
        ("Eastern European", vec![("ISO 8859-2", ISO_8859_2)]),
        ("Greek", vec![("ISO 8859-7", ISO_8859_7), ("Windows-1253", WINDOWS_1253)]),
        ("Hebrew", vec![("ISO 8859-8", ISO_8859_8), ("Windows-1255", WINDOWS_1255)]),
        ("Japanese", vec![("Shift-JIS", SHIFT_JIS), ("EUC-JP", EUC_JP), ("ISO-2022-JP", ISO_2022_JP)]),
        ("Korean", vec![("EUC-KR / Windows 949", EUC_KR)]),
        ("Thai", vec![("TIS-620 / Windows-874", WINDOWS_874)]),
        ("Turkish", vec![("ISO 8859-3", ISO_8859_3), ("Windows-1254", WINDOWS_1254)]),
        (
            "Western European",
            vec![
                ("ISO 8859-1", WINDOWS_1252),
                ("ISO 8859-15", ISO_8859_15),
                ("Macintosh (Mac Roman)", MACINTOSH),
                ("Windows-1252", WINDOWS_1252),
            ],
        ),
        ("Vietnamese", vec![("Windows-1258", WINDOWS_1258)]),
    ]
}

/// End-of-line format of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
pub enum Eol {
    #[serde(rename = "crlf")]
    CrLf,
    #[serde(rename = "lf")]
    #[default]
    Lf,
    #[serde(rename = "cr")]
    Cr,
}

impl Eol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Eol::CrLf => "\r\n",
            Eol::Lf => "\n",
            Eol::Cr => "\r",
        }
    }
    /// Status bar label (Notepad++ wording).
    pub fn display_name(&self) -> &'static str {
        match self {
            Eol::CrLf => "Windows (CR LF)",
            Eol::Lf => "Unix (LF)",
            Eol::Cr => "Macintosh (CR)",
        }
    }
    /// Scintilla SC_EOL_* value.
    pub fn sci_mode(&self) -> usize {
        match self {
            Eol::CrLf => 0,
            Eol::Cr => 1,
            Eol::Lf => 2,
        }
    }
}

/// Detect the EOL format from the first line ending found
/// (same rule as Notepad++ `FileManager::getEOLFormatForm`).
pub fn detect_eol(text: &str) -> Option<Eol> {
    let b = text.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'\r' => {
                return Some(if b.get(i + 1) == Some(&b'\n') { Eol::CrLf } else { Eol::Cr });
            }
            b'\n' => return Some(Eol::Lf),
            _ => {}
        }
    }
    None
}

/// Heuristic used to refuse opening binary files as text: a NUL byte in the
/// first 8 KiB of a file that was not detected as UTF-16.
pub fn looks_binary(bytes: &[u8], enc: TextEncoding) -> bool {
    if matches!(enc, TextEncoding::Utf16LeBom | TextEncoding::Utf16BeBom) {
        return false;
    }
    bytes.iter().take(8192).any(|&b| b == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_bom_round_trip() {
        let bytes = b"\xEF\xBB\xBFh\xC3\xA9llo";
        let d = decode(bytes);
        assert_eq!(d.encoding, TextEncoding::Utf8Bom);
        assert_eq!(d.text, "héllo");
        let (out, lossy) = encode(&d.text, d.encoding);
        assert!(!lossy);
        assert_eq!(out, bytes);
    }

    #[test]
    fn utf16_round_trip() {
        for enc in [TextEncoding::Utf16LeBom, TextEncoding::Utf16BeBom] {
            let (bytes, _) = encode("aé\u{1F600}z", enc);
            let d = decode(&bytes);
            assert_eq!(d.encoding, enc);
            assert_eq!(d.text, "aé\u{1F600}z");
        }
    }

    #[test]
    fn utf16_without_bom_detected() {
        let bytes: Vec<u8> = "hello world".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(detect_encoding(&bytes), TextEncoding::Utf16LeBom);
        let d = decode(&bytes);
        assert_eq!(d.text, "hello world");
    }

    #[test]
    fn plain_utf8_and_legacy() {
        assert_eq!(detect_encoding(b"plain ascii"), TextEncoding::Utf8);
        // "café" in windows-1252
        let d = decode(b"caf\xE9 cr\xE8me br\xFBl\xE9e");
        assert!(matches!(d.encoding, TextEncoding::Legacy(_)));
        assert_eq!(d.text, "café crème brûlée");
    }

    #[test]
    fn legacy_unmappable_flagged() {
        let (_, lossy) = encode("日本", TextEncoding::Legacy(encoding_rs::WINDOWS_1252));
        assert!(lossy);
    }

    #[test]
    fn eol_detection() {
        assert_eq!(detect_eol("a\r\nb\n"), Some(Eol::CrLf));
        assert_eq!(detect_eol("a\nb\r\n"), Some(Eol::Lf));
        assert_eq!(detect_eol("a\rb"), Some(Eol::Cr));
        assert_eq!(detect_eol("ab"), None);
    }

    #[test]
    fn ids_round_trip() {
        for e in [
            TextEncoding::Utf8,
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16LeBom,
            TextEncoding::Utf16BeBom,
            TextEncoding::Legacy(encoding_rs::SHIFT_JIS),
        ] {
            assert_eq!(TextEncoding::from_id(&e.id()), Some(e));
        }
    }
}
