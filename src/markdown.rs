//! Markdown → sanitized HTML for the Markdown Preview panel.
//!
//! CommonMark plus the GitHub extensions (tables, task lists, strikethrough,
//! footnotes) via pulldown-cmark. Fenced ```mermaid blocks become
//! `<pre class="mermaid">` elements that the preview page renders with
//! Mermaid. The result is cleaned with ammonia so a document can never run
//! script in the preview; local images are inlined as data: URIs and
//! relative links are resolved against the document's folder.

use ammonia::{Builder, UrlRelative};
use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// File extensions treated as Markdown.
pub const EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd", "mkdn", "mdwn", "mdtxt", "mdtext", "rmd"];

/// Images larger than this are not inlined.
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

pub fn is_markdown_path(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).map(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str())).unwrap_or(false)
}

/// A document is previewed as Markdown when its file name says so or it uses
/// a Markdown user defined language (Notepad++ ships "Markdown (preinstalled)").
pub fn is_markdown(path: Option<&Path>, udl: Option<&str>) -> bool {
    path.map(is_markdown_path).unwrap_or(false) || udl.map(|u| u.to_ascii_lowercase().contains("markdown")).unwrap_or(false)
}

/// Render Markdown to sanitized HTML. `base` is the folder relative links and
/// images resolve against (None for unsaved documents).
pub fn render(md: &str, base: Option<&Path>) -> String {
    let raw = to_html(md);
    sanitize(&raw, base)
}

fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_GFM
}

/// Markdown → (unsanitized) HTML, with mermaid blocks and heading ids.
pub fn to_html(md: &str) -> String {
    let events: Vec<Event> = Parser::new_ext(md, options()).collect();
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    let mut slugs: HashMap<String, usize> = HashMap::new();
    let mut i = 0;
    while i < events.len() {
        match &events[i] {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if is_mermaid(info) => {
                let mut src = String::new();
                i += 1;
                while i < events.len() {
                    match &events[i] {
                        Event::End(TagEnd::CodeBlock) => break,
                        Event::Text(t) | Event::Code(t) => src.push_str(t),
                        _ => {}
                    }
                    i += 1;
                }
                out.push(Event::Html(CowStr::from(format!("<pre class=\"mermaid\">{}</pre>\n", escape(&src)))));
            }
            Event::Start(Tag::Heading { level, id, classes, attrs }) => {
                let id = match id {
                    Some(id) => Some(id.clone()),
                    None => {
                        let mut text = String::new();
                        for e in &events[i + 1..] {
                            match e {
                                Event::End(TagEnd::Heading(_)) => break,
                                Event::Text(t) | Event::Code(t) => text.push_str(t),
                                _ => {}
                            }
                        }
                        Some(CowStr::from(unique_slug(&text, &mut slugs)))
                    }
                };
                out.push(Event::Start(Tag::Heading { level: *level, id, classes: classes.clone(), attrs: attrs.clone() }));
            }
            e => out.push(e.clone()),
        }
        i += 1;
    }
    let mut html = String::with_capacity(md.len() * 3 / 2);
    pulldown_cmark::html::push_html(&mut html, out.into_iter());
    // Table alignment arrives as inline styles, which the sanitizer drops.
    for a in ["left", "center", "right"] {
        html = html.replace(&format!(" style=\"text-align: {a}\""), &format!(" align=\"{a}\""));
    }
    html
}

fn is_mermaid(info: &str) -> bool {
    info.split(|c: char| c.is_whitespace() || c == '{' || c == ',').next().map(|w| w.eq_ignore_ascii_case("mermaid")).unwrap_or(false)
}

/// GitHub-style heading anchor: lower case, spaces to '-', punctuation dropped.
fn unique_slug(text: &str, seen: &mut HashMap<String, usize>) -> String {
    let mut s = String::new();
    for c in text.trim().chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            s.extend(c.to_lowercase());
        } else if c.is_whitespace() {
            s.push('-');
        }
    }
    if s.is_empty() {
        s.push_str("section");
    }
    let n = seen.entry(s.clone()).or_insert(0);
    let out = if *n == 0 { s } else { format!("{s}-{n}") };
    *n += 1;
    out
}

pub fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

