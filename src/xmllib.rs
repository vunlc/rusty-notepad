//! Minimal bindings to libxml2, which macOS ships (`/usr/lib/libxml2.dylib`):
//! well-formedness checking, XSD / DTD / RELAX NG validation and XPath.
//!
//! Network access is never allowed: documents are parsed with
//! `XML_PARSE_NONET` and a process-wide entity loader refuses anything that
//! is not a local file (or that lives on an auto-mounted network path).
//! Entities are not substituted into the tree (`XML_PARSE_NOENT` is never
//! used).

use std::cell::RefCell;
use std::ffi::{c_char, c_double, c_int, c_long, c_void, CStr, CString};
use std::ptr;
use std::sync::Once;

#[repr(C)]
struct XmlError {
    domain: c_int,
    code: c_int,
    message: *mut c_char,
    level: c_int,
    file: *mut c_char,
    line: c_int,
    str1: *mut c_char,
    str2: *mut c_char,
    str3: *mut c_char,
    int1: c_int,
    int2: c_int,
    ctxt: *mut c_void,
    node: *mut c_void,
}

#[repr(C)]
struct XmlNodeSet {
    node_nr: c_int,
    node_max: c_int,
    node_tab: *mut *mut c_void,
}

#[repr(C)]
struct XPathObject {
    kind: c_int,
    nodesetval: *mut XmlNodeSet,
    boolval: c_int,
    floatval: c_double,
    stringval: *mut c_char,
    user: *mut c_void,
    index: c_int,
    user2: *mut c_void,
    index2: c_int,
}

type ErrorHandler = unsafe extern "C" fn(*mut c_void, *const XmlError);
type EntityLoader = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void) -> *mut c_void;

#[link(name = "xml2")]
unsafe extern "C" {
    fn xmlInitParser();
    fn xmlReadMemory(buf: *const c_char, size: c_int, url: *const c_char, encoding: *const c_char, options: c_int) -> *mut c_void;
    fn xmlFreeDoc(doc: *mut c_void);
    fn xmlSetStructuredErrorFunc(ctx: *mut c_void, handler: Option<ErrorHandler>);
    fn xmlSetExternalEntityLoader(f: Option<EntityLoader>);
    fn xmlNoNetExternalEntityLoader(url: *const c_char, id: *const c_char, ctxt: *mut c_void) -> *mut c_void;
    fn xmlGetLineNo(node: *const c_void) -> c_long;
    fn xmlGetNodePath(node: *const c_void) -> *mut c_char;
    fn xmlNodeGetContent(node: *const c_void) -> *mut c_char;
    static xmlFree: Option<unsafe extern "C" fn(*mut c_void)>;

    // XML Schema
    fn xmlSchemaNewDocParserCtxt(doc: *mut c_void) -> *mut c_void;
    fn xmlSchemaSetParserStructuredErrors(ctxt: *mut c_void, f: Option<ErrorHandler>, ctx: *mut c_void);
    fn xmlSchemaParse(ctxt: *mut c_void) -> *mut c_void;
    fn xmlSchemaFreeParserCtxt(ctxt: *mut c_void);
    fn xmlSchemaNewValidCtxt(schema: *mut c_void) -> *mut c_void;
    fn xmlSchemaSetValidStructuredErrors(ctxt: *mut c_void, f: Option<ErrorHandler>, ctx: *mut c_void);
    fn xmlSchemaValidateDoc(ctxt: *mut c_void, doc: *mut c_void) -> c_int;
    fn xmlSchemaFreeValidCtxt(ctxt: *mut c_void);
    fn xmlSchemaFree(schema: *mut c_void);

    // RELAX NG
    fn xmlRelaxNGNewDocParserCtxt(doc: *mut c_void) -> *mut c_void;
    fn xmlRelaxNGSetParserStructuredErrors(ctxt: *mut c_void, f: Option<ErrorHandler>, ctx: *mut c_void);
    fn xmlRelaxNGParse(ctxt: *mut c_void) -> *mut c_void;
    fn xmlRelaxNGFreeParserCtxt(ctxt: *mut c_void);
    fn xmlRelaxNGNewValidCtxt(schema: *mut c_void) -> *mut c_void;
    fn xmlRelaxNGSetValidStructuredErrors(ctxt: *mut c_void, f: Option<ErrorHandler>, ctx: *mut c_void);
    fn xmlRelaxNGValidateDoc(ctxt: *mut c_void, doc: *mut c_void) -> c_int;
    fn xmlRelaxNGFreeValidCtxt(ctxt: *mut c_void);
    fn xmlRelaxNGFree(schema: *mut c_void);

    // DTD
    fn xmlParserInputBufferCreateMem(mem: *const c_char, size: c_int, enc: c_int) -> *mut c_void;
    fn xmlIOParseDTD(sax: *mut c_void, input: *mut c_void, enc: c_int) -> *mut c_void;
    fn xmlNewValidCtxt() -> *mut c_void;
    fn xmlFreeValidCtxt(ctxt: *mut c_void);
    fn xmlValidateDtd(ctxt: *mut c_void, doc: *mut c_void, dtd: *mut c_void) -> c_int;
    fn xmlValidateDocument(ctxt: *mut c_void, doc: *mut c_void) -> c_int;
    fn xmlFreeDtd(dtd: *mut c_void);

    // XPath
    fn xmlXPathNewContext(doc: *mut c_void) -> *mut c_void;
    fn xmlXPathFreeContext(ctxt: *mut c_void);
    fn xmlXPathRegisterNs(ctxt: *mut c_void, prefix: *const c_char, uri: *const c_char) -> c_int;
    fn xmlXPathEvalExpression(expr: *const c_char, ctxt: *mut c_void) -> *mut XPathObject;
    fn xmlXPathFreeObject(obj: *mut XPathObject);
    fn xmlXPathCastToString(obj: *mut XPathObject) -> *mut c_char;
}

