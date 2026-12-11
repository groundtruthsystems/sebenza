//! Step 2: XML Schema validation through the vendored, statically linked
//! libxml2 (`libxml2-sys`).
//!
//! Hardening, pinned and tested:
//! - documents are parsed with [`PARSE_OPTIONS`] only: no network, no
//!   external entities, no entity substitution, no DTD loading;
//! - each diagram parse has its own resource loader that refuses every
//!   load and counts the attempt;
//! - the schema compiler's resource loader, and the process-wide external
//!   entity loader behind it, serve only the five vendored OMG files
//!   ([`vendored_schema`]) and refuse every other URL. The global one is
//!   needed because libxml2 2.15 does not pass a schema parser's resource
//!   loader on to the temporary contexts it makes for nested imports
//!   (`xmlSchemaParseNewDoc`), so `BPMNDI.xsd`'s import of `DC.xsd` falls
//!   back to it.
//!
//! libxml2 is initialised and the schemas compiled once per process. A
//! compiled `xmlSchema` is read-only during validation, so threads share
//! it, each with its own validation context.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::sync::OnceLock;

use libxml2_sys as sys;

use super::{MAX_SCHEMA_REASONS, Rejection, SchemaIssue, SchemaNamespace};

/// The only options a diagram is parsed with (`HARDENED_PARSE_OPTIONS`).
pub const PARSE_OPTIONS: c_int = sys::HARDENED_PARSE_OPTIONS;

const ENTRY: &str = "BPMN20.xsd";
const SCHEMAS: [(&str, &[u8]); 5] = [
    (
        "BPMN20.xsd",
        include_bytes!("../../resources/bpmn/BPMN20.xsd"),
    ),
    (
        "Semantic.xsd",
        include_bytes!("../../resources/bpmn/Semantic.xsd"),
    ),
    (
        "BPMNDI.xsd",
        include_bytes!("../../resources/bpmn/BPMNDI.xsd"),
    ),
    ("DC.xsd", include_bytes!("../../resources/bpmn/DC.xsd")),
    ("DI.xsd", include_bytes!("../../resources/bpmn/DI.xsd")),
];

const NS_LAYOUT: [&str; 3] = [
    "http://www.omg.org/spec/BPMN/20100524/DI",
    "http://www.omg.org/spec/DD/20100524/DC",
    "http://www.omg.org/spec/DD/20100524/DI",
];

const XML_ERR_OK: c_int = 0;
const XML_IO_ENOENT: c_int = 1524;
const XML_IO_NETWORK_ATTEMPT: c_int = 1543;
const XML_ERR_ERROR: c_int = 2;
/// `XML_INPUT_BUF_STATIC`: the buffer outlives the parse.
const INPUT_BUF_STATIC: c_int = 1 << 1;

type ResourceLoader = Option<
    unsafe extern "C" fn(
        ctxt: *mut c_void,
        url: *const c_char,
        public_id: *const c_char,
        resource_type: c_int,
        flags: c_int,
        out: *mut sys::xmlParserInputPtr,
    ) -> c_int,
>;

// libxml2 2.14+ entry points `libxml2-sys` does not declare. The symbols
// come from the same static library.
unsafe extern "C" {
    fn xmlSchemaNewParserCtxt(url: *const c_char) -> sys::xmlSchemaParserCtxtPtr;
    fn xmlSchemaSetResourceLoader(
        ctxt: sys::xmlSchemaParserCtxtPtr,
        loader: ResourceLoader,
        data: *mut c_void,
    );
    fn xmlNewInputFromMemory(
        url: *const c_char,
        mem: *const c_void,
        size: usize,
        flags: c_int,
    ) -> sys::xmlParserInputPtr;
    fn xmlNewParserCtxt() -> sys::xmlParserCtxtPtr;
    fn xmlFreeParserCtxt(ctxt: sys::xmlParserCtxtPtr);
    fn xmlCtxtSetResourceLoader(
        ctxt: sys::xmlParserCtxtPtr,
        loader: ResourceLoader,
        data: *mut c_void,
    );
    fn xmlCtxtSetErrorHandler(
        ctxt: sys::xmlParserCtxtPtr,
        handler: sys::xmlStructuredErrorFunc,
        data: *mut c_void,
    );
    fn xmlCtxtReadMemory(
        ctxt: sys::xmlParserCtxtPtr,
        buffer: *const c_char,
        size: c_int,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> sys::xmlDocPtr;
}

/// The leading fields of libxml2's `struct _xmlError` (xmlerror.h, stable
/// across 2.x), read through the opaque pointer the callbacks receive.
#[repr(C)]
struct ErrorFields {
    domain: c_int,
    code: c_int,
    message: *const c_char,
    level: c_int,
    file: *const c_char,
    line: c_int,
    str1: *const c_char,
    str2: *const c_char,
    str3: *const c_char,
    int1: c_int,
    int2: c_int,
    ctxt: *mut c_void,
    node: *mut c_void,
}

/// The vendored schema served for `url`, or `None`. Only the five bare
/// OMG file names resolve: no scheme, no path, no case folding.
pub fn vendored_schema(url: &str) -> Option<&'static [u8]> {
    SCHEMAS
        .iter()
        .find(|(name, _)| *name == url)
        .map(|(_, bytes)| *bytes)
}

