//! The force-unlock journal (track `remote_diagram_storage_20261228`):
//! `~/.ai/sebenza/remote-diagrams/unlock-journal.jsonl` on the machine that
//! acted. An intent is stored before a force unlock is sent and its outcome
//! after, so a stop in between still leaves a record of who tried what.
//!
//! It holds ids, labels and versions, never a token or a diagram's content.
//! Sebenza never rewrites or deletes it.

use crate::adapters::durable_log;
use crate::domain::remote_diagram::{Space, Version};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// The record schema this binary writes and reads.
pub const UNLOCK_JOURNAL_SCHEMA_VERSION: u32 = 1;

/// A force unlock about to be sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Intent {
    pub operation_id: String,
    pub ts: String,
    pub bucket: String,
    pub prefix: String,
    pub diagram_id: String,
    /// The lock the user confirmed; none for a malformed one.
    #[serde(with = "or_malformed")]
    pub confirmed_lock_id: Option<String>,
    /// With `metageneration`, the version the write depends on.
    pub generation: i64,
    pub metageneration: i64,
    /// A label, or `unknown` for a malformed lock.
    pub previous_holder: String,
    pub actor: String,
}

impl Intent {
    /// The version the unlock was sent against.
    pub fn version(&self) -> Version {
        Version {
            generation: self.generation,
            metageneration: self.metageneration,
        }
    }

    fn is_in(&self, space: &Space) -> bool {
        self.bucket == space.bucket && self.prefix == space.prefix
    }
}

/// Stores "no valid lock id" as the word the record's readers expect.
mod or_malformed {
    use serde::{Deserialize, Deserializer, Serializer};

    const MALFORMED: &str = "malformed";

    pub fn serialize<S: Serializer>(id: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(id.as_deref().unwrap_or(MALFORMED))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
        let text = String::deserialize(d)?;
        Ok((text != MALFORMED).then_some(text))
    }
}

/// How a force unlock ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// The lock was removed.
    Committed,
    /// The lock was not removed and this unlock never can remove it.
    Refused,
    /// Nobody can tell any more.
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Record {
    Intent(Intent),
    #[serde(rename_all = "camelCase")]
    Outcome {
        operation_id: String,
        ts: String,
        outcome: Outcome,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    schema_version: u32,
    #[serde(flatten)]
    record: Record,
}

/// One machine's journal.
#[derive(Debug, Clone)]
pub struct UnlockJournal {
    path: PathBuf,
}

impl Default for UnlockJournal {
    fn default() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
        Self::new(PathBuf::from(home).join(".ai/sebenza/remote-diagrams/unlock-journal.jsonl"))
    }
}

impl UnlockJournal {
    /// The journal at `path`. Nothing is created until the first append.
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Durably record that a force unlock is about to be sent.
    pub fn append_intent(&self, intent: &Intent) -> io::Result<()> {
        append(&mut self.create()?, Record::Intent(intent.clone()))
    }

    /// Record how operation `operation_id` ended, unless that is already
    /// known. Returns the outcome that stands.
    pub fn append_outcome(&self, operation_id: &str, outcome: Outcome) -> io::Result<Outcome> {
        let mut file = self.create()?;
        if let Some(earlier) = outcome_of(&records(&mut file)?, operation_id) {
            return Ok(earlier);
        }
        let record = Record::Outcome {
            operation_id: operation_id.to_string(),
            ts: now(),
            outcome,
        };
        append(&mut file, record)?;
        Ok(outcome)
    }

    /// The force unlocks of `space` with no outcome yet, oldest first.
    pub fn pending(&self, space: &Space) -> io::Result<Vec<Intent>> {
        let Some(mut file) = self.open(false)? else {
            return Ok(Vec::new());
        };
        let records = records(&mut file)?;
        Ok(records
            .iter()
            .filter_map(|record| match record {
                Record::Intent(intent) if intent.is_in(space) => Some(intent),
                _ => None,
            })
            .filter(|intent| outcome_of(&records, &intent.operation_id).is_none())
            .cloned()
            .collect())
    }

    /// The recorded outcome of operation `operation_id`.
    pub fn outcome(&self, operation_id: &str) -> io::Result<Option<Outcome>> {
        match self.open(false)? {
            Some(mut file) => Ok(outcome_of(&records(&mut file)?, operation_id)),
            None => Ok(None),
        }
    }

