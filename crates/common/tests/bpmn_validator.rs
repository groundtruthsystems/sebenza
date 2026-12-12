//! Black-box tests for the diagram validation pipeline, steps 0–3
//! (track `bpmn_diagram_notes_20261210`: TS-01..TS-11, TS-21a, TS-22, TS-36).
//!
//! Fixtures are synthetic. PHI and secret probes are generated at run time
//! from fake shapes, never stored.

use std::io::ErrorKind;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use common::bpmn::{
    BpmnValidator, MAX_CONCURRENT_VALIDATIONS, MAX_DEPTH, MAX_DIAGRAM_BYTES, MAX_ELEMENTS,
    PARSE_OPTIONS, Rejection, ScanMode, SchemaNamespace, vendored_schema,
};
use common::services::content_scan::ScanCategory;

const MINIMAL: &str = include_str!("fixtures/bpmn/minimal.bpmn");
const FR02: &str = include_str!("fixtures/bpmn/fr02_complete.bpmn");
// The editor's golden diagram (TS-49) is read from the frontend tree so the
// Rust and frontend tests share one file and cannot drift apart.
const FR02_EDITOR: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../frontend/src/lib/diagram/bpmn/fixtures/fr02_editor.bpmn"
));

fn validator() -> BpmnValidator {
    BpmnValidator::new().expect("schemas compile")
}

fn code(r: Result<common::bpmn::Validated, Rejection>) -> &'static str {
    match r {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}

/// `xml` with `extra` inserted just before the closing `</bpmn:process>`.
fn in_process(xml: &str, extra: &str) -> String {
    xml.replacen("</bpmn:process>", &format!("{extra}</bpmn:process>"), 1)
}

/// `xml` with `extra` inserted just before the closing `</bpmndi:BPMNPlane>`.
fn in_plane(xml: &str, extra: &str) -> String {
    xml.replacen(
        "</bpmndi:BPMNPlane>",
        &format!("{extra}</bpmndi:BPMNPlane>"),
        1,
    )
}

/// `xml` with the element that starts with `start` (up to and including
/// `end`) removed.
fn without(xml: &str, start: &str, end: &str) -> String {
    let at = xml
        .find(start)
        .unwrap_or_else(|| panic!("{start} not in fixture"));
    let stop = at + xml[at..].find(end).expect("end marker") + end.len();
    format!("{}{}", &xml[..at], &xml[stop..])
}

/// A valid diagram padded with a documentation element to exactly `n`
/// bytes, using `filler` (which must not need XML escaping beyond itself).
fn padded_to(n: usize, filler: &str) -> String {
    let open = "<bpmn:documentation>";
    let close = "</bpmn:documentation>";
    let base = MINIMAL.replacen(
        "<bpmn:startEvent id=\"Start_1\" name=\"Request received\">",
        &format!("<bpmn:startEvent id=\"Start_1\" name=\"Request received\">{open}{close}"),
        1,
    );
    assert!(base.len() < n);
    let mut fill = String::new();
    while base.len() + fill.len() + filler.len() <= n {
        fill.push_str(filler);
    }
    while base.len() + fill.len() < n {
        fill.push('x');
    }
    let out = base.replacen(
        &format!("{open}{close}"),
        &format!("{open}{fill}{close}"),
        1,
    );
    assert_eq!(out.len(), n);
    out
}

/// A synthetic SSN-shaped probe, built at run time.
fn fake_ssn() -> String {
    format!("{}-{}-{}", "000", "00", "0000")
}

/// A synthetic GitHub-style token probe, built at run time.
fn fake_token() -> String {
    format!("ghp_{}", "TEST".repeat(10))
}

/// A listener that records whether anything connected to it.
fn sentinel() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

fn assert_no_connection(listener: &TcpListener) {
    match listener.accept() {
        Err(e) if e.kind() == ErrorKind::WouldBlock => {}
        Ok(_) => panic!("the validator opened a network connection"),
        Err(e) => panic!("unexpected accept error: {e}"),
    }
}

