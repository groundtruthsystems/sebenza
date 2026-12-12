//! Link spike smoke tests (TS-43): the vendored, statically linked libxml2 is
//! reachable through FFI, and the hardened options pinned by the design hold.
//!
//! libxml2's entity loader is process-global, so every test that installs one
//! takes `LOADER_LOCK` first.

use std::ffi::{CStr, CString, c_char, c_int};
use std::io::ErrorKind;
use std::net::TcpListener;
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use libxml2_sys as sys;

static LOADER_LOCK: Mutex<()> = Mutex::new(());
static LOADER_CALLS: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn refusing_loader(
    _url: *const c_char,
    _id: *const c_char,
    _ctxt: sys::xmlParserCtxtPtr,
) -> sys::xmlParserInputPtr {
    LOADER_CALLS.fetch_add(1, Ordering::SeqCst);
    ptr::null_mut()
}

unsafe extern "C" fn silent_errors(_ctx: *mut std::ffi::c_void, _err: *const sys::xmlError) {}

fn init() {
    // SAFETY: xmlInitParser is idempotent and thread-safe since libxml2 2.9.
    unsafe { sys::xmlInitParser() };
}

fn parse(xml: &str) -> sys::xmlDocPtr {
    let buf = CString::new(xml).expect("no interior NUL");
    // SAFETY: buf outlives the call; libxml2 copies what it keeps.
    unsafe {
        sys::xmlReadMemory(
            buf.as_ptr(),
            xml.len() as c_int,
            ptr::null(),
            ptr::null(),
            sys::HARDENED_PARSE_OPTIONS,
        )
    }
}

fn with_refusing_loader<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let _guard = LOADER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    init();
    LOADER_CALLS.store(0, Ordering::SeqCst);
    // SAFETY: the loader is a plain function with the expected signature.
    let previous = unsafe { sys::xmlSetExternalEntityLoader(Some(refusing_loader)) };
    let out = f();
    unsafe { sys::xmlSetExternalEntityLoader(previous) };
    (out, LOADER_CALLS.load(Ordering::SeqCst))
}

/// Compiles `xsd` and validates `xml` against it; `None` if the schema fails to compile.
fn validate(xsd: &str, xml: &str) -> Option<c_int> {
    let xsd_buf = CString::new(xsd).expect("no interior NUL");
    // SAFETY: every pointer is checked before use and freed exactly once.
    unsafe {
        let pctxt = sys::xmlSchemaNewMemParserCtxt(xsd_buf.as_ptr(), xsd.len() as c_int);
        assert!(!pctxt.is_null());
        sys::xmlSchemaSetParserStructuredErrors(pctxt, Some(silent_errors), ptr::null_mut());
        let schema = sys::xmlSchemaParse(pctxt);
        sys::xmlSchemaFreeParserCtxt(pctxt);
        if schema.is_null() {
            return None;
        }
        let vctxt = sys::xmlSchemaNewValidCtxt(schema);
        assert!(!vctxt.is_null());
        sys::xmlSchemaSetValidStructuredErrors(vctxt, Some(silent_errors), ptr::null_mut());
        let doc = parse(xml);
        assert!(!doc.is_null(), "instance document must parse");
        let rc = sys::xmlSchemaValidateDoc(vctxt, doc);
        sys::xmlFreeDoc(doc);
        sys::xmlSchemaFreeValidCtxt(vctxt);
        sys::xmlSchemaFree(schema);
        Some(rc)
    }
}

#[test]
fn links_the_pinned_vendored_version() {
    init();
    // SAFETY: xmlParserVersion is a static NUL-terminated string.
    let version = unsafe { CStr::from_ptr(sys::xmlParserVersion) };
    assert_eq!(version.to_str().unwrap(), sys::VENDORED_VERSION);
    assert_eq!(sys::VENDORED_VERSION, "21504");
}