    fn create(&self) -> io::Result<File> {
        self.open(true)?
            .ok_or_else(|| io::Error::other("the journal is missing after it was created"))
    }

    /// The journal, locked. Anything but a regular file is refused, and the
    /// opened file is compared with the path in case it was swapped.
    fn open(&self, create: bool) -> io::Result<Option<File>> {
        let folder = self.path.parent().unwrap_or(Path::new("."));
        refuse_unless(folder, |m| m.is_dir())?;
        refuse_unless(&self.path, |m| m.is_file())?;
        let Some(file) = durable_log::open_locked(&self.path, create)? else {
            return Ok(None);
        };
        let (opened, named) = (file.metadata()?, fs::symlink_metadata(&self.path)?);
        if !named.is_file() || (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
            return Err(not_ours());
        }
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        Ok(Some(file))
    }
}

/// Refuse a path that exists and is not what `expected` says, symlinks
/// included.
fn refuse_unless(path: &Path, expected: impl Fn(&fs::Metadata) -> bool) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(found) if expected(&found) => Ok(()),
        Ok(_) => Err(not_ours()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn not_ours() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "the force-unlock journal is not a regular file",
    )
}

fn append(file: &mut File, record: Record) -> io::Result<()> {
    durable_log::read_repaired(file)?;
    let line = serde_json::to_string(&Line {
        schema_version: UNLOCK_JOURNAL_SCHEMA_VERSION,
        record,
    })?;
    durable_log::append_line(file, &line)
}

/// Every record this binary can read; damaged and newer lines are skipped.
fn records(file: &mut File) -> io::Result<Vec<Record>> {
    Ok(durable_log::read_repaired(file)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Line>(line).ok())
        .filter(|line| line.schema_version <= UNLOCK_JOURNAL_SCHEMA_VERSION)
        .map(|line| line.record)
        .collect())
}