const XML_PARSE_DTDLOAD: c_int = 1 << 2;
const XML_PARSE_DTDATTR: c_int = 1 << 3;
const XML_PARSE_NONET: c_int = 1 << 11;
const XML_PARSE_BIG_LINES: c_int = 1 << 22;

/// A message from libxml2. `line` is 1-based (0 = unknown).
#[derive(Debug, Clone, PartialEq)]
pub struct XmlProblem {
    pub line: usize,
    pub col: usize,
    pub message: String,
    pub warning: bool,
}

thread_local! {
    static PROBLEMS: RefCell<Vec<XmlProblem>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn on_error(_ctx: *mut c_void, e: *const XmlError) {
    if e.is_null() {
        return;
    }
    let e = unsafe { &*e };
    let message = if e.message.is_null() { "unknown error".to_string() } else { unsafe { CStr::from_ptr(e.message) }.to_string_lossy().trim().to_string() };
    let mut line = e.line.max(0) as usize;
    if line == 0 && !e.node.is_null() {
        line = unsafe { xmlGetLineNo(e.node) }.max(0) as usize;
    }
    let p = XmlProblem { line, col: e.int2.max(0) as usize, message, warning: e.level == 1 };
    PROBLEMS.with(|v| {
        let mut v = v.borrow_mut();
        if v.len() < 1000 && !v.contains(&p) {
            v.push(p);
        }
    });
}

/// Local files only: no URLs, no auto-mounted network locations.
unsafe extern "C" fn local_loader(url: *const c_char, id: *const c_char, ctxt: *mut c_void) -> *mut c_void {
    if !url.is_null() {
        let u = unsafe { CStr::from_ptr(url) }.to_string_lossy().to_string();
        let lower = u.to_ascii_lowercase();
        let path = if lower.starts_with("file://") {
            crate::markdown::path_from_file_url(&u)
        } else if lower.contains("://") {
            None
        } else {
            Some(std::path::PathBuf::from(&u))
        };
        match path {
            Some(p) if crate::markdown::safe_local_path(&p).is_some() => {}
            _ => {
                PROBLEMS.with(|v| {
                    v.borrow_mut().push(XmlProblem { line: 0, col: 0, message: format!("not loaded (only local files are read): {u}"), warning: true })
                });
                return ptr::null_mut();
            }
        }
    }
    unsafe { xmlNoNetExternalEntityLoader(url, id, ctxt) }
}

fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| unsafe {
        xmlInitParser();
        xmlSetExternalEntityLoader(Some(local_loader));
    });
}

