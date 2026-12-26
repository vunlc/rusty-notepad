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

    pub fn bom(&self) -> &'static [u8] {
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
    /// Used by the tests (files are loaded with `decode_stream`).
    #[allow(dead_code)]
    pub encoding: TextEncoding,
    /// True when some bytes could not be represented and were replaced.
    #[allow(dead_code)]
    pub had_errors: bool,
}

/// Bytes of a non-UTF-8 file given to the charset detector.
const DETECT_SAMPLE: usize = 4 << 20;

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
    let bad_at = match std::str::from_utf8(bytes) {
        Ok(_) => return TextEncoding::Utf8,
        Err(e) => e.valid_up_to(),
    };
    guess_legacy(bytes, bad_at, &bytes[bad_at..])
}

/// The charset detector's verdict for a file that isn't valid UTF-8, from
/// the start of the file (`head`) and the stretch where UTF-8 first fails
/// (`bad`, which starts at file offset `bad_at`). chardetng over a whole
/// 500 MB file takes seconds; these two samples are what decide between
/// UTF-8 and the legacy code pages.
fn guess_legacy(head: &[u8], bad_at: usize, bad: &[u8]) -> TextEncoding {
    let mut det = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Allow);
    let head = &head[..head.len().min(DETECT_SAMPLE)];
    if bad_at + DETECT_SAMPLE / 4 <= head.len() {
        det.feed(head, true);
    } else {
        det.feed(head, false);
        // From where the head sample ends, or where UTF-8 fails if later.
        let skip = head.len().saturating_sub(bad_at).min(bad.len());
        let tail = &bad[skip..bad.len().min(skip + DETECT_SAMPLE / 4)];
        det.feed(tail, true);
    }
    let enc = det.guess(None, chardetng::Utf8Detection::Allow);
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

/// Decode with automatic detection (the reference `decode_stream` is
/// tested against).
#[cfg(test)]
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

/// Read a file's bytes from `r`, detect the encoding unless `enc` is given,
/// and hand the decoded UTF-8 text to `sink` a few megabytes at a time: a
/// large file is never held in memory, neither raw nor decoded. Detection
/// follows `detect_encoding`; when the file turns out not to be UTF-8
/// part-way through, `reset` is called (drop what the sink received) and
/// the file is decoded again from the start in the detected encoding.
pub fn decode_stream<R: std::io::Read + std::io::Seek>(
    r: &mut R,
    enc: Option<TextEncoding>,
    mut reset: impl FnMut(),
    mut sink: impl FnMut(&str),
) -> std::io::Result<TextEncoding> {
    use std::io::SeekFrom;
    const CHUNK: usize = 4 << 20;
    let head = read_up_to(r, CHUNK)?;
    let detected = enc.or_else(|| {
        if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
            Some(TextEncoding::Utf8Bom)
        } else if head.starts_with(&[0xFF, 0xFE]) {
            Some(TextEncoding::Utf16LeBom)
        } else if head.starts_with(&[0xFE, 0xFF]) {
            Some(TextEncoding::Utf16BeBom)
        } else {
            guess_utf16_without_bom(&head)
        }
    });
    if let Some(enc) = detected {
        r.seek(SeekFrom::Start(0))?;
        stream_decode(r, enc, &mut sink)?;
        return Ok(enc);
    }
    // Try UTF-8, passing valid text through as it is read.
    let mut eof = head.len() < CHUNK;
    let mut buf = head.clone();
    let mut offset = 0usize; // file offset of buf[0]
    loop {
        match std::str::from_utf8(&buf) {
            Ok(text) => {
                sink(text);
                if eof {
                    return Ok(TextEncoding::Utf8);
                }
                offset += buf.len();
                buf = read_up_to(r, CHUNK)?;
                eof = buf.len() < CHUNK;
            }
            Err(e) if e.error_len().is_none() && !eof => {
                // A character cut by the chunk boundary: carry it over.
                let valid = e.valid_up_to();
                sink(unsafe { std::str::from_utf8_unchecked(&buf[..valid]) });
                offset += valid;
                let more = read_up_to(r, CHUNK)?;
                eof = more.len() < CHUNK;
                buf = [&buf[valid..], &more[..]].concat();
            }
            Err(e) => {
                // Not UTF-8 (an invalid sequence, or one cut by the end).
                let valid = e.valid_up_to();
                let enc = guess_legacy(&head, offset + valid, &buf[valid..]);
                reset();
                r.seek(SeekFrom::Start(0))?;
                stream_decode(r, enc, &mut sink)?;
                return Ok(enc);
            }
        }
    }
}