/// A schema error before it is classified against the document.
pub(super) struct RawIssue {
    line: u32,
    message: String,
}

/// What one validation found.
pub(super) struct Outcome {
    pub(super) issues: Vec<RawIssue>,
    /// External loads libxml2 attempted (and was refused).
    pub(super) fetch_attempts: usize,
}

/// The compiled BPMN 2.0 schema set.
pub(super) struct Schemas {
    schema: sys::xmlSchemaPtr,
}

// SAFETY: the compiled schema is never mutated after `xmlSchemaParse`
// returns; libxml2 documents a compiled schema as shareable between
// threads that each use their own validation context.
unsafe impl Send for Schemas {}
unsafe impl Sync for Schemas {}

impl Schemas {
    /// The process-wide compiled schemas, built on first use.
    pub(super) fn get() -> Result<&'static Schemas, &'static String> {
        static COMPILED: OnceLock<Result<Schemas, String>> = OnceLock::new();
        COMPILED.get_or_init(Schemas::compile).as_ref()
    }

    fn compile() -> Result<Schemas, String> {
        init_libxml2();
        let entry = CString::new(ENTRY).map_err(|e| e.to_string())?;
        let mut errors = Collected::default();
        // SAFETY: every pointer is checked before use and freed exactly once;
        // `errors` outlives the parser context that writes to it.
        let schema = unsafe {
            let pctxt = xmlSchemaNewParserCtxt(entry.as_ptr());
            if pctxt.is_null() {
                return Err("libxml2 could not create a schema parser".to_string());
            }
            xmlSchemaSetResourceLoader(pctxt, Some(vendored_loader), ptr::null_mut());
            sys::xmlSchemaSetParserStructuredErrors(
                pctxt,
                Some(collect_error),
                (&mut errors as *mut Collected).cast(),
            );
            let schema = sys::xmlSchemaParse(pctxt);
            sys::xmlSchemaFreeParserCtxt(pctxt);
            schema
        };
        if schema.is_null() {
            let first = errors
                .issues
                .first()
                .map(|i| i.message.as_str())
                .unwrap_or("");
            return Err(format!(
                "the vendored BPMN schemas did not compile: {first}"
            ));
        }
        Ok(Schemas { schema })
    }

    /// Parses `xml` with the pinned options and validates it.
    pub(super) fn validate(&self, xml: &str) -> Result<Outcome, Rejection> {
        let len = c_int::try_from(xml.len())
            .map_err(|_| Rejection::TooLarge("the diagram is too large".to_string()))?;
        let utf8 = c"UTF-8";
        let mut refused = 0usize;
        let mut errors = Collected::default();
        // SAFETY: `xml` and `refused`/`errors` outlive every call that sees
        // them; each libxml2 object is null-checked and freed exactly once.
        unsafe {
            let pctxt = xmlNewParserCtxt();
            if pctxt.is_null() {
                return Err(Rejection::Internal(
                    "libxml2 could not allocate".to_string(),
                ));
            }
            xmlCtxtSetResourceLoader(
                pctxt,
                Some(refusing_loader),
                (&mut refused as *mut usize).cast(),
            );
            xmlCtxtSetErrorHandler(pctxt, Some(ignore_error), ptr::null_mut());
            let doc = xmlCtxtReadMemory(
                pctxt,
                xml.as_ptr().cast(),
                len,
                ptr::null(),
                utf8.as_ptr(),
                PARSE_OPTIONS,
            );
            xmlFreeParserCtxt(pctxt);
            if doc.is_null() {
                // The pre-pass accepted it; libxml2's stricter checks did not.
                return Err(Rejection::NotXml(
                    "the diagram is not well-formed XML".to_string(),
                ));
            }
            let vctxt = sys::xmlSchemaNewValidCtxt(self.schema);
            if vctxt.is_null() {
                sys::xmlFreeDoc(doc);
                return Err(Rejection::Internal(
                    "libxml2 could not allocate".to_string(),
                ));
            }
            sys::xmlSchemaSetValidStructuredErrors(
                vctxt,
                Some(collect_error),
                (&mut errors as *mut Collected).cast(),
            );
            let rc = sys::xmlSchemaValidateDoc(vctxt, doc);
            sys::xmlSchemaFreeValidCtxt(vctxt);
            sys::xmlFreeDoc(doc);
            if rc < 0 {
                return Err(Rejection::Internal(
                    "libxml2 failed while validating".to_string(),
                ));
            }
            if rc > 0 && errors.issues.is_empty() {
                errors.issues.push(RawIssue {
                    line: 0,
                    message: "the document does not match the BPMN 2.0 schema".to_string(),
                });
            }
        }
        Ok(Outcome {
            issues: errors.issues,
            fetch_attempts: refused,
        })
    }
}