/// Run `f` collecting libxml2's messages.
fn collect<R>(f: impl FnOnce() -> R) -> (R, Vec<XmlProblem>) {
    init();
    PROBLEMS.with(|v| v.borrow_mut().clear());
    unsafe { xmlSetStructuredErrorFunc(ptr::null_mut(), Some(on_error)) };
    let r = f();
    unsafe { xmlSetStructuredErrorFunc(ptr::null_mut(), None) };
    (r, PROBLEMS.with(|v| std::mem::take(&mut *v.borrow_mut())))
}

unsafe fn take_string(p: *mut c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    if let Some(free) = unsafe { xmlFree } {
        unsafe { free(p as *mut c_void) };
    }
    s
}

/// A parsed document.
pub struct Doc(*mut c_void);

impl Drop for Doc {
    fn drop(&mut self) {
        unsafe { xmlFreeDoc(self.0) };
    }
}

fn read(text: &str, base: Option<&str>, load_dtd: bool) -> Option<Doc> {
    let size = c_int::try_from(text.len()).ok()?;
    let url = base.and_then(|b| CString::new(b).ok());
    let mut opts = XML_PARSE_NONET | XML_PARSE_BIG_LINES;
    if load_dtd {
        opts |= XML_PARSE_DTDLOAD | XML_PARSE_DTDATTR;
    }
    let d = unsafe { xmlReadMemory(text.as_ptr() as *const c_char, size, url.as_ref().map_or(ptr::null(), |u| u.as_ptr()), c"UTF-8".as_ptr(), opts) };
    (!d.is_null()).then_some(Doc(d))
}

/// Parse `text` (`base` = its file path, for relative references). On
/// failure returns the problems found.
pub fn parse(text: &str, base: Option<&str>, load_dtd: bool) -> Result<(Doc, Vec<XmlProblem>), Vec<XmlProblem>> {
    let (doc, problems) = collect(|| read(text, base, load_dtd));
    let errors = problems.iter().any(|p| !p.warning);
    match doc {
        Some(d) if !errors => Ok((d, problems)),
        _ => Err(if problems.is_empty() { vec![XmlProblem { line: 1, col: 1, message: "the text is not well-formed XML".into(), warning: false }] } else { problems }),
    }
}

