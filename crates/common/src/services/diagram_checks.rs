//! The checks a shared diagram's content passes before it is saved, whether
//! it is kept on this machine or in the remote space: the body cap, the field
//! rules, BPMN validation and the sensitive-text scan.

use crate::bpmn::{BpmnValidator, Rejection, ScanMode};
use crate::domain::diagram_component::FieldError;
use crate::domain::note_codec::is_diagram;
use crate::domain::shared_diagram::{DiagramFields, MAX_BODY_BYTES};
use crate::services::content_scan::{ScanFinding, note_scan_findings};

/// Scan hits, each with the field it is in.
pub type FieldFindings = Vec<(&'static str, ScanFinding)>;

/// Why content was refused. No variant's message quotes it.
#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("the diagram is over the {MAX_BODY_BYTES}-byte limit")]
    TooLarge,
    #[error(transparent)]
    Invalid(#[from] FieldError),
    /// The body is not a BPMN diagram that can be kept.
    #[error("{0}")]
    Rejected(Rejection),
    /// Text that looks sensitive, by field; the operator may confirm it.
    #[error("the diagram looks like it contains sensitive content")]
    Sensitive(FieldFindings),
}

/// `fields` cleaned and checked, with the sensitive text `confirmed` kept.
/// Every field is scanned before refusing, so the operator sees all hits.
pub fn screened(
    fields: DiagramFields,
    confirmed: bool,
) -> Result<(DiagramFields, FieldFindings), CheckError> {
    let mut fields = fields.cleaned();
    if fields.body.len() > MAX_BODY_BYTES {
        return Err(CheckError::TooLarge);
    }
    fields.validate()?;
    let in_body = match is_diagram(&fields.diagram_type) {
        true => {
            let validated = BpmnValidator::shared()
                .and_then(|v| v.validate(&fields.body, ScanMode::Report))
                .map_err(CheckError::Rejected)?;
            fields.body = validated.xml;
            validated.findings
        }
        false => note_scan_findings(&fields.body),
    };
    let mut findings: FieldFindings = in_body.into_iter().map(|f| ("body", f)).collect();
    let tags = fields.tags.join("\n");
    for (field, text) in [
        ("title", &fields.title),
        ("description", &fields.description),
        ("tags", &tags),
    ] {
        findings.extend(note_scan_findings(text).into_iter().map(|f| (field, f)));
    }
    match findings.is_empty() || confirmed {
        true => Ok((fields, findings)),
        false => Err(CheckError::Sensitive(findings)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "sk-TEST-0000000000000000000000";

    fn uml(title: &str, body: &str) -> DiagramFields {
        DiagramFields {
            diagram_type: "uml".into(),
            title: title.into(),
            body: body.into(),
            ..Default::default()
        }
    }

    #[test]
    fn passing_content_comes_back_cleaned() {
        let (fields, findings) = screened(uml(" Parcel ", "a\r\nb"), false).unwrap();
        assert_eq!(
            (fields.title.as_str(), fields.body.as_str()),
            ("Parcel", "a\nb")
        );
        assert!(findings.is_empty());
    }

    #[test]
    fn each_check_refuses_with_its_own_error() {
        let refusal = |fields| screened(fields, true).unwrap_err();
        assert!(matches!(
            refusal(uml("t", &"x".repeat(MAX_BODY_BYTES + 1))),
            CheckError::TooLarge
        ));
        assert!(matches!(refusal(uml("", "x")), CheckError::Invalid(_)));
        let bpmn = DiagramFields {
            diagram_type: "diagram".into(),
            ..uml("t", "<not-bpmn/>")
        };
        assert!(matches!(refusal(bpmn), CheckError::Rejected(_)));
    }

    #[test]
    fn sensitive_text_is_refused_until_confirmed_and_never_quoted() {
        let refused = screened(uml(SECRET, SECRET), false).unwrap_err();
        assert!(!refused.to_string().contains(SECRET));
        let CheckError::Sensitive(findings) = refused else {
            panic!("not a sensitive-text refusal");
        };
        let fields: Vec<_> = findings.iter().map(|(field, _)| *field).collect();
        assert_eq!(fields, ["body", "title"]);
        assert_eq!(screened(uml(SECRET, SECRET), true).unwrap().1.len(), 2);
    }
}
