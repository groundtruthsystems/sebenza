//! TS-10: the daemon's Mermaid reader and the canvas's agree on every shared
//! fixture. `frontend/src/lib/diagram/mermaid/sharedFixtures.test.ts` runs
//! the same folder.

use common::mermaid::{MermaidKind, UmlDoc, detect_kind, read_uml};
use std::path::PathBuf;

fn sources(folder: &str) -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/mermaid")
        .join(folder);
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "mmd"))
        .collect();
    files.sort();
    assert!(!files.is_empty());
    files
}

fn read(src: &str) -> Option<UmlDoc> {
    match detect_kind(src)? {
        MermaidKind::Uml(kind) => read_uml(kind, src),
        _ => None,
    }
}

#[test]
fn ts10_accepted_diagrams_read_as_the_canvas_reads_them() {
    let mut wrong = Vec::new();
    for file in sources("accept") {
        let doc = read(&std::fs::read_to_string(&file).unwrap());
        let expected = std::fs::read_to_string(file.with_extension("json"))
            .unwrap_or_else(|_| panic!("{} needs its .json", file.display()));
        // Through text, so 10 and 10.0 are the same number.
        let numbers = |v: serde_json::Value| -> serde_json::Value { as_floats(v) };
        let expected = numbers(serde_json::from_str(&expected).unwrap());
        let found = doc.map(|d| numbers(serde_json::to_value(d).unwrap()));
        if found.as_ref() != Some(&expected) {
            wrong.push(format!("{}: {found:?}", file.display()));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn ts10_rejected_diagrams_are_rejected() {
    let accepted: Vec<_> = sources("reject")
        .into_iter()
        .filter(|f| read(&std::fs::read_to_string(f).unwrap()).is_some())
        .collect();
    assert!(accepted.is_empty(), "{accepted:#?}");
}

fn as_floats(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Number(n) => serde_json::json!(n.as_f64()),
        Value::Array(items) => items.into_iter().map(as_floats).collect(),
        Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, as_floats(v))).collect(),
        other => other,
    }
}
