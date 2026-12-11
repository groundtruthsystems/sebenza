//! Raw FFI bindings to the vendored libxml2 (see `vendor/libxml2/VENDORED.md`).
//!
//! Only the surface the BPMN validator needs is declared: parsing from memory
//! with pinned options, the external entity loader, and XML Schema validation.
//! Callers must parse with [`HARDENED_PARSE_OPTIONS`] and install an entity
//! loader that refuses everything; the safe wrapper lives in `common`.

#![allow(non_camel_case_types, non_upper_case_globals)]

use std::ffi::{c_char, c_int, c_void};

/// `LIBXML_VERSION` of the vendored source, as `xmlParserVersion` reports it.
pub const VENDORED_VERSION: &str = "21504";

/// `xmlParserOption` bits (libxml/parser.h).
pub const XML_PARSE_RECOVER: c_int = 1 << 0;
pub const XML_PARSE_NOENT: c_int = 1 << 1;
pub const XML_PARSE_DTDLOAD: c_int = 1 << 2;
pub const XML_PARSE_DTDATTR: c_int = 1 << 3;
pub const XML_PARSE_DTDVALID: c_int = 1 << 4;
pub const XML_PARSE_NOERROR: c_int = 1 << 5;
pub const XML_PARSE_NOWARNING: c_int = 1 << 6;
pub const XML_PARSE_XINCLUDE: c_int = 1 << 10;
pub const XML_PARSE_NONET: c_int = 1 << 11;
pub const XML_PARSE_HUGE: c_int = 1 << 19;
pub const XML_PARSE_NO_XXE: c_int = 1 << 23;

/// The only parse options the daemon may use: no network, no external
/// entities, no error output to stderr. Entity substitution, DTD loading,
/// XInclude and the "huge" limits stay off.
pub const HARDENED_PARSE_OPTIONS: c_int =
    XML_PARSE_NONET | XML_PARSE_NO_XXE | XML_PARSE_NOERROR | XML_PARSE_NOWARNING;

/// `xmlElementType` value for an unexpanded entity reference.
pub const XML_ENTITY_REF_NODE: c_int = 5;

#[repr(C)]
pub struct xmlDoc {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct xmlParserCtxt {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct xmlParserInput {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct xmlError {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct xmlSchema {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct xmlSchemaParserCtxt {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct xmlSchemaValidCtxt {
    _opaque: [u8; 0],
}

/// Leading fields of `struct _xmlNode`; only ever used behind a pointer.
#[repr(C)]
pub struct xmlNode {
    pub _private: *mut c_void,
    pub type_: c_int,
    pub name: *const u8,
    pub children: *mut xmlNode,
}

pub type xmlDocPtr = *mut xmlDoc;
pub type xmlNodePtr = *mut xmlNode;
pub type xmlParserCtxtPtr = *mut xmlParserCtxt;
pub type xmlParserInputPtr = *mut xmlParserInput;
pub type xmlSchemaPtr = *mut xmlSchema;
pub type xmlSchemaParserCtxtPtr = *mut xmlSchemaParserCtxt;
pub type xmlSchemaValidCtxtPtr = *mut xmlSchemaValidCtxt;

pub type xmlExternalEntityLoader = Option<
    unsafe extern "C" fn(
        url: *const c_char,
        public_id: *const c_char,
        context: xmlParserCtxtPtr,
    ) -> xmlParserInputPtr,
>;
pub type xmlStructuredErrorFunc =
    Option<unsafe extern "C" fn(user_data: *mut c_void, error: *const xmlError)>;
pub type xmlFreeFunc = Option<unsafe extern "C" fn(mem: *mut c_void)>;

unsafe extern "C" {
    pub static xmlParserVersion: *const c_char;
    pub static xmlFree: xmlFreeFunc;

    pub fn xmlInitParser();
    pub fn xmlReadMemory(
        buffer: *const c_char,
        size: c_int,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> xmlDocPtr;
    pub fn xmlFreeDoc(doc: xmlDocPtr);
    pub fn xmlDocGetRootElement(doc: xmlDocPtr) -> xmlNodePtr;
    pub fn xmlNodeGetContent(node: xmlNodePtr) -> *mut u8;
    pub fn xmlSetExternalEntityLoader(f: xmlExternalEntityLoader) -> xmlExternalEntityLoader;

    pub fn xmlSchemaNewMemParserCtxt(buffer: *const c_char, size: c_int) -> xmlSchemaParserCtxtPtr;
    pub fn xmlSchemaSetParserStructuredErrors(
        ctxt: xmlSchemaParserCtxtPtr,
        serror: xmlStructuredErrorFunc,
        ctx: *mut c_void,
    );
    pub fn xmlSchemaParse(ctxt: xmlSchemaParserCtxtPtr) -> xmlSchemaPtr;
    pub fn xmlSchemaFreeParserCtxt(ctxt: xmlSchemaParserCtxtPtr);
    pub fn xmlSchemaFree(schema: xmlSchemaPtr);
    pub fn xmlSchemaNewValidCtxt(schema: xmlSchemaPtr) -> xmlSchemaValidCtxtPtr;
    pub fn xmlSchemaSetValidStructuredErrors(
        ctxt: xmlSchemaValidCtxtPtr,
        serror: xmlStructuredErrorFunc,
        ctx: *mut c_void,
    );
    pub fn xmlSchemaValidateDoc(ctxt: xmlSchemaValidCtxtPtr, doc: xmlDocPtr) -> c_int;
    pub fn xmlSchemaFreeValidCtxt(ctxt: xmlSchemaValidCtxtPtr);
}