// TS-01 / TS-49: the minimal, the FR-02-complete and the editor's golden
// diagrams validate, and a stored (normalised) body re-validates.
#[test]
fn ts01_valid_diagrams_pass_and_revalidate() {
    let v = validator();
    for (name, xml) in [
        ("minimal", MINIMAL),
        ("fr02", FR02),
        ("fr02_editor", FR02_EDITOR),
    ] {
        let ok = v
            .validate(xml, ScanMode::Refuse)
            .unwrap_or_else(|e| panic!("{name}: {} {:?}", e.code(), e.reasons()));
        assert_eq!(ok.xml, xml, "{name}: an LF body is unchanged");
        assert!(ok.findings.is_empty());
        assert!(v.validate(&ok.xml, ScanMode::Refuse).is_ok(), "{name}");
    }
}

// TS-02 / TS-21a: one byte over the cap is too_large before any XML code
// runs; exactly the cap is accepted, with escaping-heavy and multibyte text.
#[test]
fn ts02_ts21a_size_cap_is_checked_before_parsing() {
    let v = validator();
    let at_cap = padded_to(MAX_DIAGRAM_BYTES, "&quot;\\");
    assert_eq!(code(v.validate(&at_cap, ScanMode::Refuse)), "ok");
    let multibyte = padded_to(MAX_DIAGRAM_BYTES, "é€😀");
    assert!(multibyte.chars().count() < MAX_DIAGRAM_BYTES);
    assert_eq!(code(v.validate(&multibyte, ScanMode::Refuse)), "ok");

    let before = v.stats();
    let over = padded_to(MAX_DIAGRAM_BYTES + 1, "x");
    let err = v.validate(&over, ScanMode::Refuse).unwrap_err();
    assert_eq!(err.code(), "too_large");
    let after = v.stats();
    assert_eq!(after.prepass_runs, before.prepass_runs, "parser never ran");
    assert_eq!(after.libxml2_runs, before.libxml2_runs);
}

