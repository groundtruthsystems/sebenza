//! How a remote diagram is kept in a bucket (track
//! `remote_diagram_storage_20261228`): object names, the lock and write
//! evidence in an object's custom metadata, and lock tokens.
//!
//! Google Cloud Storage replaces custom metadata on every content write, so
//! each change here takes the whole map as it was read and returns the whole
//! map to send, with only its own keys changed. Unknown keys are kept.

use crate::domain::solution::sha256_hex;
use crate::util::id::is_ulid;
use chrono::DateTime;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// The newest metadata format this binary reads, and the one it writes.
pub const REMOTE_FORMAT: u64 = 1;
/// How many force-unlock ids an object remembers.
pub const MAX_UNLOCK_IDS: usize = 10;
/// Longest stored holder label, in UTF-8 bytes.
pub const MAX_HOLDER_BYTES: usize = 200;

const FORMAT: &str = "sebenza-format";
const LOCK_ID: &str = "sebenza-lock-id";
const LOCK_TOKEN: &str = "sebenza-lock-token-sha256";
const LOCK_HOLDER: &str = "sebenza-lock-holder";
const LOCK_STARTED: &str = "sebenza-lock-started-at";
const SAVE_ID: &str = "sebenza-save-id";
const UNLOCK_IDS: &str = "sebenza-unlock-ids";
const LOCK_KEYS: [&str; 4] = [LOCK_ID, LOCK_TOKEN, LOCK_HOLDER, LOCK_STARTED];
/// Kept in a damaged unlock list, so the list never reads as whole again.
const DAMAGED: &str = "damaged";

/// An object's custom metadata.
pub type Metadata = BTreeMap<String, String>;

/// The exact state of an object: every write names the one it read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    /// Changes with the content.
    pub generation: i64,
    /// Changes with the metadata; starts again at 1 with each generation.
    pub metageneration: i64,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        todo!()
    }
}

/// Where the remote diagrams are: a bucket and an optional prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub bucket: String,
    /// Without a slash at either end; empty for none.
    pub prefix: String,
}

impl Space {
    /// The start of every diagram's object name.
    pub fn folder(&self) -> String {
        todo!()
    }

    /// The object that holds diagram `id`.
    pub fn object_name(&self, id: &str) -> String {
        todo!()
    }

    /// The diagram id in an object's name, unless the object is misnamed.
    pub fn id_of(&self, object_name: &str) -> Option<String> {
        todo!()
    }

    /// A short name for this bucket and prefix. Clients send it back, so a
    /// daemon whose settings changed cannot write somewhere else unnoticed.
    pub fn tag(&self) -> String {
        todo!()
    }
}

/// The secret that proves who holds a lock: `<space tag>.<64 hex digits>`.
#[derive(Clone, PartialEq, Eq)]
pub struct LockToken {
    space: String,
    secret: String,
}

impl LockToken {
    /// A token for `space` around `secret`, 64 random hex digits.
    pub fn new(space: &Space, secret: String) -> Self {
        todo!()
    }

    /// Whether this token was made for `space`.
    pub fn is_for(&self, space: &Space) -> bool {
        todo!()
    }

    /// What the object stores instead of the token.
    pub fn hash(&self) -> String {
        todo!()
    }

    /// The token as its holder sends it. Never log or store it in the bucket.
    pub fn reveal(&self) -> String {
        todo!()
    }
}

impl fmt::Debug for LockToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

impl FromStr for LockToken {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        todo!()
    }
}

/// A lock as an object stores it.
#[derive(Clone, PartialEq, Eq)]
pub struct Lock {
    /// Public: names this lock without proving who holds it.
    pub lock_id: String,
    pub token_sha256: String,
    /// A label, not a verified identity.
    pub holder: String,
    pub started_at: String,
}

impl fmt::Debug for Lock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!()
    }
}

/// What an object's metadata says about its lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockState {
    Unlocked,
    Locked(Lock),
    /// Lock data that is incomplete or invalid. It blocks editing like a
    /// lock, and only a force unlock clears it.
    Malformed,
}

/// The object was written in a format this binary does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewerFormat;

/// The lock in `metadata`.
pub fn lock_state(metadata: &Metadata) -> Result<LockState, NewerFormat> {
    todo!()
}

enum Format {
    Absent,
    Known,
    Newer,
    Invalid,
}

fn format_of(metadata: &Metadata) -> Format {
    todo!()
}

fn read_lock(metadata: &Metadata) -> Option<Lock> {
    todo!()
}

/// The metadata of a new, unlocked diagram.
pub fn for_new(save_id: &str) -> Metadata {
    todo!()
}

/// `metadata` with `lock` added.
pub fn with_lock(metadata: &Metadata, lock: &Lock) -> Metadata {
    todo!()
}

/// `metadata` without its lock, whole or damaged.
pub fn without_lock(metadata: &Metadata) -> Metadata {
    todo!()
}

/// `metadata` naming the save that wrote the content sent with it.
pub fn with_save(metadata: &Metadata, save_id: &str) -> Metadata {
    todo!()
}

