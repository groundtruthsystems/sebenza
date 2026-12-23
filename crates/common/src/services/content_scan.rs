//! The content scan for comments, requests, proposals, resolutions and note
//! writes (FR-10, T-07, BR-08).
//!
//! It reuses the convert-time secret patterns and adds a deliberately small
//! likely-PHI heuristic. Hits are names, never the matched text, and they are
//! advisory: the scanned text is stored unchanged and the operator decides
//! whether to redact (DA-R4). Like the secret scan, it will miss things; the
//! design assumes a no-PHI environment and this only prompts a second look.
//!
//! Note writes are the exception (Q7, track `bpmn_diagram_notes_20261210`):
//! a hit there refuses the write until the operator confirms it.
//! [`scan_findings`] gives each hit's category and line for that refusal.
//! Notes go through [`note_scan_findings`], which also reads the text with
//! Mermaid entity codes decoded, as a `uml` diagram shows it.

use crate::services::inbox_convert::secret_hit_names;

/// Hit name for a US Social Security number shape (`123-45-6789`).
pub const PHI_SSN: &str = "likely PHI: SSN";
/// Hit name for a medical record number (`MRN 1234567`).
pub const PHI_MRN: &str = "likely PHI: medical record number";
/// Hit name for a date of birth (`DOB 1980-04-02`, `date of birth: 4/2/1980`).
pub const PHI_DOB: &str = "likely PHI: date of birth";

/// Every scan hit in `text`: secret pattern labels, then likely-PHI names.
/// One entry per distinct kind, not per occurrence.
pub fn scan_hits(text: &str) -> Vec<String> {
    secret_hit_names(text)
        .into_iter()
        .chain(likely_phi(text))
        .map(str::to_string)
        .collect()
}

/// Which family of patterns a scan hit came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanCategory {
    /// A likely-PHI shape ([`likely_phi`]).
    LikelyPhi,
    /// A credential pattern ([`secret_hit_names`]).
    Secret,
}

impl ScanCategory {
    /// The machine name sent as `category` in a `sensitive_content` refusal.
    pub fn as_str(self) -> &'static str {
        match self {
            ScanCategory::LikelyPhi => "likely_phi",
            ScanCategory::Secret => "secret",
        }
    }
}

/// One kind of hit in a scanned text, located but never quoted (Q7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanFinding {
    /// PHI shape or credential pattern.
    pub category: ScanCategory,
    /// The hit name, e.g. [`PHI_SSN`] or a secret pattern label.
    pub kind: &'static str,
    /// The first 1-based line the hit appears on; `None` if it only matches
    /// across lines.
    pub line: Option<usize>,
}

impl ScanFinding {
    /// Where the hit is, for a refusal: `"<field> line <n>"`, or the field
    /// alone when no single line matches.
    pub fn location(&self, field: &str) -> String {
        match self.line {
            Some(n) => format!("{field} line {n}"),
            None => field.to_string(),
        }
    }
}

/// Every scan hit in `text`, one per distinct kind, each with its category
/// and first line. Secrets come first, as in [`scan_hits`].
pub fn scan_findings(text: &str) -> Vec<ScanFinding> {
    let secrets = secret_hit_names(text);
    let phi = likely_phi(text);
    if secrets.is_empty() && phi.is_empty() {
        return Vec::new();
    }
    let first_line = |hit: fn(&str) -> Vec<&'static str>, kind: &str| {
        text.split('\n')
            .position(|line| hit(line).contains(&kind))
            .map(|i| i + 1)
    };
    let secret_names: fn(&str) -> Vec<&'static str> = secret_hit_names;
    let phi_names: fn(&str) -> Vec<&'static str> = likely_phi;
    secrets
        .into_iter()
        .map(|kind| ScanFinding {
            category: ScanCategory::Secret,
            kind,
            line: first_line(secret_names, kind),
        })
        .chain(phi.into_iter().map(|kind| ScanFinding {
            category: ScanCategory::LikelyPhi,
            kind,
            line: first_line(phi_names, kind),
        }))
        .collect()
}