/// Initialises libxml2 once and installs the process-wide entity loader,
/// which serves only the vendored schemas.
fn init_libxml2() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        // SAFETY: both calls are made once, before any other libxml2 use.
        unsafe {
            sys::xmlInitParser();
            sys::xmlSetExternalEntityLoader(Some(vendored_entity_loader));
        }
    });
}

#[derive(Default)]
struct Collected {
    issues: Vec<RawIssue>,
}

/// Records an error-level message into the `Collected` behind `data`.
unsafe extern "C" fn collect_error(data: *mut c_void, error: *const sys::xmlError) {
    if data.is_null() || error.is_null() {
        return;
    }
    // SAFETY: `data` is the `Collected` the caller registered and keeps
    // alive; `error` points at a live `struct _xmlError` for this call.
    let (collected, fields) = unsafe {
        (
            &mut *data.cast::<Collected>(),
            &*error.cast::<ErrorFields>(),
        )
    };
    if fields.level < XML_ERR_ERROR || collected.issues.len() >= MAX_SCHEMA_REASONS {
        return;
    }
    let message = if fields.message.is_null() {
        String::new()
    } else {
        // SAFETY: libxml2 messages are NUL-terminated.
        unsafe { CStr::from_ptr(fields.message) }
            .to_string_lossy()
            .trim()
            .chars()
            .take(300)
            .collect()
    };
    collected.issues.push(RawIssue {
        line: u32::try_from(fields.line).unwrap_or(0),
        message,
    });
}

unsafe extern "C" fn ignore_error(_data: *mut c_void, _error: *const sys::xmlError) {}

/// Serves the vendored schemas to the schema compiler; refuses all else.
unsafe extern "C" fn vendored_loader(
    _ctxt: *mut c_void,
    url: *const c_char,
    _public_id: *const c_char,
    _resource_type: c_int,
    _flags: c_int,
    out: *mut sys::xmlParserInputPtr,
) -> c_int {
    if url.is_null() || out.is_null() {
        return XML_IO_ENOENT;
    }
    // SAFETY: libxml2 passes a NUL-terminated URL.
    let name = unsafe { CStr::from_ptr(url) }.to_str().unwrap_or("");
    let Some(bytes) = vendored_schema(name) else {
        return XML_IO_NETWORK_ATTEMPT;
    };
    // SAFETY: `bytes` is 'static, so the static-buffer flag is sound.
    let input =
        unsafe { xmlNewInputFromMemory(url, bytes.as_ptr().cast(), bytes.len(), INPUT_BUF_STATIC) };
    if input.is_null() {
        return XML_IO_ENOENT;
    }
    // SAFETY: `out` is non-null and libxml2 takes ownership of `input`.
    unsafe { *out = input };
    XML_ERR_OK
}

/// Refuses every load while parsing a diagram, counting into `data`.
unsafe extern "C" fn refusing_loader(
    data: *mut c_void,
    _url: *const c_char,
    _public_id: *const c_char,
    _resource_type: c_int,
    _flags: c_int,
    out: *mut sys::xmlParserInputPtr,
) -> c_int {
    if !data.is_null() {
        // SAFETY: `data` is the `usize` counter `validate` registered.
        unsafe { *data.cast::<usize>() += 1 };
    }
    if !out.is_null() {
        // SAFETY: `out` is a valid out-pointer for this call.
        unsafe { *out = ptr::null_mut() };
    }
    XML_IO_NETWORK_ATTEMPT
}

/// The process-wide fallback loader: the vendored schemas, nothing else.
unsafe extern "C" fn vendored_entity_loader(
    url: *const c_char,
    _id: *const c_char,
    _ctxt: sys::xmlParserCtxtPtr,
) -> sys::xmlParserInputPtr {
    if url.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: libxml2 passes a NUL-terminated URL.
    let name = unsafe { CStr::from_ptr(url) }.to_str().unwrap_or("");
    match vendored_schema(name) {
        // SAFETY: `bytes` is 'static, so the static-buffer flag is sound;
        // libxml2 takes ownership of the returned input.
        Some(bytes) => unsafe {
            xmlNewInputFromMemory(url, bytes.as_ptr().cast(), bytes.len(), INPUT_BUF_STATIC)
        },
        None => ptr::null_mut(),
    }
}

