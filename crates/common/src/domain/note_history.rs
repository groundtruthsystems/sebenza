//! Note history: `note_version` events in `<id>.events.jsonl` (Q1).
//!
//! Every replace or delete of a note appends, durably and before the draft
//! is written, one event holding the superseded note. A write that leaves
//! the notes byte-equal appends nothing.
//!
//! - **Commit chain.** Every versioning write has a `write_id`; its events
//!   record it and `prev_write`, the draft's last committed write. The
//!   draft's front matter records `last_note_write` in the same atomic
//!   rename as the body, so the *committed* entries are exactly those on
//!   the chain walked back from it. An entry whose draft write failed is
//!   never on the chain, also after a restart.
//! - **Generations.** A `deleted` version ends a note's generation; a
//!   reused id (the recreated default `n1`, or a legacy id) starts the next.
//!   The current generation of each deleted-and-reused id is kept in the
//!   front matter as `note_generations`.
//! - **Streaming.** Readers check each line's `type` before parsing it, and
//!   list metadata without loading bodies.
//!
//! The text of a version may hold anything a note held, so a superseded
//! body that hits the sensitive-content scan is recorded `withheld`
//! (hashes and a reason, no body), unless its sha256 matches content the
//! operator confirmed (Q7). A confirmed replace records that sha256 on its
//! version; a confirmed add, which supersedes nothing, appends a
//! `confirmed` marker instead: no body, never listed, never numbered, and
//! counted only once committed, like any other entry.

use crate::domain::inbox_events::AuthorKind;
use crate::domain::note_codec::InboxNote;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value as Yaml};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The event `type` of a version line.
pub const NOTE_VERSION_TYPE: &str = "note_version";
/// Front-matter key: the draft's last committed versioning write.
pub const LAST_NOTE_WRITE_KEY: &str = "last_note_write";
/// Front-matter key: the current generation of each reused note id.
pub const NOTE_GENERATIONS_KEY: &str = "note_generations";
/// What a withheld title is recorded as.
pub const WITHHELD_TITLE: &str = "[withheld]";

/// Why a version was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteVersionKind {
    /// The note was replaced; the version holds what it was before.
    Replaced,
    /// The note was deleted; the version holds its final content and ends
    /// its generation.
    Deleted,
    /// Not a version: a marker that the operator confirmed a note's content
    /// when it was added (Q7). It holds the content's sha256 and the scan
    /// categories, never a body; it carries version 0 and is never listed.
    Confirmed,
}

/// Why a version holds no body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WithheldReason {
    /// The superseded title or body hit the sensitive-content scan and its
    /// sha256 matches no content the operator confirmed.
    SensitiveContent,
}

/// Whether a fetched version's body is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionStatus {
    Kept,
    Withheld,
}

/// One `note_version` line without its body: what lists, numbering and the
/// commit chain need. Field names are the wire names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteVersionMeta {
    pub schema_version: i32,
    pub event_id: String,
    pub ts: String,
    pub author: AuthorKind,
    /// The self-declared caller marker, recorded but never trusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
    #[serde(rename = "type")]
    pub event_type: String,
    pub note_id: String,
    pub generation: u32,
    pub version: u32,
    pub kind: NoteVersionKind,
    pub note_type: String,
    pub title: String,
    /// SHA-1 over type, title and body: the note's hash, and the audit's
    /// `hash_before` for the write that superseded it.
    pub note_hash: String,
    /// SHA-256 over the same bytes, lowercase hex.
    pub sha256: String,
    /// The superseded body's length in bytes.
    pub bytes: usize,
    /// The body (and a title that hit the scan) is not recorded.
    #[serde(default, skip_serializing_if = "is_false")]
    pub withheld: bool,
    /// Why, when `withheld`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withheld_reason: Option<WithheldReason>,
    pub write_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prev_write: Option<String>,
    /// The operator confirmed a sensitive-content hit on this write (Q7).
    #[serde(default, skip_serializing_if = "is_false")]
    pub sensitive_confirmed: bool,
    /// The scan categories confirmed; never the matched text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sensitive_categories: Vec<String>,
    /// The sha256 of the content the operator confirmed (the note as this
    /// write saved it), so it is kept in history when it is superseded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_sha256: Option<String>,
    /// Read-only: the SHA-1 note hash an earlier build recorded for the
    /// same purpose. Still honoured; never written.
    #[serde(default, rename = "confirmed_hash", skip_serializing)]
    pub legacy_confirmed_hash: Option<String>,
}

impl NoteVersionMeta {
    /// True for a `confirmed` marker, which is not a version.
    pub fn is_marker(&self) -> bool {
        self.kind == NoteVersionKind::Confirmed
    }