/// `metadata` without its lock, remembering the force unlock that did it.
pub fn with_force_unlock(metadata: &Metadata, operation_id: &str) -> Metadata {
    todo!()
}

/// The save that wrote the content.
pub fn save_id(metadata: &Metadata) -> Option<&str> {
    todo!()
}

/// The force unlocks an object remembers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockIds {
    ids: Vec<String>,
    whole: bool,
}

/// The force unlocks in `metadata`.
pub fn unlock_ids(metadata: &Metadata) -> UnlockIds {
    todo!()
}

impl UnlockIds {
    /// Whether operation `id` took effect.
    pub fn contains(&self, id: &str) -> bool {
        todo!()
    }

    /// Whether an id missing here never took effect: the list is undamaged
    /// and has never been full enough to drop one.
    pub fn is_complete(&self) -> bool {
        todo!()
    }

    /// The stored list with `id` added and the oldest dropped.
    fn and(&self, id: &str) -> String {
        todo!()
    }
}

/// How a lock names its holder: the display name and the machine, or the
/// machine alone. Characters that could disguise the text are dropped, and a
/// long name is cut before the machine is.
pub fn holder_label(display_name: &str, machine: &str) -> String {
    todo!()
}

/// `text` without unsafe characters, trimmed and at most `max` bytes long.
fn plain(text: &str, max: usize) -> String {
    todo!()
}