/// Clean HTML so it is safe to show: no script, no event handlers, no
/// styles; only http/https/mailto/file links and data: images.
pub fn sanitize(html: &str, base: Option<&Path>) -> String {
    let base_img = base.map(Path::to_path_buf);
    let base_link = base.map(Path::to_path_buf);
    let mut b = Builder::default();
    b.add_tags(["input", "section", "tfoot"])
        .add_generic_attributes(["id", "class"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("ol", ["start"])
        .add_tag_attributes("a", ["title"])
        .add_tag_attributes("img", ["title"])
        .add_url_schemes(["mailto", "file", "data"])
        .strip_comments(true)
        .attribute_filter(move |elem, attr, value| match (elem, attr) {
            ("img", "src") => image_src(value, base_img.as_deref()).map(Cow::Owned),
            ("input", "type") => Some(Cow::Borrowed("checkbox")),
            // data: URLs are only for inlined images.
            (_, "href" | "src" | "cite" | "data") if value.trim_start().to_ascii_lowercase().starts_with("data:") => None,
            _ => Some(Cow::Borrowed(value)),
        })
        .url_relative(UrlRelative::Custom(Box::new(LinkResolver(base_link))));
    b.clean(html).to_string()
}

struct LinkResolver(Option<PathBuf>);

impl<'a> ammonia::UrlRelativeEvaluate<'a> for LinkResolver {
    fn evaluate<'url>(&self, url: &'url str) -> Option<Cow<'url, str>> {
        if url.starts_with('#') {
            return Some(Cow::Borrowed(url));
        }
        let base = self.0.as_deref()?;
        Some(Cow::Owned(resolve_link(url, base)))
    }
}

/// Resolve a relative link to a file:// URL, keeping any #fragment.
fn resolve_link(url: &str, base: &Path) -> String {
    let (path_part, frag) = match url.find('#') {
        Some(i) => (&url[..i], &url[i..]),
        None => (url, ""),
    };
    let path_part = path_part.split('?').next().unwrap_or("");
    let p = resolve_path(path_part, base);
    format!("{}{}", file_url(&p), frag)
}

fn resolve_path(rel: &str, base: &Path) -> PathBuf {
    let decoded = percent_decode(rel);
    let p = Path::new(&decoded);
    let joined = if p.is_absolute() { p.to_path_buf() } else { base.join(p) };
    normalize(&joined)
}

/// Resolve "." and ".." without touching the file system.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

#[repr(C)]
struct StatFs {
    f_bsize: u32,
    f_iosize: i32,
    f_blocks: u64,
    f_bfree: u64,
    f_bavail: u64,
    f_files: u64,
    f_ffree: u64,
    f_fsid: [i32; 2],
    f_owner: u32,
    f_type: u32,
    f_flags: u32,
    f_fssubtype: u32,
    f_fstypename: [u8; 16],
    f_mntonname: [u8; 1024],
    f_mntfromname: [u8; 1024],
    f_flags_ext: u32,
    f_reserved: [u32; 7],
}

unsafe extern "C" {
    #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
    fn statfs(path: *const std::ffi::c_char, buf: *mut StatFs) -> std::ffi::c_int;
}

/// Is `dir` on an autofs file system (/net, /home, …)? Unknown counts as yes.
fn is_automount_dir(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return true };
    let mut buf = std::mem::MaybeUninit::<StatFs>::zeroed();
    if unsafe { statfs(c.as_ptr(), buf.as_mut_ptr()) } != 0 {
        return true;
    }
    let fs = unsafe { buf.assume_init_ref() };
    let name = fs.f_fstypename.split(|b| *b == 0).next().unwrap_or(&[]);
    name.eq_ignore_ascii_case(b"autofs")
}