    /// True when this entry records that the operator confirmed exactly
    /// `note` (same note id, same sha256).
    pub fn confirms(&self, note: &InboxNote) -> bool {
        if self.note_id != note.id {
            return false;
        }
        match (&self.confirmed_sha256, &self.legacy_confirmed_hash) {
            (Some(sha), _) => *sha == sha256_of(note),
            (None, Some(hash)) => *hash == note.hash(),
            (None, None) => false,
        }
    }
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A whole version line, as written.
#[derive(Debug, Serialize)]
pub struct NoteVersionEvent<'a> {
    #[serde(flatten)]
    pub meta: &'a NoteVersionMeta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<&'a str>,
}

#[derive(Deserialize)]
struct TypeProbe {
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct BodyOnly {
    #[serde(default)]
    body: Option<String>,
}

/// True when `line` is a `note_version` event. Only the `type` is read;
/// a body is skipped without being copied.
pub fn is_version_line(line: &[u8]) -> bool {
    let needle = NOTE_VERSION_TYPE.as_bytes();
    line.windows(needle.len()).any(|w| w == needle)
        && serde_json::from_slice::<TypeProbe>(line)
            .is_ok_and(|p| p.kind.as_deref() == Some(NOTE_VERSION_TYPE))
}

/// The metadata of a `note_version` line, or `None` for any other line,
/// including a torn one. The body is skipped, not loaded.
pub fn parse_meta(line: &[u8]) -> Option<NoteVersionMeta> {
    if !is_version_line(line) {
        return None;
    }
    serde_json::from_slice::<NoteVersionMeta>(line).ok()
}

/// The body recorded on a version line (`None` when withheld).
pub fn parse_body(line: &[u8]) -> Option<String> {
    serde_json::from_slice::<BodyOnly>(line).ok()?.body
}

/// The entries of `metas` on the commit chain that ends at `last_write`,
/// in log order.
pub fn committed(metas: Vec<NoteVersionMeta>, last_write: Option<&str>) -> Vec<NoteVersionMeta> {
    let chain: HashSet<String> = {
        let mut prev: HashMap<&str, Option<&str>> = HashMap::new();
        for m in &metas {
            prev.entry(m.write_id.as_str())
                .or_insert(m.prev_write.as_deref());
        }
        let mut chain = HashSet::new();
        let mut cursor = last_write;
        while let Some(w) = cursor {
            if !chain.insert(w.to_string()) {
                break;
            }
            cursor = prev.get(w).copied().flatten();
        }
        chain
    };
    metas
        .into_iter()
        .filter(|m| chain.contains(&m.write_id))
        .collect()
}

/// The draft's last committed versioning write.
pub fn last_note_write(extra: &Mapping) -> Option<String> {
    extra
        .get(LAST_NOTE_WRITE_KEY)
        .and_then(Yaml::as_str)
        .map(str::to_string)
}

/// The current generation of every reused note id.
pub fn generations(extra: &Mapping) -> BTreeMap<String, u32> {
    let Some(Yaml::Mapping(map)) = extra.get(NOTE_GENERATIONS_KEY) else {
        return BTreeMap::new();
    };
    map.iter()
        .filter_map(|(k, v)| {
            let g = u32::try_from(v.as_u64()?).ok()?;
            Some((k.as_str()?.to_string(), g))
        })
        .collect()
}

/// The current generation of `note_id`: 1 until it has been deleted.
pub fn generation_of(generations: &BTreeMap<String, u32>, note_id: &str) -> u32 {
    generations.get(note_id).copied().unwrap_or(1)
}

/// Record a committed write in the front matter.
pub fn record_commit(extra: &mut Mapping, write_id: &str, generations: &BTreeMap<String, u32>) {
    extra.insert(
        Yaml::from(LAST_NOTE_WRITE_KEY),
        Yaml::from(write_id.to_string()),
    );
    if generations.is_empty() {
        extra.remove(NOTE_GENERATIONS_KEY);
        return;
    }
    let map: Mapping = generations
        .iter()
        .map(|(k, v)| (Yaml::from(k.clone()), Yaml::from(u64::from(*v))))
        .collect();
    extra.insert(Yaml::from(NOTE_GENERATIONS_KEY), Yaml::Mapping(map));
}

/// SHA-256 over the bytes [`InboxNote::hash`] hashes, lowercase hex.
pub fn sha256_of(note: &InboxNote) -> String {
    let mut h = Sha256::new();
    h.update(note.note_type.as_bytes());
    h.update(b"\n");
    h.update(note.title.as_bytes());
    h.update(b"\n");
    h.update(note.body.as_bytes());
    hex::encode(h.finalize())
}

/// One version a write must append.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedVersion {
    /// The superseded note: what the version records.
    pub note: InboxNote,
    pub kind: NoteVersionKind,
    pub generation: u32,
    pub version: u32,
}