#[test]
fn hardened_options_are_pinned() {
    let o = sys::HARDENED_PARSE_OPTIONS;
    for required in [sys::XML_PARSE_NONET, sys::XML_PARSE_NO_XXE] {
        assert_ne!(o & required, 0, "missing required option {required:#x}");
    }
    for forbidden in [
        sys::XML_PARSE_NOENT,
        sys::XML_PARSE_DTDLOAD,
        sys::XML_PARSE_DTDATTR,
        sys::XML_PARSE_DTDVALID,
        sys::XML_PARSE_XINCLUDE,
        sys::XML_PARSE_HUGE,
    ] {
        assert_eq!(o & forbidden, 0, "forbidden option {forbidden:#x} is set");
    }
}

#[test]
fn parses_a_well_formed_document() {
    init();
    let doc = parse("<a xmlns='urn:t'><b/></a>");
    assert!(!doc.is_null());
    unsafe { sys::xmlFreeDoc(doc) };
}

#[test]
fn rejects_malformed_xml() {
    init();
    assert!(parse("<a><b></a>").is_null());
}

#[test]
fn never_loads_an_external_entity() {
    let dir = std::env::temp_dir().join(format!("libxml2-sys-xxe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, "XXE-SENTINEL").unwrap();
    let xml = format!(
        "<!DOCTYPE a [<!ENTITY x SYSTEM \"file://{}\">]><a>&x;</a>",
        secret.display()
    );
    let (doc, calls) = with_refusing_loader(|| parse(&xml));
    if !doc.is_null() {
        // SAFETY: doc is a valid document; the returned buffer is freed with xmlFree.
        let text = unsafe {
            let root = sys::xmlDocGetRootElement(doc);
            let content = sys::xmlNodeGetContent(root);
            let s = if content.is_null() {
                String::new()
            } else {
                CStr::from_ptr(content as *const c_char)
                    .to_string_lossy()
                    .into_owned()
            };
            sys::xmlFree.expect("xmlFree is set")(content.cast());
            sys::xmlFreeDoc(doc);
            s
        };
        assert!(
            !text.contains("XXE-SENTINEL"),
            "external entity was expanded"
        );
    }
    assert_eq!(
        calls, 0,
        "the entity loader must not be asked for an external entity"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn does_not_expand_internal_entities() {
    init();
    let xml = "<!DOCTYPE a [<!ENTITY e \"EXPANDED\">]><a>&e;</a>";
    let doc = parse(xml);
    if doc.is_null() {
        return;
    }
    // SAFETY: as above.
    unsafe {
        let root = sys::xmlDocGetRootElement(doc);
        let child = (*root).children;
        assert!(!child.is_null());
        assert_eq!(
            (*child).type_,
            sys::XML_ENTITY_REF_NODE,
            "entity reference must stay unexpanded"
        );
        sys::xmlFreeDoc(doc);
    }
}

#[test]
fn validates_against_an_in_memory_schema() {
    let xsd = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t" xmlns="urn:t" elementFormDefault="qualified">
  <xs:element name="a"><xs:complexType><xs:sequence><xs:element name="b" minOccurs="1"/></xs:sequence></xs:complexType></xs:element>
</xs:schema>"#;
    let ((good, bad), _) = with_refusing_loader(|| {
        (
            validate(xsd, "<a xmlns='urn:t'><b/></a>"),
            validate(xsd, "<a xmlns='urn:t'><c/></a>"),
        )
    });
    assert_eq!(good, Some(0));
    assert!(bad.unwrap() > 0);
}

#[test]
fn schema_import_makes_no_network_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let xsd = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:t">
  <xs:import namespace="urn:other" schemaLocation="http://127.0.0.1:{port}/other.xsd"/>
  <xs:element name="a"/>
</xs:schema>"#
    );
    let _ = with_refusing_loader(|| validate(&xsd, "<a xmlns='urn:t'/>"));
    match listener.accept() {
        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
        Ok(_) => panic!("libxml2 opened a network connection"),
        Err(e) => panic!("unexpected accept error: {e}"),
    }
}