/// The canonical form of a local file path that is safe to touch, or None.
/// The path is first normalized and checked without any file system call
/// (so `/tmp/../net/host` is caught before macOS would mount it), then
/// resolved through symlinks and checked again.
pub fn safe_local_path(p: &Path) -> Option<PathBuf> {
    let norm = normalize(p);
    if !norm.is_absolute() || is_network_path(&norm) {
        return None;
    }
    // Resolve symlinks one component at a time, checking every link target
    // before it is followed (std::fs::canonicalize would follow a link into
    // /net, mounting it, before we could look).
    let mut pending: Vec<std::ffi::OsString> = norm.components().skip(1).map(|c| c.as_os_str().to_os_string()).collect();
    pending.reverse();
    let mut cur = PathBuf::from("/");
    let mut hops = 0;
    while let Some(c) = pending.pop() {
        if c == ".." {
            cur.pop();
            continue;
        }
        if c == "." {
            continue;
        }
        let next = cur.join(&c);
        // Names are compared by spelling first; then, whatever the spelling
        // (case, Unicode folding), never look inside an automounter
        // directory: a lookup there mounts a share.
        if is_network_path(&next) || is_automount_dir(&cur) {
            return None;
        }
        let meta = std::fs::symlink_metadata(&next).ok()?;
        if meta.file_type().is_symlink() {
            hops += 1;
            if hops > 40 {
                return None;
            }
            let target = std::fs::read_link(&next).ok()?;
            if target.is_absolute() {
                if is_network_path(&normalize(&target)) {
                    return None;
                }
                cur = PathBuf::from("/");
            } else if is_network_path(&normalize(&cur.join(&target))) {
                return None;
            }
            for comp in target.components().rev() {
                match comp {
                    std::path::Component::RootDir | std::path::Component::Prefix(_) => {}
                    c => pending.push(c.as_os_str().to_os_string()),
                }
            }
        } else {
            cur = next;
        }
    }
    Some(cur)
}

/// A local image (relative path or file:// URL) becomes a data: URI; remote
/// images pass through; anything else is dropped.
fn image_src(value: &str, base: Option<&Path>) -> Option<String> {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(v.to_string());
    }
    if lower.starts_with("data:image/") && !lower.starts_with("data:image/svg") {
        return Some(v.to_string());
    }
    let path = if lower.starts_with("file://") {
        let rest = &v[7..];
        let rest = if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case("localhost") { &rest[9..] } else { rest };
        if !rest.starts_with('/') {
            return None; // file://otherhost/…
        }
        PathBuf::from(percent_decode(rest.split(['?', '#']).next().unwrap_or("")))
    } else if v.contains(':') && !v.starts_with('/') && !v.starts_with('.') {
        return None; // some other scheme
    } else {
        let rel = v.split(['?', '#']).next().unwrap_or("");
        let base = if Path::new(rel).is_absolute() { Path::new("/") } else { base? };
        resolve_path(rel, base)
    };
    let mime = image_mime(&path)?;
    // Touching auto-mounted network paths makes macOS contact other
    // machines (and blocks the UI while it does).
    let real = safe_local_path(&path)?;
    let meta = std::fs::metadata(&real).ok()?;
    if !meta.is_file() || meta.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let bytes = std::fs::read(&real).ok()?;
    Some(format!("data:{mime};base64,{}", base64(&bytes)))
}

/// Auto-mounted network locations (autofs `/net`, `/Network`, `/automount`)
/// and file URLs naming another host.
pub fn is_network_path(p: &Path) -> bool {
    // The default macOS volume is case-insensitive, so /NET is /net.
    let lower = PathBuf::from(p.to_string_lossy().to_lowercase());
    ["/net", "/network", "/automount", "/system/volumes/data/net", "/system/volumes/data/network"]
        .iter()
        .any(|root| lower.starts_with(root))
}

fn image_mime(p: &Path) -> Option<&'static str> {
    let e = p.extension()?.to_str()?.to_ascii_lowercase();
    Some(match e.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "svg" => "image/svg+xml",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        _ => return None,
    })
}

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        o.push(T[(n >> 18) as usize & 63] as char);
        o.push(T[(n >> 12) as usize & 63] as char);
        o.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    o
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// file:// URL for an absolute path.
pub fn file_url(p: &Path) -> String {
    let mut o = String::from("file://");
    for &c in p.to_string_lossy().as_bytes() {
        if c.is_ascii_alphanumeric() || b"/-_.~".contains(&c) {
            o.push(c as char);
        } else {
            o.push_str(&format!("%{c:02X}"));
        }
    }
    o
}