/// What a write changes in history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VersionPlan {
    pub versions: Vec<PlannedVersion>,
    /// The generations to record if the write commits.
    pub generations: BTreeMap<String, u32>,
}

/// Diff `before` against `after` by note id: a note that changed gets a
/// `replaced` version, a note that is gone a `deleted` one (and its id a
/// new generation). Numbers continue from the committed entries.
pub fn plan_versions(
    before: &[InboxNote],
    after: &[InboxNote],
    committed: &[NoteVersionMeta],
    generations: &BTreeMap<String, u32>,
) -> VersionPlan {
    let mut plan = VersionPlan {
        versions: Vec::new(),
        generations: generations.clone(),
    };
    for old in before {
        let kind = match after.iter().find(|n| n.id == old.id) {
            None => NoteVersionKind::Deleted,
            Some(new) if new != old => NoteVersionKind::Replaced,
            Some(_) => continue,
        };
        let generation = generation_of(generations, &old.id);
        let last = committed
            .iter()
            .filter(|m| !m.is_marker() && m.note_id == old.id && m.generation == generation)
            .map(|m| m.version)
            .max()
            .unwrap_or(0);
        if kind == NoteVersionKind::Deleted {
            plan.generations.insert(old.id.clone(), generation + 1);
        }
        plan.versions.push(PlannedVersion {
            note: old.clone(),
            kind,
            generation,
            version: last + 1,
        });
    }
    plan
}

/// One row of a version list: metadata only, never a body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteVersionView {
    pub version: u32,
    pub generation: u32,
    pub note_hash: String,
    pub sha256: String,
    /// When the superseding write happened.
    pub at: String,
    pub author: AuthorKind,
    pub caller: Option<String>,
    pub bytes: usize,
    pub kind: NoteVersionKind,
    /// Another committed entry of this generation has the same number
    /// (possible only if two daemons wrote one store).
    pub duplicate: bool,
    pub withheld: bool,
    /// Why the body is not recorded (`null` when it is).
    pub withheld_reason: Option<WithheldReason>,
}

/// One version with its body (`None` when withheld, and `status` says so).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteVersionBody {
    #[serde(flatten)]
    pub view: NoteVersionView,
    pub status: VersionStatus,
    pub note_id: String,
    pub note_type: String,
    pub title: String,
    pub body: Option<String>,
}

/// One generation of a note's committed versions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteVersions {
    pub note_id: String,
    pub generation: u32,
    /// The note's hash as it is now, when this generation is the live one.
    pub current_hash: Option<String>,
    pub versions: Vec<NoteVersionView>,
}

/// A deleted note: the final `deleted` version of one generation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeletedNote {
    pub note_id: String,
    pub generation: u32,
    pub title: String,
    pub deleted_at: String,
}

/// The views of `metas` (committed, one note and generation, log order),
/// sorted by version, with duplicates flagged. Markers are skipped.
pub fn views(metas: &[&NoteVersionMeta]) -> Vec<NoteVersionView> {
    let mut seen = HashSet::new();
    let mut out: Vec<NoteVersionView> = metas
        .iter()
        .filter(|m| !m.is_marker())
        .map(|m| NoteVersionView {
            version: m.version,
            generation: m.generation,
            note_hash: m.note_hash.clone(),
            sha256: m.sha256.clone(),
            at: m.ts.clone(),
            author: m.author,
            caller: m.caller.clone(),
            bytes: m.bytes,
            kind: m.kind,
            duplicate: !seen.insert(m.version),
            withheld: m.withheld,
            withheld_reason: m.withheld.then_some(
                m.withheld_reason
                    .unwrap_or(WithheldReason::SensitiveContent),
            ),
        })
        .collect();
    out.sort_by_key(|v| v.version);
    out
}