// TS-03: DOCTYPE, ENTITY, external DTD, XInclude and BOM-prefixed variants
// are dtd_forbidden; nothing is fetched and libxml2 never runs.
#[test]
fn ts03_dtd_entity_and_external_references_are_forbidden() {
    let v = validator();
    let (listener, port) = sentinel();
    let body = MINIMAL.trim_start_matches("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
    let laughs = {
        let mut dtd = String::from("<!DOCTYPE bpmn:definitions [<!ENTITY l0 \"lol\">");
        for i in 1..10 {
            let prev = format!("&l{};", i - 1);
            dtd.push_str(&format!("<!ENTITY l{i} \"{}\">", prev.repeat(10)));
        }
        dtd.push_str("]>");
        format!(
            "{decl}{dtd}\n{}",
            body.replacen("Review request", "&l9;", 1)
        )
    };
    let cases = [
        (
            "internal DOCTYPE",
            format!("{decl}<!DOCTYPE bpmn:definitions>\n{body}"),
        ),
        (
            "ENTITY",
            format!(
                "{decl}<!DOCTYPE bpmn:definitions [<!ENTITY e \"x\">]>\n{}",
                body.replacen("Review request", "&e;", 1)
            ),
        ),
        (
            "bare ENTITY declaration",
            format!("{decl}<!ENTITY e \"x\">\n{body}"),
        ),
        (
            "external DTD",
            format!(
                "{decl}<!DOCTYPE bpmn:definitions SYSTEM \"http://127.0.0.1:{port}/x.dtd\">\n{body}"
            ),
        ),
        (
            "external entity",
            format!(
                "{decl}<!DOCTYPE bpmn:definitions [<!ENTITY x SYSTEM \"http://127.0.0.1:{port}/e\">]>\n{}",
                body.replacen("Review request", "&x;", 1)
            ),
        ),
        (
            "XInclude",
            MINIMAL.replacen(
                "<bpmn:process id=\"Process_1\" isExecutable=\"false\">",
                &format!(
                    "<bpmn:process id=\"Process_1\" isExecutable=\"false\"><bpmn:extensionElements><xi:include xmlns:xi=\"http://www.w3.org/2001/XInclude\" href=\"http://127.0.0.1:{port}/x.xml\"/></bpmn:extensionElements>"
                ),
                1,
            ),
        ),
        (
            "BOM then DOCTYPE",
            format!("\u{FEFF}{decl}<!DOCTYPE bpmn:definitions>\n{body}"),
        ),
        ("billion laughs", laughs),
    ];
    let before = v.stats();
    for (name, xml) in &cases {
        let err = v.validate(xml, ScanMode::Refuse).unwrap_err();
        assert_eq!(err.code(), "dtd_forbidden", "{name}: {err}");
    }
    let after = v.stats();
    assert_eq!(after.libxml2_runs, before.libxml2_runs, "libxml2 never ran");
    assert_eq!(after.fetch_attempts, before.fetch_attempts);
    assert_no_connection(&listener);
}

// TS-04: malformed XML and non-UTF-8 bytes are not_xml, never a panic.
#[test]
fn ts04_malformed_and_non_utf8_input_is_not_xml() {
    let v = validator();
    for (name, xml) in [
        ("empty", String::new()),
        ("text", "not xml at all".to_string()),
        ("unclosed", MINIMAL.replacen("</bpmn:definitions>", "", 1)),
        (
            "mismatched",
            MINIMAL.replacen("</bpmn:task>", "</bpmn:tusk>", 1),
        ),
        ("two roots", format!("{MINIMAL}<x/>")),
        (
            "undeclared entity",
            MINIMAL.replacen("Review request", "&nope;", 1),
        ),
        (
            "NUL",
            MINIMAL.replacen("Review request", "Review\u{0}request", 1),
        ),
    ] {
        assert_eq!(
            code(v.validate(&xml, ScanMode::Refuse)),
            "not_xml",
            "{name}"
        );
    }
    let mut latin1 = MINIMAL.as_bytes().to_vec();
    let at = MINIMAL.find("Review").unwrap();
    latin1[at] = 0xE9;
    assert_eq!(code(v.validate_bytes(&latin1, ScanMode::Refuse)), "not_xml");
    assert_eq!(
        code(v.validate_bytes(MINIMAL.as_bytes(), ScanMode::Refuse)),
        "ok"
    );
}

// TS-05: the pinned libxml2 options, and a resolver that serves only the
// vendored OMG schemas.
#[test]
fn ts05_parser_options_and_resolver_are_pinned() {
    use libxml2_sys as sys;
    for required in [sys::XML_PARSE_NONET, sys::XML_PARSE_NO_XXE] {
        assert_ne!(PARSE_OPTIONS & required, 0, "missing {required:#x}");
    }
    for forbidden in [
        sys::XML_PARSE_NOENT,
        sys::XML_PARSE_DTDLOAD,
        sys::XML_PARSE_DTDATTR,
        sys::XML_PARSE_DTDVALID,
        sys::XML_PARSE_XINCLUDE,
        sys::XML_PARSE_HUGE,
    ] {
        assert_eq!(PARSE_OPTIONS & forbidden, 0, "forbidden {forbidden:#x}");
    }
    for name in [
        "BPMN20.xsd",
        "Semantic.xsd",
        "BPMNDI.xsd",
        "DC.xsd",
        "DI.xsd",
    ] {
        let bytes = vendored_schema(name).unwrap_or_else(|| panic!("{name} served"));
        assert!(bytes.windows(10).any(|w| w == b"xsd:schema"), "{name}");
    }
    for foreign in [
        "http://www.omg.org/spec/BPMN/20100501/BPMN20.xsd",
        "https://example.test/BPMNDI.xsd",
        "file:///etc/passwd",
        "/etc/passwd",
        "../BPMN20.xsd",
        "sub/DC.xsd",
        "bpmn20.xsd",
        "",
    ] {
        assert!(vendored_schema(foreign).is_none(), "{foreign:?} refused");
    }

    // An instance that names a remote schema is still validated only
    // against the vendored set, and nothing is fetched.
    let v = validator();
    let (listener, port) = sentinel();
    let hinted = MINIMAL.replacen(
        "id=\"Definitions_1\"",
        &format!(
            "xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:schemaLocation=\"http://www.omg.org/spec/BPMN/20100524/MODEL http://127.0.0.1:{port}/BPMN20.xsd\" id=\"Definitions_1\""
        ),
        1,
    );
    let before = v.stats();
    assert_eq!(code(v.validate(&hinted, ScanMode::Refuse)), "ok");
    assert_eq!(v.stats().fetch_attempts, before.fetch_attempts);
    assert_no_connection(&listener);
}

// TS-06: well-formed XML that breaks the XSD is schema_invalid, with each
// error's line and namespace (model or BPMNDI).
#[test]
fn ts06_schema_violations_name_line_and_namespace() {
    let v = validator();
    let model = in_process(MINIMAL, "<bpmn:frobnicate id=\"X_1\" />\n");
    let err = v.validate(&model, ScanMode::Refuse).unwrap_err();
    assert_eq!(err.code(), "schema_invalid", "{err}");
    let Rejection::SchemaInvalid(issues) = &err else {
        panic!("{err:?}")
    };
    let line = model
        .lines()
        .position(|l| l.contains("frobnicate"))
        .unwrap()
        + 1;
    assert!(
        issues
            .iter()
            .any(|i| i.line as usize == line && i.namespace == SchemaNamespace::Model),
        "{issues:?}"
    );
    let reasons = err.reasons();
    assert!(!reasons.is_empty());
    assert!(
        reasons
            .iter()
            .any(|r| r.contains(&format!("line {line}")) && r.contains("model")),
        "{reasons:?}"
    );

    let di = MINIMAL.replacen(
        "<dc:Bounds x=\"240\" y=\"80\" width=\"100\" height=\"80\" />",
        "",
        1,
    );
    let err = v.validate(&di, ScanMode::Refuse).unwrap_err();
    assert_eq!(err.code(), "schema_invalid");
    let Rejection::SchemaInvalid(issues) = &err else {
        panic!("{err:?}")
    };
    assert!(
        issues
            .iter()
            .all(|i| i.namespace == SchemaNamespace::Bpmndi),
        "a DI-only fault is reported in the BPMNDI namespace: {issues:?}"
    );
    assert!(err.reasons().iter().all(|r| r.contains("BPMNDI")));
}

// TS-07: a shape or edge pointing at the wrong kind, or outside the plane's
// scope, is di_wrong_type.
#[test]
fn ts07_wrong_kind_or_out_of_scope_references_are_di_wrong_type() {
    let v = validator();
    let shape_on_flow = in_plane(
        MINIMAL,
        "<bpmndi:BPMNShape id=\"Bad_di\" bpmnElement=\"Flow_1\"><dc:Bounds x=\"1\" y=\"1\" width=\"1\" height=\"1\" /></bpmndi:BPMNShape>",
    );
    let edge_on_task = in_plane(
        MINIMAL,
        "<bpmndi:BPMNEdge id=\"Bad_di\" bpmnElement=\"Task_1\"><di:waypoint x=\"1\" y=\"1\" /><di:waypoint x=\"2\" y=\"2\" /></bpmndi:BPMNEdge>",
    );
    // A collaboration draws only its participants' processes; Process_2 is
    // no participant's, so its task is outside the plane. (Two processes
    // without a collaboration have no single plane target at all, which
    // is di_unsupported_plane.)
    let other_process = FR02
        .replacen(
            "<bpmndi:BPMNDiagram",
            "<bpmn:process id=\"Process_2\" isExecutable=\"false\"><bpmn:task id=\"Task_9\" /></bpmn:process>\n  <bpmndi:BPMNDiagram",
            1,
        )
        .replacen(
            "</bpmndi:BPMNPlane>",
            "<bpmndi:BPMNShape id=\"Task_9_di\" bpmnElement=\"Task_9\"><dc:Bounds x=\"1\" y=\"1\" width=\"1\" height=\"1\" /></bpmndi:BPMNShape></bpmndi:BPMNPlane>",
            1,
        );
    for (name, xml) in [
        ("shape on a sequence flow", shape_on_flow),
        ("edge on a task", edge_on_task),
        ("shape for an element outside the plane", other_process),
    ] {
        let r = v.validate(&xml, ScanMode::Refuse);
        assert_eq!(code(r), "di_wrong_type", "{name}");
    }
}

/// MINIMAL with Task_1 turned into a collapsed sub-process holding Inner_1.
fn with_subprocess() -> String {
    MINIMAL
        .replacen(
            "<bpmn:task id=\"Task_1\" name=\"Review request\">",
            "<bpmn:subProcess id=\"Task_1\" name=\"Review request\">",
            1,
        )
        .replacen(
            "<bpmn:outgoing>Flow_2</bpmn:outgoing>\n    </bpmn:task>",
            "<bpmn:outgoing>Flow_2</bpmn:outgoing>\n      <bpmn:task id=\"Inner_1\" />\n    </bpmn:subProcess>",
            1,
        )
}

// TS-08: a layout split across two planes, or a drill-down plane, is
// di_unsupported_plane.
#[test]
fn ts08_split_and_drill_down_planes_are_unsupported() {
    let v = validator();
    let sub = with_subprocess();
    assert_eq!(
        code(v.validate(&sub, ScanMode::Refuse)),
        "ok",
        "collapsed sub-process alone is fine"
    );
    let drill_down = sub.replacen(
        "</bpmn:definitions>",
        "  <bpmndi:BPMNDiagram id=\"Diagram_2\"><bpmndi:BPMNPlane id=\"Plane_2\" bpmnElement=\"Task_1\"><bpmndi:BPMNShape id=\"Inner_1_di\" bpmnElement=\"Inner_1\"><dc:Bounds x=\"1\" y=\"1\" width=\"1\" height=\"1\" /></bpmndi:BPMNShape></bpmndi:BPMNPlane></bpmndi:BPMNDiagram>\n</bpmn:definitions>",
        1,
    );
    let split = {
        let moved = "<bpmndi:BPMNShape id=\"End_1_di\" bpmnElement=\"End_1\">\n        <dc:Bounds x=\"392\" y=\"102\" width=\"36\" height=\"36\" />\n      </bpmndi:BPMNShape>";
        assert!(MINIMAL.contains(moved));
        MINIMAL.replacen(moved, "", 1).replacen(
            "</bpmn:definitions>",
            &format!(
                "  <bpmndi:BPMNDiagram id=\"Diagram_2\"><bpmndi:BPMNPlane id=\"Plane_2\" bpmnElement=\"Process_1\">{moved}</bpmndi:BPMNPlane></bpmndi:BPMNDiagram>\n</bpmn:definitions>"
            ),
            1,
        )
    };
    let plane_on_subprocess =
        sub.replacen("bpmnElement=\"Process_1\"", "bpmnElement=\"Task_1\"", 1);
    let plane_on_process_beside_collaboration =
        FR02.replacen("bpmnElement=\"Collab_1\"", "bpmnElement=\"Process_1\"", 1);
    for (name, xml) in [
        ("drill-down plane", drill_down),
        ("split across two planes", split),
        ("plane bound to a sub-process", plane_on_subprocess),
        (
            "plane on the process while a collaboration exists",
            plane_on_process_beside_collaboration,
        ),
    ] {
        assert_eq!(
            code(v.validate(&xml, ScanMode::Refuse)),
            "di_unsupported_plane",
            "{name}"
        );
    }
}

// TS-09: an FR-02 element or sequence flow without DI, or no DI at all, is
// di_missing.
#[test]
fn ts09_missing_di_is_di_missing() {
    let v = validator();
    let no_di = without(MINIMAL, "<bpmndi:BPMNDiagram", "</bpmndi:BPMNDiagram>");
    let no_task_shape = without(
        MINIMAL,
        "<bpmndi:BPMNShape id=\"Task_1_di\"",
        "</bpmndi:BPMNShape>",
    );
    let no_flow_edge = without(
        MINIMAL,
        "<bpmndi:BPMNEdge id=\"Flow_2_di\"",
        "</bpmndi:BPMNEdge>",
    );
    let no_lane_shape = without(
        FR02,
        "<bpmndi:BPMNShape id=\"Lane_B_di\"",
        "</bpmndi:BPMNShape>",
    );
    let no_pool_shape = without(
        FR02,
        "<bpmndi:BPMNShape id=\"Pool_1_di\"",
        "</bpmndi:BPMNShape>",
    );
    let no_gateway_shape = without(
        FR02,
        "<bpmndi:BPMNShape id=\"Gw_P_di\"",
        "</bpmndi:BPMNShape>",
    );
    let no_catch_shape = without(
        FR02,
        "<bpmndi:BPMNShape id=\"Catch_1_di\"",
        "</bpmndi:BPMNShape>",
    );
    let twice = in_plane(
        MINIMAL,
        "<bpmndi:BPMNShape id=\"Task_1_di2\" bpmnElement=\"Task_1\"><dc:Bounds x=\"1\" y=\"1\" width=\"1\" height=\"1\" /></bpmndi:BPMNShape>",
    );
    for (name, xml) in [
        ("no DI at all", no_di),
        ("task without a shape", no_task_shape),
        ("sequence flow without an edge", no_flow_edge),
        ("lane without a shape", no_lane_shape),
        ("pool without a shape", no_pool_shape),
        ("gateway without a shape", no_gateway_shape),
        ("intermediate event without a shape", no_catch_shape),
        ("element with two shapes", twice),
    ] {
        assert_eq!(
            code(v.validate(&xml, ScanMode::Refuse)),
            "di_missing",
            "{name}"
        );
    }
}

// TS-10: dangling references are di_dangling. Duplicate ids, edges with
// under two waypoints and shapes without Bounds are already XSD violations
// (xsd:ID, minOccurs), so step 2 reports them as schema_invalid in the
// BPMNDI namespace before step 3 runs.
#[test]
fn ts10_dangling_references_are_di_dangling() {
    let v = validator();
    let dangling_shape = MINIMAL.replacen("bpmnElement=\"Task_1\"", "bpmnElement=\"Nope_1\"", 1);
    let dangling_edge = MINIMAL.replacen("bpmnElement=\"Flow_1\"", "bpmnElement=\"Nope_2\"", 1);
    let dangling_plane = MINIMAL.replacen("bpmnElement=\"Process_1\"", "bpmnElement=\"Nope_3\"", 1);
    for (name, xml) in [
        ("dangling shape", dangling_shape),
        ("dangling edge", dangling_edge),
        ("dangling plane", dangling_plane),
    ] {
        assert_eq!(
            code(v.validate(&xml, ScanMode::Refuse)),
            "di_dangling",
            "{name}"
        );
    }

    let one_waypoint = MINIMAL.replacen("<di:waypoint x=\"240\" y=\"120\" />", "", 1);
    let no_bounds = MINIMAL.replacen(
        "<dc:Bounds x=\"152\" y=\"102\" width=\"36\" height=\"36\" />",
        "",
        1,
    );
    let duplicate_di_id = MINIMAL.replacen("id=\"End_1_di\"", "id=\"Task_1_di\"", 1);
    for (name, xml) in [
        ("edge with one waypoint", one_waypoint),
        ("shape without Bounds", no_bounds),
        ("duplicate DI id", duplicate_di_id),
    ] {
        let err = v.validate(&xml, ScanMode::Refuse).unwrap_err();
        assert_eq!(err.code(), "schema_invalid", "{name}");
        assert!(
            err.reasons().iter().any(|r| r.contains("BPMNDI")),
            "{name}: {:?}",
            err.reasons()
        );
    }
}

// TS-11: bombs, deep nesting and element-heavy files under the size cap
// are refused by the pre-pass caps before libxml2 runs.
#[test]
fn ts11_prepass_caps_reject_before_libxml2() {
    let v = validator();
    let ext = |inner: &str| {
        MINIMAL.replacen(
            "<bpmn:process id=\"Process_1\" isExecutable=\"false\">",
            &format!(
                "<bpmn:process id=\"Process_1\" isExecutable=\"false\"><bpmn:extensionElements>{inner}</bpmn:extensionElements>"
            ),
            1,
        )
    };
    let deep = ext(&format!(
        "<x:a xmlns:x=\"urn:x\">{}{}</x:a>",
        "<x:a>".repeat(MAX_DEPTH + 5),
        "</x:a>".repeat(MAX_DEPTH + 5)
    ));
    let wide = ext(&format!(
        "<x:a xmlns:x=\"urn:x\">{}</x:a>",
        "<x:e/>".repeat(MAX_ELEMENTS + 1)
    ));
    let very_deep = ext(&format!(
        "<x:a xmlns:x=\"urn:x\">{}{}</x:a>",
        "<x:a>".repeat(10_000),
        "</x:a>".repeat(10_000)
    ));
    for (name, xml) in [("deep", deep), ("wide", wide), ("very deep", very_deep)] {
        assert!(xml.len() <= MAX_DIAGRAM_BYTES, "{name} fits the size cap");
        let before = v.stats();
        let err = v.validate(&xml, ScanMode::Refuse).unwrap_err();
        assert_eq!(err.code(), "too_large", "{name}: {err}");
        assert_eq!(v.stats().libxml2_runs, before.libxml2_runs, "{name}");
        assert_eq!(v.stats().prepass_runs, before.prepass_runs + 1, "{name}");
    }
}

// TS-11 (semaphore): three concurrent validations, at most two inside the
// pipeline at once.
#[test]
fn ts11_at_most_two_validations_run_at_once() {
    assert_eq!(MAX_CONCURRENT_VALIDATIONS, 2);
    let inside = Arc::new((Mutex::new((0usize, false)), Condvar::new()));
    let hook_state = inside.clone();
    let v = Arc::new(validator().with_hold_hook(Arc::new(move || {
        let (lock, cv) = &*hook_state;
        let mut g = lock.lock().unwrap();
        g.0 += 1;
        cv.notify_all();
        while !g.1 {
            g = cv.wait(g).unwrap();
        }
    })));
    let done = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..3)
        .map(|_| {
            let v = v.clone();
            let done = done.clone();
            std::thread::spawn(move || {
                let r = v.validate(MINIMAL, ScanMode::Refuse).map(|_| ());
                done.fetch_add(1, Ordering::SeqCst);
                r
            })
        })
        .collect();
    let (lock, cv) = &*inside;
    let deadline = Instant::now() + Duration::from_secs(10);
    {
        let mut g = lock.lock().unwrap();
        while g.0 < 2 {
            let (next, _) = cv.wait_timeout(g, Duration::from_millis(50)).unwrap();
            g = next;
            assert!(Instant::now() < deadline, "two validations never started");
        }
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(lock.lock().unwrap().0, 2, "the third waits for a permit");
    assert_eq!(done.load(Ordering::SeqCst), 0);
    {
        let mut g = lock.lock().unwrap();
        g.1 = true;
        cv.notify_all();
    }
    for t in threads {
        t.join().unwrap().unwrap();
    }
    assert_eq!(lock.lock().unwrap().0, 3);
    assert_eq!(v.stats().peak_concurrency, 2);
}

// TS-22: CRLF and lone CR are normalised to LF before validation; trailing
// whitespace is kept.
#[test]
fn ts22_line_endings_are_normalised_and_trailing_space_kept() {
    let v = validator();
    let crlf = MINIMAL.replace('\n', "\r\n");
    let lone_cr = MINIMAL.replace('\n', "\r");
    let trailing = format!("{MINIMAL}  \n\t");
    for (name, xml, want) in [
        ("CRLF", crlf, MINIMAL.to_string()),
        ("lone CR", lone_cr, MINIMAL.to_string()),
        ("trailing whitespace", trailing.clone(), trailing),
    ] {
        let ok = v
            .validate(&xml, ScanMode::Refuse)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(ok.xml, want, "{name}");
        assert!(!ok.xml.contains('\r'));
    }
}

// TS-36 (validator half): a synthetic SSN or token in a label is refused
// with category and location; the matched text never appears in the
// rejection. Report mode passes and returns the findings.
#[test]
fn ts36_sensitive_labels_are_refused_without_echoing_them() {
    let v = validator();
    let ssn = fake_ssn();
    let token = fake_token();
    for (probe, category) in [
        (&ssn, ScanCategory::LikelyPhi),
        (&token, ScanCategory::Secret),
    ] {
        let xml = MINIMAL.replacen("Review request", &format!("Call {probe}"), 1);
        let line = xml
            .lines()
            .position(|l| l.contains(probe.as_str()))
            .unwrap()
            + 1;
        let err = v.validate(&xml, ScanMode::Refuse).unwrap_err();
        assert_eq!(err.code(), "sensitive_content");
        let Rejection::SensitiveContent(findings) = &err else {
            panic!("{err:?}")
        };
        assert_eq!(findings[0].category, category);
        assert_eq!(findings[0].line, Some(line));
        assert_eq!(findings[0].location("body"), format!("body line {line}"));
        let shown = format!("{err} {err:?} {:?}", err.reasons());
        assert!(!shown.contains(probe.as_str()), "{shown}");

        let ok = v
            .validate(&xml, ScanMode::Report)
            .expect("report mode saves");
        assert_eq!(ok.findings.len(), 1);
        assert_eq!(ok.findings[0].category, category);
    }
}

// The scan runs after the hardened parse: a DOCTYPE wins over a probe.
#[test]
fn the_scan_runs_after_the_hardened_parse() {
    let v = validator();
    let xml = format!(
        "<!DOCTYPE x>\n{}",
        MINIMAL
            .trim_start_matches("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
            .replacen("Review request", &fake_ssn(), 1)
    );
    assert_eq!(code(v.validate(&xml, ScanMode::Refuse)), "dtd_forbidden");
}

// The shared validator compiles the schemas once and is reused.
#[test]
fn the_shared_validator_is_one_instance() {
    let a = BpmnValidator::shared().expect("shared validator");
    let b = BpmnValidator::shared().expect("shared validator");
    assert!(std::ptr::eq(a, b));
    assert!(a.validate(MINIMAL, ScanMode::Refuse).is_ok());
}