/// Gives a raw issue its namespace: the expanded `{uri}` libxml2 puts in
/// the message, else the element starting on that line.
pub(super) fn classify(raw: RawIssue, doc: &roxmltree::Document<'_>) -> SchemaIssue {
    let from_message = raw
        .message
        .split_once('{')
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(uri, _)| uri.to_string());
    let from_line = || {
        // One pass in document order, counting newlines as it goes.
        let text = doc.input_text();
        let (mut pos, mut row) = (0usize, 1u32);
        let mut found = None;
        for node in doc.descendants().filter(|n| n.is_element()) {
            let start = node.range().start;
            row += text[pos..start].matches('\n').count() as u32;
            pos = start;
            if row > raw.line {
                break;
            }
            if row == raw.line {
                found = node.tag_name().namespace().map(str::to_string);
            }
        }
        found
    };
    let uri = from_message.or_else(from_line).unwrap_or_default();
    let namespace = if NS_LAYOUT.contains(&uri.as_str()) {
        SchemaNamespace::Bpmndi
    } else {
        // The model namespace, a foreign extension or nothing at all: the
        // fault is in the process model, not the layout.
        SchemaNamespace::Model
    };
    SchemaIssue {
        line: raw.line,
        namespace,
        message: raw.message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vendored_schemas_compile_once() {
        let a = Schemas::get().expect("compiles");
        let b = Schemas::get().expect("compiles");
        assert!(std::ptr::eq(a, b));
    }

    #[test]
    fn the_schema_loader_serves_only_vendored_names() {
        let mut out: sys::xmlParserInputPtr = ptr::null_mut();
        let foreign = CString::new("http://www.omg.org/spec/BPMN/20100501/DC.xsd").unwrap();
        // SAFETY: valid pointers for the call.
        let rc = unsafe {
            vendored_loader(
                ptr::null_mut(),
                foreign.as_ptr(),
                ptr::null(),
                0,
                0,
                &mut out,
            )
        };
        assert_ne!(rc, XML_ERR_OK);
        assert!(out.is_null());
        // SAFETY: as above; a null URL is refused.
        let rc =
            unsafe { vendored_loader(ptr::null_mut(), ptr::null(), ptr::null(), 0, 0, &mut out) };
        assert_ne!(rc, XML_ERR_OK);
    }

    #[test]
    fn the_global_loader_serves_only_vendored_names() {
        init_libxml2();
        for foreign in [
            "file:///etc/passwd",
            "http://127.0.0.1:1/DC.xsd",
            "../DC.xsd",
        ] {
            let url = CString::new(foreign).unwrap();
            // SAFETY: valid pointers for the call.
            let input =
                unsafe { vendored_entity_loader(url.as_ptr(), ptr::null(), ptr::null_mut()) };
            assert!(input.is_null(), "{foreign}");
        }
        // SAFETY: a null URL is refused.
        assert!(
            unsafe { vendored_entity_loader(ptr::null(), ptr::null(), ptr::null_mut()) }.is_null()
        );
    }

    #[test]
    fn the_diagram_loader_refuses_and_counts() {
        let mut count = 0usize;
        let mut out: sys::xmlParserInputPtr = ptr::null_mut();
        let url = CString::new("file:///etc/passwd").unwrap();
        // SAFETY: valid pointers for the call.
        let rc = unsafe {
            refusing_loader(
                (&mut count as *mut usize).cast(),
                url.as_ptr(),
                ptr::null(),
                0,
                0,
                &mut out,
            )
        };
        assert_ne!(rc, XML_ERR_OK);
        assert!(out.is_null());
        assert_eq!(count, 1);
    }

    #[test]
    fn namespaces_come_from_the_message_or_the_line() {
        let doc = roxmltree::Document::parse(
            "<a xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'>\n<b xmlns='http://www.omg.org/spec/DD/20100524/DC'/>\n</a>",
        )
        .unwrap();
        let raw = |line, message: &str| RawIssue {
            line,
            message: message.to_string(),
        };
        let by_message = classify(
            raw(
                1,
                "Element '{http://www.omg.org/spec/BPMN/20100524/DI}BPMNShape': nope",
            ),
            &doc,
        );
        assert_eq!(by_message.namespace, SchemaNamespace::Bpmndi);
        assert_eq!(
            classify(raw(2, "no braces"), &doc).namespace,
            SchemaNamespace::Bpmndi
        );
        assert_eq!(
            classify(raw(1, "no braces"), &doc).namespace,
            SchemaNamespace::Model
        );
        assert_eq!(
            classify(raw(9, "nothing"), &doc).namespace,
            SchemaNamespace::Model
        );
    }
}