/// The deleted notes among committed `metas`, in log order.
pub fn deleted_notes(metas: &[NoteVersionMeta]) -> Vec<DeletedNote> {
    metas
        .iter()
        .filter(|m| m.kind == NoteVersionKind::Deleted)
        .map(|m| DeletedNote {
            note_id: m.note_id.clone(),
            generation: m.generation,
            title: m.title.clone(),
            deleted_at: m.ts.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: &str, body: &str) -> InboxNote {
        InboxNote {
            id: id.into(),
            note_type: "general".into(),
            title: "T".into(),
            body: body.into(),
        }
    }

    fn meta(note_id: &str, version: u32, write_id: &str, prev: Option<&str>) -> NoteVersionMeta {
        NoteVersionMeta {
            schema_version: 1,
            event_id: format!("e-{write_id}-{note_id}"),
            ts: "2026-12-11T00:00:00Z".into(),
            author: AuthorKind::Operator,
            caller: None,
            event_type: NOTE_VERSION_TYPE.into(),
            note_id: note_id.into(),
            generation: 1,
            version,
            kind: NoteVersionKind::Replaced,
            note_type: "general".into(),
            title: "T".into(),
            note_hash: "h".into(),
            sha256: "s".into(),
            bytes: 0,
            withheld: false,
            withheld_reason: None,
            write_id: write_id.into(),
            prev_write: prev.map(str::to_string),
            sensitive_confirmed: false,
            sensitive_categories: vec![],
            confirmed_sha256: None,
            legacy_confirmed_hash: None,
        }
    }

    // Only entries on the chain from the draft's last write are committed.
    #[test]
    fn the_commit_chain_drops_failed_attempts() {
        let metas = vec![
            meta("a", 1, "w1", None),
            meta("a", 2, "wx", Some("w1")),
            meta("a", 2, "w2", Some("w1")),
        ];
        let kept: Vec<String> = committed(metas.clone(), Some("w2"))
            .into_iter()
            .map(|m| m.write_id)
            .collect();
        assert_eq!(kept, ["w1", "w2"]);
        assert!(committed(metas, None).is_empty());
    }

    // Replaced and deleted notes are planned; a delete bumps the generation.
    #[test]
    fn a_plan_numbers_from_committed_entries() {
        let before = [note("a", "1"), note("b", "x"), note("c", "same")];
        let after = [note("a", "2"), note("c", "same")];
        let plan = plan_versions(
            &before,
            &after,
            &[meta("a", 1, "w1", None)],
            &BTreeMap::new(),
        );
        let got: Vec<(&str, NoteVersionKind, u32)> = plan
            .versions
            .iter()
            .map(|v| (v.note.id.as_str(), v.kind, v.version))
            .collect();
        assert_eq!(
            got,
            [
                ("a", NoteVersionKind::Replaced, 2),
                ("b", NoteVersionKind::Deleted, 1)
            ]
        );
        assert_eq!(plan.generations.get("b"), Some(&2));
    }

    // The front-matter keys round-trip, and other keys are left alone.
    #[test]
    fn commits_round_trip_through_the_front_matter() {
        let mut extra = Mapping::new();
        extra.insert(Yaml::from("other"), Yaml::from("kept"));
        let gens = BTreeMap::from([("n1".to_string(), 3)]);
        record_commit(&mut extra, "w9", &gens);
        assert_eq!(last_note_write(&extra).as_deref(), Some("w9"));
        assert_eq!(generations(&extra), gens);
        assert_eq!(generation_of(&gens, "zz"), 1);
        assert_eq!(extra.get("other").and_then(Yaml::as_str), Some("kept"));
    }

    // Only a whole line whose type is note_version is one.
    #[test]
    fn only_version_lines_are_parsed() {
        let line = serde_json::to_vec(&NoteVersionEvent {
            meta: &meta("a", 1, "w1", None),
            body: Some("old"),
        })
        .unwrap();
        assert!(parse_meta(&line).is_some());
        assert_eq!(parse_body(&line).as_deref(), Some("old"));
        assert!(parse_meta(&line[..line.len() / 2]).is_none(), "torn");
        assert!(!is_version_line(
            br#"{"type":"comment","body":"note_version"}"#
        ));
    }

    // A confirmation covers only its own note and exactly its bytes; a
    // legacy SHA-1 confirmation still counts.
    #[test]
    fn a_confirmation_covers_only_its_note_and_bytes() {
        let confirmed = note("a", "patient");
        let mut m = meta("a", 0, "w1", None);
        m.kind = NoteVersionKind::Confirmed;
        m.confirmed_sha256 = Some(sha256_of(&confirmed));
        assert!(m.is_marker());
        assert!(m.confirms(&confirmed));
        assert!(!m.confirms(&note("a", "patient!")), "other bytes");
        assert!(!m.confirms(&note("b", "patient")), "another note");
        let mut legacy = meta("a", 1, "w1", None);
        legacy.legacy_confirmed_hash = Some(confirmed.hash());
        assert!(legacy.confirms(&confirmed));
        assert!(!meta("a", 1, "w1", None).confirms(&confirmed));
        let line = serde_json::to_string(&NoteVersionEvent {
            meta: &legacy,
            body: None,
        })
        .unwrap();
        assert!(!line.contains("confirmed_hash"), "never written: {line}");
    }

    // Markers are neither listed nor numbered.
    #[test]
    fn markers_are_not_versions() {
        let mut marker = meta("a", 0, "w1", None);
        marker.kind = NoteVersionKind::Confirmed;
        let v1 = meta("a", 1, "w2", Some("w1"));
        assert_eq!(views(&[&marker, &v1]).len(), 1);
        let plan = plan_versions(
            &[note("a", "1")],
            &[note("a", "2")],
            &[marker],
            &BTreeMap::new(),
        );
        assert_eq!(plan.versions[0].version, 1);
    }
}
