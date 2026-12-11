//! Step 1: the hardened pure-Rust parse that runs before libxml2 sees a
//! byte. It refuses DTDs and external references outright, so libxml2
//! never has a declaration to act on, and caps the tree's size.

use roxmltree::{Document, Node, ParsingOptions};

use super::{MAX_DEPTH, MAX_ELEMENTS, Rejection};

/// Namespaces whose elements pull in other documents.
const XINCLUDE_NAMESPACES: [&str; 2] = [
    "http://www.w3.org/2001/XInclude",
    "http://www.w3.org/2003/XInclude",
];

/// Any node counts against this before elements are counted, so a flood of
/// text, comment or processing-instruction nodes is cut off while parsing.
const NODES_LIMIT: u32 = (MAX_ELEMENTS as u32) * 4;

/// `text` without a leading UTF-8 byte-order mark.
pub(super) fn without_bom(text: &str) -> &str {
    text.strip_prefix('\u{FEFF}').unwrap_or(text)
}

/// Parses `text` (LF-normalised) with DTDs refused and the caps applied.
pub(super) fn parse(text: &str) -> Result<Document<'_>, Rejection> {
    let text = without_bom(text);
    if let Some(what) = prolog_declaration(text) {
        return Err(Rejection::DtdForbidden(format!(
            "the diagram contains {what}; DTDs and entities are not allowed"
        )));
    }
    let options = ParsingOptions {
        allow_dtd: false,
        nodes_limit: NODES_LIMIT,
        ..ParsingOptions::default()
    };
    let doc = Document::parse_with_options(text, options).map_err(|e| match e {
        roxmltree::Error::DtdDetected | roxmltree::Error::EntityReferenceLoop(_) => {
            Rejection::DtdForbidden("DTDs and entities are not allowed".to_string())
        }
        roxmltree::Error::NodesLimitReached => Rejection::TooLarge(format!(
            "the diagram has too many nodes; the limit is {MAX_ELEMENTS} elements"
        )),
        // A declaration anywhere else is malformed, but its intent is clear.
        _ if text.contains("<!DOCTYPE") || text.contains("<!ENTITY") => {
            Rejection::DtdForbidden("DTDs and entities are not allowed".to_string())
        }
        other => Rejection::NotXml(format!("the diagram is not well-formed XML: {other}")),
    })?;
    check_tree(doc.root())?;
    Ok(doc)
}

/// The first DOCTYPE or other markup declaration in the prolog, if any.
/// roxmltree accepts an empty `<!DOCTYPE x>`, so it is caught here.
fn prolog_declaration(text: &str) -> Option<&'static str> {
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', '\t', '\n', '\r']);
        if let Some(after) = rest.strip_prefix("<?") {
            rest = &after[after.find("?>")? + 2..];
        } else if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if rest.starts_with("<!DOCTYPE") {
            return Some("a DOCTYPE");
        } else if rest.starts_with("<!ENTITY") {
            return Some("an entity declaration");
        } else if rest.starts_with("<!") {
            return Some("a markup declaration");
        } else {
            return None;
        }
    }
}

/// Element count, depth and XInclude, walked without recursion.
fn check_tree(root: Node<'_, '_>) -> Result<(), Rejection> {
    let mut elements = 0usize;
    let mut stack: Vec<(Node<'_, '_>, usize)> = vec![(root, 0)];
    while let Some((node, depth)) = stack.pop() {
        if node.is_element() {
            elements += 1;
            if elements > MAX_ELEMENTS {
                return Err(Rejection::TooLarge(format!(
                    "the diagram has more than {MAX_ELEMENTS} elements"
                )));
            }
            if depth > MAX_DEPTH {
                return Err(Rejection::TooLarge(format!(
                    "the diagram nests deeper than {MAX_DEPTH} elements"
                )));
            }
            if node
                .tag_name()
                .namespace()
                .is_some_and(|ns| XINCLUDE_NAMESPACES.contains(&ns))
            {
                return Err(Rejection::DtdForbidden(
                    "the diagram contains an XInclude element; external references are not allowed"
                        .to_string(),
                ));
            }
        }
        for child in node.children().filter(Node::is_element) {
            stack.push((child, depth + 1));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prolog_declarations_are_found_past_comments_and_pis() {
        assert_eq!(
            prolog_declaration("<?xml version=\"1.0\"?>\n<!-- c -->\n<!DOCTYPE a>\n<a/>"),
            Some("a DOCTYPE")
        );
        assert_eq!(
            prolog_declaration("<!ENTITY e \"x\"><a/>"),
            Some("an entity declaration")
        );
        assert_eq!(
            prolog_declaration("<!ATTLIST a b CDATA #IMPLIED><a/>"),
            Some("a markup declaration")
        );
        assert_eq!(
            prolog_declaration("<?xml version=\"1.0\"?><a><!-- <!DOCTYPE --></a>"),
            None
        );
        assert_eq!(prolog_declaration("<?unterminated"), None);
        assert_eq!(prolog_declaration("<!-- unterminated"), None);
    }

    #[test]
    fn depth_counts_from_the_root_element() {
        let at_cap = format!("{}{}", "<a>".repeat(MAX_DEPTH), "</a>".repeat(MAX_DEPTH));
        assert!(parse(&at_cap).is_ok());
        let over = format!("<a>{at_cap}</a>");
        assert_eq!(parse(&over).unwrap_err().code(), "too_large");
    }

    #[test]
    fn a_bom_is_skipped() {
        assert!(parse("\u{FEFF}<a/>").is_ok());
        assert_eq!(
            parse("\u{FEFF}<!DOCTYPE a><a/>").unwrap_err().code(),
            "dtd_forbidden"
        );
    }

    #[test]
    fn the_node_limit_stops_a_text_flood() {
        let flood = format!("<a>{}</a>", "<!--c-->".repeat(NODES_LIMIT as usize + 1));
        assert_eq!(parse(&flood).unwrap_err().code(), "too_large");
    }
}
