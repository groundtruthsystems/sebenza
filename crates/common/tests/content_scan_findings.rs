//! The Q7 scan names a category and a location for every hit, never the
//! matched text (track `bpmn_diagram_notes_20261210`, TS-36).

use common::services::content_scan::{ScanCategory, scan_findings};

#[test]
fn each_hit_names_its_category_and_first_line() {
    let ssn = format!("{}-{}-{}", "000", "00", "0000");
    let token = format!("ghp_{}", "TEST".repeat(10));
    let text = format!("first line\nsecond {ssn}\nthird\nkey {token} and {ssn}\n");
    let findings = scan_findings(&text);
    assert_eq!(findings.len(), 2, "{findings:?}");
    let secret = findings
        .iter()
        .find(|f| f.category == ScanCategory::Secret)
        .expect("secret hit");
    assert_eq!(secret.line, Some(4));
    assert_eq!(secret.category.as_str(), "secret");
    let phi = findings
        .iter()
        .find(|f| f.category == ScanCategory::LikelyPhi)
        .expect("PHI hit");
    assert_eq!(phi.line, Some(2), "the first line it appears on");
    assert_eq!(phi.category.as_str(), "likely_phi");
    assert_eq!(phi.location("title"), "title line 2");
    for f in &findings {
        let shown = format!("{f:?} {}", f.location("body"));
        assert!(!shown.contains(&ssn) && !shown.contains(&token), "{shown}");
    }
}

#[test]
fn clean_text_has_no_findings() {
    assert!(scan_findings("Rework the claims scorer; see PR 123-45.\n").is_empty());
    assert!(scan_findings("").is_empty());
}