/// Read until `n` bytes or the end of the input.
fn read_up_to(r: &mut impl std::io::Read, n: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut v = Vec::with_capacity(n);
    r.take(n as u64).read_to_end(&mut v)?;
    Ok(v)
}

/// Decode the whole input as `enc` (BOM stripped) into `sink`.
fn stream_decode(r: &mut impl std::io::Read, enc: TextEncoding, sink: &mut impl FnMut(&str)) -> std::io::Result<()> {
    const CHUNK: usize = 4 << 20;
    let (bom, encoding): (&[u8], &'static Encoding) = match enc {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => (&[0xEF, 0xBB, 0xBF], encoding_rs::UTF_8),
        TextEncoding::Utf16LeBom => (&[0xFF, 0xFE], encoding_rs::UTF_16LE),
        TextEncoding::Utf16BeBom => (&[0xFE, 0xFF], encoding_rs::UTF_16BE),
        TextEncoding::Legacy(e) => (&[], e),
    };
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut out = String::with_capacity(CHUNK + 16);
    let mut first = true;
    loop {
        let chunk = read_up_to(r, CHUNK)?;
        let last = chunk.len() < CHUNK;
        let mut input = &chunk[..];
        if first {
            input = input.strip_prefix(bom).unwrap_or(input);
            first = false;
        }
        loop {
            let (result, read, _) = decoder.decode_to_string(input, &mut out, last);
            input = &input[read..];
            if !out.is_empty() {
                sink(&out);
                out.clear();
            }
            if matches!(result, encoding_rs::CoderResult::InputEmpty) {
                break;
            }
        }
        if last {
            return Ok(());
        }
    }
}