/// What Mermaid text writes in place of a reserved character, and `%` as
/// `%% sebenza:` comment lines escape it in JSON.
const ENTITY_CODES: &[(&str, char)] = &[
    ("#35;", '#'),
    ("#37;", '%'),
    ("#quot;", '"'),
    ("#171;", '«'),
    ("#187;", '»'),
    ("\\u0025", '%'),
];

/// `text` with [`ENTITY_CODES`] decoded once, left to right. No code spans or
/// produces a line end, so line numbers still match `text`.
fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['#', '\\']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let code = ENTITY_CODES.iter().find(|(code, _)| rest.starts_with(code));
        // `#` and `\` are one byte, so an undecoded one is stepped over.
        let used = match code {
            Some((code, decoded)) => {
                out.push(*decoded);
                code.len()
            }
            None => {
                out.push_str(&rest[..1]);
                1
            }
        };
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

/// Every scan hit in a note's `text`, read both as written and with entity
/// codes decoded: `MRN #35;12345` is the label `MRN #12345`. Hits found as
/// written come first; each kind is listed once.
pub fn note_scan_findings(text: &str) -> Vec<ScanFinding> {
    let mut findings = scan_findings(text);
    let decoded = decode_entities(text);
    if decoded != text {
        for hit in scan_findings(&decoded) {
            if !findings.iter().any(|f| f.kind == hit.kind) {
                findings.push(hit);
            }
        }
    }
    findings
}

/// The likely-PHI hit names in `text`.
pub fn likely_phi(text: &str) -> Vec<&'static str> {
    // ASCII lowercasing keeps byte offsets, so indices stay valid in `text`.
    let lower = text.to_ascii_lowercase();
    let b = lower.as_bytes();
    let mut out = Vec::new();
    if has_ssn(b) {
        out.push(PHI_SSN);
    }
    if keyword_then(b, &["mrn", "medical record number"], |rest| {
        digits_at(rest) >= 5
    }) {
        out.push(PHI_MRN);
    }
    if keyword_then(b, &["dob", "date of birth"], looks_like_date) {
        out.push(PHI_DOB);
    }
    out
}

/// A byte that cannot sit next to a matched token.
fn joins(c: Option<&u8>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
}

/// `ddd-dd-dddd` standing alone, not inside a longer hyphenated token.
fn has_ssn(b: &[u8]) -> bool {
    const SHAPE: &[u8] = b"ddd-dd-dddd";
    (0..b.len().saturating_sub(SHAPE.len() - 1)).any(|at| {
        let fits = SHAPE.iter().enumerate().all(|(k, want)| match want {
            b'd' => b[at + k].is_ascii_digit(),
            _ => b[at + k] == *want,
        });
        fits && !joins(at.checked_sub(1).and_then(|p| b.get(p))) && !joins(b.get(at + SHAPE.len()))
    })
}

/// A whole-word `keyword`, then up to a few `:`, `#` or spaces, then text
/// that satisfies `then`.
fn keyword_then(b: &[u8], keywords: &[&str], then: impl Fn(&[u8]) -> bool) -> bool {
    keywords.iter().any(|kw| {
        let kw = kw.as_bytes();
        (0..b.len()).any(|at| {
            if !b[at..].starts_with(kw)
                || at
                    .checked_sub(1)
                    .and_then(|p| b.get(p))
                    .is_some_and(u8::is_ascii_alphanumeric)
                || b.get(at + kw.len()).is_some_and(u8::is_ascii_alphanumeric)
            {
                return false;
            }
            let mut i = at + kw.len();
            let mut gap = 0;
            while i < b.len() && gap < 4 && matches!(b[i], b':' | b'#' | b' ' | b'=') {
                i += 1;
                gap += 1;
            }
            then(&b[i..])
        })
    })
}

fn digits_at(b: &[u8]) -> usize {
    b.iter().take_while(|c| c.is_ascii_digit()).count()
}

