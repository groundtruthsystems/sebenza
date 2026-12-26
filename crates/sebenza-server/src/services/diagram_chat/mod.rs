//! The Diagrams page's chat helper (track `diagram_helper_20261225`): turns,
//! grants, proposals and Apply. The helper only proposes; everything it
//! returns is untrusted until the checks here have passed and the operator
//! has approved it.

pub mod provider;
pub mod store;