/// The first outcome of `operation_id`; a later one never replaces it.
fn outcome_of(records: &[Record], operation_id: &str) -> Option<Outcome> {
    records.iter().find_map(|record| match record {
        Record::Outcome {
            operation_id: id,
            outcome,
            ..
        } if id == operation_id => Some(*outcome),
        _ => None,
    })
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::id::random_ulid;
    use serde_json::{Value, json};
    use std::io::Write;
    use std::os::unix::fs::symlink;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("sebenza-unlock-journal-{}", random_ulid()))
    }

    fn journal() -> UnlockJournal {
        UnlockJournal::new(temp_dir().join("remote-diagrams/unlock-journal.jsonl"))
    }

    fn space() -> Space {
        Space {
            bucket: "synthetic-bucket".into(),
            prefix: "team".into(),
        }
    }

    fn intent(operation_id: &str) -> Intent {
        Intent {
            operation_id: operation_id.into(),
            ts: "2026-12-28T10:00:00Z".into(),
            bucket: "synthetic-bucket".into(),
            prefix: "team".into(),
            diagram_id: "01K0000000000000000000000A".into(),
            confirmed_lock_id: Some("01K0000000000000000000000B".into()),
            generation: 7,
            metageneration: 3,
            previous_holder: "Ada (loom)".into(),
            actor: "Grace (mill)".into(),
        }
    }

    fn pending(j: &UnlockJournal) -> Vec<String> {
        let intents = j.pending(&space()).unwrap();
        intents.into_iter().map(|i| i.operation_id).collect()
    }

    fn append_raw(j: &UnlockJournal, text: &str) {
        let mut file = fs::OpenOptions::new().append(true).open(&j.path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn ts49_records_have_the_documented_shape_in_an_owner_only_file() {
        let j = journal();
        j.append_intent(&intent("op1")).unwrap();
        let malformed = Intent {
            confirmed_lock_id: None,
            ..intent("op2")
        };
        j.append_intent(&malformed).unwrap();
        j.append_outcome("op1", Outcome::Committed).unwrap();
        let text = fs::read_to_string(&j.path).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            lines[0],
            json!({
                "schemaVersion": 1, "kind": "intent", "operationId": "op1",
                "ts": "2026-12-28T10:00:00Z", "bucket": "synthetic-bucket", "prefix": "team",
                "diagramId": "01K0000000000000000000000A",
                "confirmedLockId": "01K0000000000000000000000B",
                "generation": 7, "metageneration": 3,
                "previousHolder": "Ada (loom)", "actor": "Grace (mill)",
            })
        );
        assert_eq!(lines[1]["confirmedLockId"], "malformed");
        assert_eq!(lines[2]["kind"], "outcome");
        assert_eq!(lines[2]["operationId"], "op1");
        assert_eq!(lines[2]["outcome"], "committed");
        assert_eq!(j.pending(&space()).unwrap(), vec![malformed]);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&j.path), 0o600);
        assert_eq!(mode(j.path.parent().unwrap()), 0o700);
    }

    #[test]
    fn an_intent_stays_pending_until_it_has_an_outcome() {
        let j = journal();
        assert!(pending(&j).is_empty());
        assert!(!j.path.exists(), "reading creates nothing");
        j.append_intent(&intent("op1")).unwrap();
        j.append_intent(&intent("op2")).unwrap();
        assert_eq!(pending(&j), ["op1", "op2"]);
        j.append_outcome("op1", Outcome::Refused).unwrap();
        assert_eq!(pending(&j), ["op2"]);
        assert_eq!(j.outcome("op1").unwrap(), Some(Outcome::Refused));
        assert_eq!(j.outcome("op2").unwrap(), None);
    }

    #[test]
    fn ts48_intents_for_another_bucket_or_prefix_are_ignored() {
        let j = journal();
        for (bucket, prefix) in [("other-bucket", "team"), ("synthetic-bucket", "")] {
            let elsewhere = Intent {
                bucket: bucket.into(),
                prefix: prefix.into(),
                ..intent("op1")
            };
            j.append_intent(&elsewhere).unwrap();
        }
        assert!(pending(&j).is_empty());
    }

    #[test]
    fn ts49_the_first_outcome_is_final() {
        let j = journal();
        j.append_intent(&intent("op1")).unwrap();
        let first = j.append_outcome("op1", Outcome::Unknown).unwrap();
        let second = j.append_outcome("op1", Outcome::Committed).unwrap();
        assert_eq!((first, second), (Outcome::Unknown, Outcome::Unknown));
        append_raw(
            &j,
            "{\"schemaVersion\":1,\"kind\":\"outcome\",\"operationId\":\"op1\",\"ts\":\"x\",\"outcome\":\"committed\"}\n",
        );
        assert_eq!(j.outcome("op1").unwrap(), Some(Outcome::Unknown));
    }

    #[test]
    fn ts49_a_torn_line_is_cut_and_unreadable_ones_are_left_alone() {
        let j = journal();
        j.append_intent(&intent("op1")).unwrap();
        let odd = "not json\n{\"schemaVersion\":2,\"kind\":\"outcome\",\"operationId\":\"op1\",\"ts\":\"x\",\"outcome\":\"committed\"}\n";
        append_raw(&j, odd);
        append_raw(&j, "{\"schemaVersion\":1,\"kind\":\"outc");
        j.append_intent(&intent("op2")).unwrap();
        assert_eq!(pending(&j), ["op1", "op2"]);
        let text = fs::read_to_string(&j.path).unwrap();
        assert!(text.contains(odd));
        assert_eq!(text.lines().count(), 4);
    }

    #[test]
    fn ts49_a_symlink_is_refused_and_its_target_left_alone() {
        let base = temp_dir();
        fs::create_dir_all(base.join("real")).unwrap();
        let target = base.join("real/unlock-journal.jsonl");
        fs::write(&target, "mine\n").unwrap();

        let linked_file = base.join("own/unlock-journal.jsonl");
        fs::create_dir_all(linked_file.parent().unwrap()).unwrap();
        symlink(&target, &linked_file).unwrap();
        symlink(base.join("real"), base.join("linked")).unwrap();
        for path in [linked_file, base.join("linked/unlock-journal.jsonl")] {
            let j = UnlockJournal::new(path);
            assert!(j.append_intent(&intent("op1")).is_err());
            assert!(j.pending(&space()).is_err());
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine\n");
    }

    #[test]
    fn a_loosened_file_is_made_owner_only_again() {
        let j = journal();
        j.append_intent(&intent("op1")).unwrap();
        fs::set_permissions(&j.path, fs::Permissions::from_mode(0o644)).unwrap();
        j.append_intent(&intent("op2")).unwrap();
        let mode = fs::metadata(&j.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