/// `1980-04-02`, `4/2/1980`, `02.04.80`: digit groups joined by one of
/// `-`, `/` or `.`, with a year-sized group at one end.
fn looks_like_date(b: &[u8]) -> bool {
    let mut groups = Vec::new();
    let mut i = 0;
    loop {
        let n = digits_at(&b[i..]);
        if n == 0 || n > 4 {
            return false;
        }
        groups.push(n);
        i += n;
        if groups.len() == 3 {
            break;
        }
        match b.get(i) {
            Some(b'-' | b'/' | b'.') => i += 1,
            _ => return false,
        }
    }
    groups[1] <= 2 && (groups[0] == 4 || groups[2] >= 2) && !joins(b.get(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    // TS-38: fabricated secrets and synthetic PHI shapes are named, not quoted.
    #[test]
    fn a_fake_secret_is_named_by_its_pattern() {
        let hits = scan_hits("use sk-TEST-0000000000000000000000 for now");
        assert_eq!(hits, vec!["OpenAI-style key".to_string()]);
        assert!(hits.iter().all(|h| !h.contains("sk-TEST")));
    }

    #[test]
    fn synthetic_phi_shapes_are_flagged() {
        assert_eq!(likely_phi("patient ssn 123-45-6789"), vec![PHI_SSN]);
        assert_eq!(likely_phi("see MRN: 00123456 for history"), vec![PHI_MRN]);
        assert_eq!(likely_phi("DOB 1980-04-02"), vec![PHI_DOB]);
        assert_eq!(likely_phi("Date of birth: 4/2/1980"), vec![PHI_DOB]);
    }

    #[test]
    fn ordinary_engineering_text_is_clean() {
        for text in [
            "Rework the claims scorer; see PR 123-45 and ticket 6789.",
            "The build took 2026-09-30 12:00 to 12:45.",
            "mrna sequencing pipeline, version 1234567",
            "Call it at 555-1234.",
            "branch fix-123-45-6789x",
        ] {
            assert!(scan_hits(text).is_empty(), "false positive on {text:?}");
        }
    }

    #[test]
    fn findings_carry_category_and_first_line() {
        let ssn = format!("{}-{}-{}", "000", "00", "0000");
        let f = scan_findings(&format!("a\nb {ssn}\n{ssn}"));
        assert_eq!(
            f,
            vec![ScanFinding {
                category: ScanCategory::LikelyPhi,
                kind: PHI_SSN,
                line: Some(2),
            }]
        );
        assert_eq!(f[0].location("body"), "body line 2");
        let unlocated = ScanFinding {
            line: None,
            ..f[0].clone()
        };
        assert_eq!(unlocated.location("title"), "title");
        let secret = scan_findings("AKIAIOSFODNN7EXAMPLE");
        assert_eq!(secret[0].category.as_str(), "secret");
        assert_eq!(secret[0].line, Some(1));
    }

    // TS-14: the form a UML label or property is stored in hides nothing.
    #[test]
    fn note_text_is_scanned_as_written_and_decoded() {
        for (text, kind) in [
            ("MRN #35;12345", PHI_MRN),
            ("MRN #12345", PHI_MRN),
            ("#171;MRN 12345#187;", PHI_MRN),
            ("#quot;dob#quot; and DOB #35;1980-04-02", PHI_DOB),
        ] {
            let findings = note_scan_findings(&format!("ok\n{text}"));
            assert_eq!(findings.len(), 1, "{text}: {findings:?}");
            assert_eq!((findings[0].kind, findings[0].line), (kind, Some(2)));
        }
        assert!(note_scan_findings("a #35; b #37;50 \\u0025 #x; #").is_empty());
    }

    #[test]
    fn entity_codes_decode_once() {
        assert_eq!(decode_entities("#35;35; 50\\u0025 é#187;"), "#35; 50% é»");
        assert_eq!(decode_entities("\\n #1; #"), "\\n #1; #");
    }

    #[test]
    fn hits_are_distinct_and_combined() {
        let hits = scan_hits(
            "AKIAIOSFODNN7EXAMPLE and AKIAIOSFODNN7EXAMPLF, ssn 123-45-6789 and 987-65-4321",
        );
        assert_eq!(
            hits,
            vec!["AWS access key".to_string(), PHI_SSN.to_string()]
        );
    }
}