/// Path of a file:// URL (percent-decoded).
pub fn path_from_file_url(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let rest = rest.split(['#', '?']).next().unwrap_or("");
    Some(PathBuf::from(percent_decode(rest)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn automount_dirs_are_recognised() {
        // auto_home is mounted on every Mac; the struct layout must be right
        // for this to read "autofs".
        assert!(super::is_automount_dir(std::path::Path::new("/System/Volumes/Data/home")));
        assert!(!super::is_automount_dir(std::path::Path::new("/")));
        assert!(!super::is_automount_dir(&std::env::temp_dir()));
        assert!(super::is_automount_dir(std::path::Path::new("/no/such/dir")));
    }

    use super::*;

    #[test]
    fn gfm_features() {
        let h = render("# Title\n\n| a | b |\n|:--|--:|\n| 1 | 2 |\n\n- [x] done\n- [ ] todo\n\n~~old~~ text[^1]\n\n[^1]: note\n", None);
        assert!(h.contains("<h1 id=\"title\">Title</h1>"), "{h}");
        assert!(h.contains("<table>") && h.contains("<th align=\"left\">a</th>") && h.contains("<td align=\"right\">2</td>"), "{h}");
        assert!(h.contains("type=\"checkbox\"") && h.contains("checked"), "{h}");
        assert!(h.contains("<del>old</del>"), "{h}");
        assert!(h.contains("footnote"), "{h}");
    }

    #[test]
    fn mermaid_blocks() {
        let h = render("```mermaid\ngraph TD\n  A-->B & C<br>\n```\n\n```rust\nfn x() {}\n```\n", None);
        assert!(h.contains("<pre class=\"mermaid\">graph TD\n  A--&gt;B &amp; C&lt;br&gt;\n</pre>"), "{h}");
        assert!(h.contains("<code class=\"language-rust\">"), "{h}");
        assert!(is_mermaid("mermaid {theme: dark}") && is_mermaid("Mermaid") && !is_mermaid("mermaidx"));
    }

    #[test]
    fn heading_slugs_unique() {
        let h = render("## Hello, World!\n\n## Hello, World!\n\n# Custom {#mine}\n", None);
        assert!(h.contains("id=\"hello-world\"") && h.contains("id=\"hello-world-1\"") && h.contains("id=\"mine\""), "{h}");
    }

    #[test]
    fn script_and_handlers_removed() {
        let h = render(
            "<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\n<a href=\"javascript:alert(1)\">j</a> <a href=\"data:text/html,hi\">d</a>\n\n<p style=\"color:red\" onclick=\"x()\">p</p>\n\n<iframe src=\"https://e.com\"></iframe>\n",
            None,
        );
        let l = h.to_ascii_lowercase();
        assert!(!l.contains("<script") && !l.contains("onerror") && !l.contains("javascript:") && !l.contains("onclick"), "{h}");
        assert!(!l.contains("data:text") && !l.contains("style=") && !l.contains("<iframe"), "{h}");
    }

    #[test]
    fn links_and_images() {
        let dir = std::env::temp_dir().join(format!("rn-md-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("img dir")).unwrap();
        std::fs::write(dir.join("img dir/p.png"), [0x89, b'P', b'N', b'G']).unwrap();
        let h = render(
            "[other](docs/other%20file.md#sec) [web](https://example.com) [here](#top) ![p](img%20dir/p.png) ![missing](nope.png) ![remote](https://e.com/a.png)\n\n<img src=\"img dir/p.png\">",
            Some(&dir),
        );
        let expect_link = format!("{}#sec", file_url(&dir.join("docs/other file.md")));
        assert!(h.contains(&format!("href=\"{expect_link}\"")), "{h}");
        assert!(h.contains("href=\"https://example.com\"") && h.contains("href=\"#top\""), "{h}");
        assert_eq!(h.matches("src=\"data:image/png;base64,iVBORw==\"").count(), 2, "{h}");
        assert!(h.contains("src=\"https://e.com/a.png\"") && !h.contains("nope.png"), "{h}");
        assert_eq!(path_from_file_url(&expect_link), Some(dir.join("docs/other file.md")));
        let net = render("![a](/net/somehost/x.png) ![b](file://somehost/x.png) ![c](../../../../../Network/x.png)", Some(&dir));
        assert!(!net.contains("<img src") && !net.contains("somehost"), "{net}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detection_and_base64() {
        assert!(is_markdown(Some(Path::new("/a/README.MD")), None));
        assert!(is_markdown(None, Some("Markdown (preinstalled)")));
        assert!(!is_markdown(Some(Path::new("/a/x.txt")), None));
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }
}