/// Well-formedness problems (empty = OK; warnings are dropped).
pub fn check(text: &str) -> Vec<XmlProblem> {
    match parse(text, None, false) {
        Ok(_) => vec![],
        Err(p) => p.into_iter().filter(|p| !p.warning).collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SchemaKind {
    Xsd,
    Dtd,
    RelaxNg,
}

/// The outcome of validation: Err(problems) when the schema itself could
/// not be used, Ok(problems) for the document's problems (empty = valid).
pub type Validation = Result<Vec<XmlProblem>, Vec<XmlProblem>>;

fn schema_failure(mut p: Vec<XmlProblem>, what: &str) -> Validation {
    if p.is_empty() {
        p.push(XmlProblem { line: 0, col: 0, message: format!("the {what} could not be read"), warning: false });
    }
    Err(p)
}

/// Validate `doc` against a schema given as text (`schema_base` = its path,
/// so includes and imports resolve).
pub fn validate(doc: &Doc, kind: SchemaKind, schema: &str, schema_base: Option<&str>) -> Validation {
    match kind {
        SchemaKind::Xsd => {
            let (sdoc, sp) = collect(|| read(schema, schema_base, false));
            let Some(sdoc) = sdoc else { return schema_failure(sp, "XML Schema") };
            let (compiled, sp) = collect(|| unsafe {
                let pc = xmlSchemaNewDocParserCtxt(sdoc.0);
                if pc.is_null() {
                    return ptr::null_mut();
                }
                xmlSchemaSetParserStructuredErrors(pc, Some(on_error), ptr::null_mut());
                let s = xmlSchemaParse(pc);
                xmlSchemaFreeParserCtxt(pc);
                s
            });
            if compiled.is_null() {
                return schema_failure(sp, "XML Schema");
            }
            let (_, problems) = collect(|| unsafe {
                let vc = xmlSchemaNewValidCtxt(compiled);
                xmlSchemaSetValidStructuredErrors(vc, Some(on_error), ptr::null_mut());
                let r = xmlSchemaValidateDoc(vc, doc.0);
                xmlSchemaFreeValidCtxt(vc);
                r
            });
            unsafe { xmlSchemaFree(compiled) };
            drop(sdoc);
            Ok(problems)
        }
        SchemaKind::RelaxNg => {
            let (sdoc, sp) = collect(|| read(schema, schema_base, false));
            let Some(sdoc) = sdoc else { return schema_failure(sp, "RELAX NG schema") };
            let (compiled, sp) = collect(|| unsafe {
                let pc = xmlRelaxNGNewDocParserCtxt(sdoc.0);
                if pc.is_null() {
                    return ptr::null_mut();
                }
                xmlRelaxNGSetParserStructuredErrors(pc, Some(on_error), ptr::null_mut());
                let s = xmlRelaxNGParse(pc);
                xmlRelaxNGFreeParserCtxt(pc);
                s
            });
            if compiled.is_null() {
                return schema_failure(sp, "RELAX NG schema");
            }
            let (_, problems) = collect(|| unsafe {
                let vc = xmlRelaxNGNewValidCtxt(compiled);
                xmlRelaxNGSetValidStructuredErrors(vc, Some(on_error), ptr::null_mut());
                let r = xmlRelaxNGValidateDoc(vc, doc.0);
                xmlRelaxNGFreeValidCtxt(vc);
                r
            });
            unsafe { xmlRelaxNGFree(compiled) };
            Ok(problems)
        }
        SchemaKind::Dtd => {
            let Ok(size) = c_int::try_from(schema.len()) else { return schema_failure(vec![], "DTD") };
            let (dtd, sp) = collect(|| unsafe {
                let input = xmlParserInputBufferCreateMem(schema.as_ptr() as *const c_char, size, 0);
                if input.is_null() {
                    return ptr::null_mut();
                }
                xmlIOParseDTD(ptr::null_mut(), input, 0)
            });
            if dtd.is_null() {
                return schema_failure(sp, "DTD");
            }
            let (_, problems) = collect(|| unsafe {
                let vc = xmlNewValidCtxt();
                let r = xmlValidateDtd(vc, doc.0, dtd);
                xmlFreeValidCtxt(vc);
                r
            });
            unsafe { xmlFreeDtd(dtd) };
            Ok(problems)
        }
    }
}

/// Validate against the DTD the document declares (DOCTYPE).
pub fn validate_declared_dtd(text: &str, base: Option<&str>) -> Validation {
    let (doc, mut parse_problems) = match parse(text, base, true) {
        Ok(x) => x,
        Err(p) => return Ok(p),
    };
    let (_, problems) = collect(|| unsafe {
        let vc = xmlNewValidCtxt();
        let r = xmlValidateDocument(vc, doc.0);
        xmlFreeValidCtxt(vc);
        r
    });
    parse_problems.retain(|p| p.message.contains("not loaded"));
    parse_problems.extend(problems);
    Ok(parse_problems)
}

/// One node selected by an XPath expression.
#[derive(Debug, Clone, PartialEq)]
pub struct XNode {
    pub line: usize,
    pub path: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum XPathResult {
    Nodes(Vec<XNode>),
    /// A boolean, number or string result.
    Value(String),
}

/// Evaluate `expr`, with `namespaces` as (prefix, uri) bindings.
pub fn xpath(doc: &Doc, expr: &str, namespaces: &[(String, String)]) -> Result<XPathResult, Vec<XmlProblem>> {
    let Ok(cexpr) = CString::new(expr) else {
        return Err(vec![XmlProblem { line: 0, col: 0, message: "the expression contains a NUL character".into(), warning: false }]);
    };
    let (r, problems) = collect(|| unsafe {
        let ctx = xmlXPathNewContext(doc.0);
        if ctx.is_null() {
            return None;
        }
        for (p, u) in namespaces {
            if let (Ok(p), Ok(u)) = (CString::new(p.as_str()), CString::new(u.as_str())) {
                xmlXPathRegisterNs(ctx, p.as_ptr(), u.as_ptr());
            }
        }
        let obj = xmlXPathEvalExpression(cexpr.as_ptr(), ctx);
        let out = if obj.is_null() {
            None
        } else if (*obj).kind == 1 {
            let mut nodes = Vec::new();
            let set = (*obj).nodesetval;
            if !set.is_null() {
                for i in 0..(*set).node_nr.max(0) as usize {
                    let n = *(*set).node_tab.add(i);
                    let mut value = take_string(xmlNodeGetContent(n));
                    if value.chars().count() > 300 {
                        value = value.chars().take(300).collect::<String>() + "…";
                    }
                    nodes.push(XNode { line: xmlGetLineNo(n).max(0) as usize, path: take_string(xmlGetNodePath(n)), value });
                }
            }
            Some(XPathResult::Nodes(nodes))
        } else {
            Some(XPathResult::Value(take_string(xmlXPathCastToString(obj))))
        };
        if !obj.is_null() {
            xmlXPathFreeObject(obj);
        }
        xmlXPathFreeContext(ctx);
        out
    });
    match r {
        Some(r) => Ok(r),
        None if problems.is_empty() => Err(vec![XmlProblem { line: 0, col: 0, message: "invalid XPath expression".into(), warning: false }]),
        None => Err(problems),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_formedness() {
        assert!(check("<a><b/></a>").is_empty());
        let p = check("<a>\n  <b>\n</a>");
        assert!(!p.is_empty() && p[0].line >= 2, "{p:?}");
        assert!(!check("").is_empty());
    }

    #[test]
    fn xsd_validation() {
        let xsd = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="order"><xs:complexType><xs:sequence>
    <xs:element name="qty" type="xs:positiveInteger"/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#;
        let (ok, _) = parse("<order><qty>3</qty></order>", None, false).unwrap();
        assert_eq!(validate(&ok, SchemaKind::Xsd, xsd, None), Ok(vec![]));
        let (bad, _) = parse("<order>\n<qty>zero</qty>\n</order>", None, false).unwrap();
        let p = validate(&bad, SchemaKind::Xsd, xsd, None).unwrap();
        assert_eq!(p.len(), 1, "{p:?}");
        assert_eq!(p[0].line, 2);
        assert!(p[0].message.contains("qty"), "{p:?}");
        assert!(validate(&ok, SchemaKind::Xsd, "<notaschema/>", None).is_err());
    }

    #[test]
    fn dtd_and_relaxng() {
        let (doc, _) = parse("<a><b/><c/></a>", None, false).unwrap();
        let dtd = "<!ELEMENT a (b)>\n<!ELEMENT b EMPTY>\n";
        let p = validate(&doc, SchemaKind::Dtd, dtd, None).unwrap();
        assert!(!p.is_empty(), "c is not allowed");
        let rng = r#"<element name="a" xmlns="http://relaxng.org/ns/structure/1.0"><oneOrMore><element name="b"><empty/></element></oneOrMore></element>"#;
        let p = validate(&doc, SchemaKind::RelaxNg, rng, None).unwrap();
        assert!(!p.is_empty());
        let (good, _) = parse("<a><b/><b/></a>", None, false).unwrap();
        assert_eq!(validate(&good, SchemaKind::RelaxNg, rng, None), Ok(vec![]));
        let declared = "<!DOCTYPE a [<!ELEMENT a (b)><!ELEMENT b EMPTY>]>\n<a><b/><b/></a>";
        assert!(!validate_declared_dtd(declared, None).unwrap().is_empty());
    }

    #[test]
    fn no_network_entities() {
        let xml = "<!DOCTYPE a SYSTEM \"http://example.com/x.dtd\">\n<a/>";
        let p = validate_declared_dtd(xml, None).unwrap();
        assert!(p.iter().any(|p| p.message.contains("example.com")), "{p:?}");
    }

    #[test]
    fn xpath_queries() {
        let (doc, _) = parse("<r xmlns:x=\"urn:x\">\n<i n=\"1\">a</i>\n<i n=\"2\">b</i>\n<x:j>c</x:j>\n</r>", None, false).unwrap();
        match xpath(&doc, "//i[@n='2']", &[]).unwrap() {
            XPathResult::Nodes(n) => assert_eq!(n, vec![XNode { line: 3, path: "/r/i[2]".into(), value: "b".into() }]),
            o => panic!("{o:?}"),
        }
        assert_eq!(xpath(&doc, "count(//i)", &[]).unwrap(), XPathResult::Value("2".into()));
        let ns = vec![("x".to_string(), "urn:x".to_string())];
        assert!(matches!(xpath(&doc, "//x:j", &ns).unwrap(), XPathResult::Nodes(n) if n.len() == 1));
        assert!(xpath(&doc, "//i[", &[]).is_err());
    }
}