/// Control, invisible format and bidirectional characters: they can hide or
/// reorder the text around them.
pub fn is_unsafe_char(c: char) -> bool {
    todo!()
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::id::random_ulid;

    const ID: &str = "01K0000000000000000000000A";
    const LOCK: &str = "01K0000000000000000000000B";
    const SAVE: &str = "01K0000000000000000000000C";

    fn space(prefix: &str) -> Space {
        Space {
            bucket: "synthetic-bucket".into(),
            prefix: prefix.into(),
        }
    }

    fn lock() -> Lock {
        Lock {
            lock_id: LOCK.into(),
            token_sha256: "a".repeat(64),
            holder: "Ada (loom)".into(),
            started_at: "2026-12-28T10:00:00Z".into(),
        }
    }

    fn locked() -> Metadata {
        with_lock(&for_new(SAVE), &lock())
    }

    fn map(pairs: &[(&str, &str)]) -> Metadata {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn ts69_object_names_match_the_shared_format_and_keep_prefixes_apart() {
        let (bare, team) = (space(""), space("team/a"));
        assert_eq!(bare.object_name(ID), format!("diagrams/{ID}.json"));
        assert_eq!(team.object_name(ID), format!("team/a/diagrams/{ID}.json"));
        assert_eq!(team.id_of(&team.object_name(ID)).as_deref(), Some(ID));
        assert_eq!(bare.id_of(&team.object_name(ID)), None);
        assert_eq!(bare.id_of("diagrams/notes.json"), None);
        assert_eq!(bare.id_of(&format!("diagrams/x/{ID}.json")), None);
        assert_eq!(bare.tag(), "1905a45b4cfea77d");
        assert_ne!(bare.tag(), team.tag());
    }

    #[test]
    fn ts69_metadata_keys_match_the_shared_format() {
        assert_eq!(
            with_force_unlock(&locked(), ID),
            map(&[
                ("sebenza-format", "1"),
                ("sebenza-save-id", SAVE),
                ("sebenza-unlock-ids", ID),
            ])
        );
        assert_eq!(
            locked(),
            map(&[
                ("sebenza-format", "1"),
                ("sebenza-lock-holder", "Ada (loom)"),
                ("sebenza-lock-id", LOCK),
                ("sebenza-lock-started-at", "2026-12-28T10:00:00Z"),
                ("sebenza-lock-token-sha256", &"a".repeat(64)),
                ("sebenza-save-id", SAVE),
            ])
        );
    }

    #[test]
    fn a_lock_round_trips_and_every_change_keeps_the_other_keys() {
        let mut before = for_new(SAVE);
        before.insert("someone-elses".into(), "kept".into());
        assert_eq!(lock_state(&before), Ok(LockState::Unlocked));
        let held = with_lock(&before, &lock());
        assert_eq!(lock_state(&held), Ok(LockState::Locked(lock())));
        let saved = with_save(&held, ID);
        assert_eq!(lock_state(&saved), Ok(LockState::Locked(lock())));
        assert_eq!(save_id(&saved), Some(ID));
        assert_eq!(without_lock(&held), before);
        assert_eq!(with_force_unlock(&held, ID)["someone-elses"], "kept");
    }

    #[test]
    fn metadata_without_any_of_our_keys_is_unlocked() {
        assert_eq!(lock_state(&Metadata::new()), Ok(LockState::Unlocked));
        let foreign = map(&[("someone-elses", "x")]);
        assert_eq!(lock_state(&foreign), Ok(LockState::Unlocked));
    }

    #[test]
    fn incomplete_or_invalid_lock_data_is_malformed_and_can_be_cleared() {
        let long = "x".repeat(MAX_HOLDER_BYTES + 1);
        let mut cases: Vec<Metadata> = LOCK_KEYS
            .iter()
            .map(|key| {
                let mut m = locked();
                m.remove(*key);
                m
            })
            .collect();
        for (key, value) in [
            (LOCK_ID, "nope"),
            (LOCK_TOKEN, "ABC"),
            (LOCK_HOLDER, ""),
            (LOCK_HOLDER, &long),
            (LOCK_HOLDER, "a\nb"),
            (LOCK_HOLDER, "a\u{202E}b"),
            (LOCK_STARTED, "yesterday"),
            (LOCK_STARTED, "2026-12-28T10:00:00+02:00"),
            (FORMAT, "x"),
            (FORMAT, ""),
            (FORMAT, "0"),
            (FORMAT, "01"),
        ] {
            let mut m = locked();
            m.insert(key.into(), value.into());
            cases.push(m);
        }
        let mut without_format = locked();
        without_format.remove(FORMAT);
        cases.push(without_format);
        for case in cases {
            assert_eq!(lock_state(&case), Ok(LockState::Malformed), "{case:?}");
            let cleared = with_force_unlock(&case, ID);
            assert_eq!(lock_state(&cleared), Ok(LockState::Unlocked), "{case:?}");
        }
    }

    #[test]
    fn a_later_format_is_not_interpreted() {
        for format in ["2", "99999999999999999999999999"] {
            let mut m = locked();
            m.insert(FORMAT.into(), format.into());
            assert_eq!(lock_state(&m), Err(NewerFormat));
        }
    }

    #[test]
    fn ts69_the_last_ten_force_unlocks_are_remembered() {
        let ids: Vec<String> = (0..11).map(|_| random_ulid()).collect();
        let mut m = for_new(SAVE);
        for (count, id) in ids.iter().enumerate() {
            assert_eq!(unlock_ids(&m).is_complete(), count < MAX_UNLOCK_IDS);
            m = with_force_unlock(&m, id);
        }
        let remembered = unlock_ids(&m);
        assert!(!remembered.contains(&ids[0]));
        assert!(ids[1..].iter().all(|id| remembered.contains(id)));
        assert_eq!(m[UNLOCK_IDS], ids[1..].join(","));
        assert!(
            !remembered.is_complete(),
            "a full list may have dropped one"
        );
    }

    #[test]
    fn a_damaged_unlock_list_finds_ids_but_never_becomes_complete() {
        let mut m = for_new(SAVE);
        m.insert(UNLOCK_IDS.into(), format!("{ID},garbage"));
        assert!(unlock_ids(&m).contains(ID));
        assert!(!unlock_ids(&m).is_complete());
        for _ in 0..30 {
            m = with_force_unlock(&m, &random_ulid());
            assert!(!unlock_ids(&m).is_complete());
        }
        let last = random_ulid();
        m = with_force_unlock(&m, &last);
        assert!(unlock_ids(&m).contains(&last));
        assert!(m[UNLOCK_IDS].len() < 400, "the list stays bounded");
    }

    #[test]
    fn a_token_names_its_space_and_never_shows_in_debug_output() {
        let secret = "ab".repeat(32);
        let token = LockToken::new(&space(""), secret.clone());
        assert!(token.is_for(&space("")));
        assert!(!token.is_for(&space("team")));
        assert_eq!(token.reveal().parse::<LockToken>(), Ok(token.clone()));
        assert_eq!(token.hash().len(), 64);
        assert!(!format!("{token:?}").contains(&secret));
        let stored = Lock {
            token_sha256: token.hash(),
            ..lock()
        };
        assert!(!format!("{stored:?}").contains(&token.hash()));
        for bad in ["", "abc", &secret, &format!("{}.short", "a".repeat(16))] {
            assert!(bad.parse::<LockToken>().is_err(), "{bad}");
        }
    }

    #[test]
    fn a_holder_label_is_always_valid_in_a_lock() {
        assert_eq!(holder_label("Ada", "loom"), "Ada (loom)");
        assert_eq!(holder_label(" ", "loom"), "loom");
        assert_eq!(holder_label("", ""), "unknown machine");
        assert_eq!(holder_label("A\u{202E}d\na", "lo\u{200B}om"), "Ada (loom)");
        for (name, machine) in [
            ("é".repeat(300), "m".repeat(300)),
            ("x".repeat(300), "loom".into()),
        ] {
            let holder = holder_label(&name, &machine);
            assert!(holder.len() <= MAX_HOLDER_BYTES, "{}", holder.len());
            assert!(holder.ends_with("m)"), "the machine survives: {holder}");
            let held = with_lock(&for_new(SAVE), &Lock { holder, ..lock() });
            assert!(matches!(lock_state(&held), Ok(LockState::Locked(_))));
        }
    }

    #[test]
    fn a_version_round_trips_as_text() {
        let version = Version {
            generation: 1735380000000001,
            metageneration: 3,
        };
        assert_eq!(version.to_string(), "1735380000000001.3");
        assert_eq!(version.to_string().parse(), Ok(version));
        assert!("7".parse::<Version>().is_err());
        assert!("a.b".parse::<Version>().is_err());
    }
}