/// `detect_eol` on raw bytes (the document's first line ending).
pub fn detect_eol_bytes(b: &[u8]) -> Option<Eol> {
    let i = b.iter().position(|&c| c == b'\r' || c == b'\n')?;
    Some(match b[i] {
        b'\n' => Eol::Lf,
        _ if b.get(i + 1) == Some(&b'\n') => Eol::CrLf,
        _ => Eol::Cr,
    })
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

/// Would `encode(text, enc)` have to replace characters? Encodes into a
/// small scratch buffer, stopping at the first one.
pub fn has_unmappable(text: &str, enc: TextEncoding) -> bool {
    let TextEncoding::Legacy(e) = enc else { return false };
    let mut encoder = e.output_encoding().new_encoder();
    let mut scratch = vec![0u8; 1 << 16];
    let mut rest = text;
    loop {
        let (result, read, _, unmappable) = encoder.encode_from_utf8(rest, &mut scratch, true);
        if unmappable {
            return true;
        }
        rest = &rest[read..];
        if matches!(result, encoding_rs::CoderResult::InputEmpty) {
            return false;
        }
    }
}

/// `encode(text, enc)` written to `w` a piece at a time (same bytes,
/// without building them in memory).
pub fn write_encoded(w: &mut impl std::io::Write, text: &str, enc: TextEncoding) -> std::io::Result<()> {
    w.write_all(enc.bom())?;
    let mut buf: Vec<u8> = Vec::with_capacity(1 << 16);
    match enc {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => w.write_all(text.as_bytes())?,
        TextEncoding::Utf16LeBom | TextEncoding::Utf16BeBom => {
            let le = enc == TextEncoding::Utf16LeBom;
            for u in text.encode_utf16() {
                buf.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
                if buf.len() >= 1 << 16 {
                    w.write_all(&buf)?;
                    buf.clear();
                }
            }
            w.write_all(&buf)?;
        }
        TextEncoding::Legacy(e) => {
            let mut encoder = e.output_encoding().new_encoder();
            buf.resize(1 << 16, 0);
            let mut rest = text;
            loop {
                let (result, read, written, _) = encoder.encode_from_utf8(rest, &mut buf, true);
                w.write_all(&buf[..written])?;
                rest = &rest[read..];
                if matches!(result, encoding_rs::CoderResult::InputEmpty) {
                    break;
                }
            }
        }
    }
    Ok(())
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
#[cfg(test)]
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

    fn streamed(bytes: &[u8], enc: Option<TextEncoding>) -> (String, TextEncoding) {
        let mut out = String::new();
        let mut cur = std::io::Cursor::new(bytes);
        let out_ref = std::cell::RefCell::new(&mut out);
        let enc = decode_stream(&mut cur, enc, || out_ref.borrow_mut().clear(), |s| out_ref.borrow_mut().push_str(s)).unwrap();
        (out, enc)
    }

    #[test]
    fn decode_stream_matches_decode() {
        let chunk = 4 << 20;
        // A multi-byte character cut by the chunk boundary.
        let mut cut = "a".repeat(chunk - 1);
        cut.push_str("é€ end\r\n");
        // Valid UTF-8 for more than a chunk, then a Windows-1251 byte.
        let mut late = "b".repeat(chunk + 100).into_bytes();
        late.extend(encoding_rs::WINDOWS_1251.encode("Привет, как дела? Всё хорошо.").0.iter());
        // Exactly one chunk; empty; truncated character at the end.
        let exact = "c".repeat(chunk).into_bytes();
        let mut truncated = "d".repeat(chunk + 5).into_bytes();
        truncated.push(0xC3);
        let cases: Vec<Vec<u8>> = vec![
            cut.as_bytes().to_vec(),
            [&[0xEF, 0xBB, 0xBF][..], cut.as_bytes()].concat(),
            encode(&cut, TextEncoding::Utf16LeBom).0,
            encode(&cut, TextEncoding::Utf16BeBom).0,
            "x".encode_utf16().chain("hello world, utf-16 without a bom".encode_utf16()).flat_map(|u| u.to_le_bytes()).collect(),
            late,
            exact,
            truncated,
            Vec::new(),
            b"caf\xE9 cr\xE8me".to_vec(),
        ];
        for bytes in cases {
            let want = decode(&bytes);
            let (got, enc) = streamed(&bytes, None);
            assert_eq!(enc, want.encoding, "{} bytes", bytes.len());
            assert!(got == want.text, "{} bytes, {:?}: text differs", bytes.len(), enc);
            // Given encoding.
            let (got, enc2) = streamed(&bytes, Some(want.encoding));
            assert_eq!(enc2, want.encoding);
            assert!(got == decode_as(&bytes, want.encoding).text);
        }
    }

    #[test]
    fn write_encoded_matches_encode() {
        let texts = ["plain", "café crème — 日本語 ☃ \u{1F600}", &"é".repeat(100_000)];
        let encs = [
            TextEncoding::Utf8,
            TextEncoding::Utf8Bom,
            TextEncoding::Utf16LeBom,
            TextEncoding::Utf16BeBom,
            TextEncoding::Legacy(encoding_rs::WINDOWS_1252),
            TextEncoding::Legacy(encoding_rs::SHIFT_JIS),
            TextEncoding::Legacy(encoding_rs::ISO_2022_JP),
        ];
        for text in texts {
            for enc in encs {
                let (want, lossy) = encode(text, enc);
                let mut got = Vec::new();
                write_encoded(&mut got, text, enc).unwrap();
                assert!(got == want, "{enc:?} {:?}", &text[..text.len().min(20)]);
                assert_eq!(has_unmappable(text, enc), lossy, "{enc:?}");
            }
        }
    }

    #[test]
    fn eol_from_bytes() {
        assert_eq!(detect_eol_bytes(b"a\r\nb"), Some(Eol::CrLf));
        assert_eq!(detect_eol_bytes(b"a\rb"), Some(Eol::Cr));
        assert_eq!(detect_eol_bytes(b"a\nb\r\n"), Some(Eol::Lf));
        assert_eq!(detect_eol_bytes(b"abc"), None);
    }

    #[test]
    fn detection_samples_where_utf8_fails() {
        // Plain ASCII for longer than the sample, then Windows-1251 text.
        let mut bytes = b"x".repeat(DETECT_SAMPLE * 2);
        bytes.extend(encoding_rs::WINDOWS_1251.encode("Привет, как дела? Всё хорошо, спасибо.").0.iter());
        assert_eq!(detect_encoding(&bytes), TextEncoding::Legacy(encoding_rs::WINDOWS_1251));
    }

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
