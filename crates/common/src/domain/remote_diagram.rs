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
        write!(f, "{}.{}", self.generation, self.metageneration)
    }
}

impl FromStr for Version {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (generation, metageneration) = text.split_once('.').ok_or(())?;
        Ok(Version {
            generation: generation.parse().map_err(|_| ())?,
            metageneration: metageneration.parse().map_err(|_| ())?,
        })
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
        match self.prefix.is_empty() {
            true => "diagrams/".to_string(),
            false => format!("{}/diagrams/", self.prefix),
        }
    }

    /// The object that holds diagram `id`.
    pub fn object_name(&self, id: &str) -> String {
        format!("{}{id}.json", self.folder())
    }

    /// The diagram id in an object's name, unless the object is misnamed.
    pub fn id_of(&self, object_name: &str) -> Option<String> {
        object_name
            .strip_prefix(&self.folder())?
            .strip_suffix(".json")
            .filter(|id| is_ulid(id))
            .map(str::to_string)
    }

    /// A short name for this bucket and prefix. Clients send it back, so a
    /// daemon whose settings changed cannot write somewhere else unnoticed.
    pub fn tag(&self) -> String {
        let mut tag = sha256_hex(&format!("{}\0{}", self.bucket, self.prefix));
        tag.truncate(16);
        tag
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
        LockToken {
            space: space.tag(),
            secret,
        }
    }

    /// Whether this token was made for `space`.
    pub fn is_for(&self, space: &Space) -> bool {
        self.space == space.tag()
    }

    /// What the object stores instead of the token.
    pub fn hash(&self) -> String {
        sha256_hex(&self.reveal())
    }

    /// The token as its holder sends it. Never log or store it in the bucket.
    pub fn reveal(&self) -> String {
        format!("{}.{}", self.space, self.secret)
    }
}

impl fmt::Debug for LockToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LockToken(redacted)")
    }
}

impl FromStr for LockToken {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (space, secret) = text.split_once('.').ok_or(())?;
        match is_lower_hex(space, 16) && is_lower_hex(secret, 64) {
            true => Ok(LockToken {
                space: space.to_string(),
                secret: secret.to_string(),
            }),
            false => Err(()),
        }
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
        f.debug_struct("Lock")
            .field("lock_id", &self.lock_id)
            .field("holder", &self.holder)
            .field("started_at", &self.started_at)
            .finish_non_exhaustive()
    }
}

/// Who holds a lock, as anyone may see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub lock_id: String,
    /// A label, not a verified identity.
    pub label: String,
    pub started_at: String,
}

impl Lock {
    /// The lock without its token's hash.
    pub fn holder(&self) -> Holder {
        Holder {
            lock_id: self.lock_id.clone(),
            label: self.holder.clone(),
            started_at: self.started_at.clone(),
        }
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
    let has_lock_key = LOCK_KEYS.iter().any(|key| metadata.contains_key(*key));
    match format_of(metadata) {
        Format::Newer => Err(NewerFormat),
        Format::Invalid => Ok(LockState::Malformed),
        Format::Absent if has_lock_key => Ok(LockState::Malformed),
        Format::Absent => Ok(LockState::Unlocked),
        Format::Known if !has_lock_key => Ok(LockState::Unlocked),
        Format::Known => Ok(match read_lock(metadata) {
            Some(lock) => LockState::Locked(lock),
            None => LockState::Malformed,
        }),
    }
}

enum Format {
    Absent,
    Known,
    Newer,
    Invalid,
}

fn format_of(metadata: &Metadata) -> Format {
    let Some(text) = metadata.get(FORMAT) else {
        return Format::Absent;
    };
    let is_number = text.bytes().all(|b| b.is_ascii_digit()) && !text.starts_with('0');
    match text.parse::<u64>() {
        Ok(REMOTE_FORMAT) if is_number => Format::Known,
        // Digits too long for a u64 are still a later format.
        _ if is_number && !text.is_empty() => Format::Newer,
        _ => Format::Invalid,
    }
}

fn read_lock(metadata: &Metadata) -> Option<Lock> {
    let field = |key: &str| metadata.get(key).cloned();
    let lock = Lock {
        lock_id: field(LOCK_ID)?,
        token_sha256: field(LOCK_TOKEN)?,
        holder: field(LOCK_HOLDER)?,
        started_at: field(LOCK_STARTED)?,
    };
    let valid = is_ulid(&lock.lock_id)
        && is_lower_hex(&lock.token_sha256, 64)
        && (1..=MAX_HOLDER_BYTES).contains(&lock.holder.len())
        && !lock.holder.chars().any(is_unsafe_char)
        && lock.started_at.ends_with('Z')
        && DateTime::parse_from_rfc3339(&lock.started_at).is_ok();
    valid.then_some(lock)
}

/// The metadata of a new, unlocked diagram.
pub fn for_new(save_id: &str) -> Metadata {
    Metadata::from([
        (FORMAT.to_string(), REMOTE_FORMAT.to_string()),
        (SAVE_ID.to_string(), save_id.to_string()),
    ])
}

/// `metadata` with `lock` added.
pub fn with_lock(metadata: &Metadata, lock: &Lock) -> Metadata {
    let mut changed = metadata.clone();
    for (key, value) in [
        (FORMAT, &REMOTE_FORMAT.to_string()),
        (LOCK_ID, &lock.lock_id),
        (LOCK_TOKEN, &lock.token_sha256),
        (LOCK_HOLDER, &lock.holder),
        (LOCK_STARTED, &lock.started_at),
    ] {
        changed.insert(key.to_string(), value.clone());
    }
    changed
}

/// `metadata` without its lock, whole or damaged.
pub fn without_lock(metadata: &Metadata) -> Metadata {
    let mut changed = metadata.clone();
    for key in LOCK_KEYS {
        changed.remove(key);
    }
    changed.insert(FORMAT.to_string(), REMOTE_FORMAT.to_string());
    changed
}

/// `metadata` naming the save that wrote the content sent with it.
pub fn with_save(metadata: &Metadata, save_id: &str) -> Metadata {
    let mut changed = metadata.clone();
    changed.insert(SAVE_ID.to_string(), save_id.to_string());
    changed
}

/// `metadata` without its lock, remembering the force unlock that did it.
pub fn with_force_unlock(metadata: &Metadata, operation_id: &str) -> Metadata {
    let mut changed = without_lock(metadata);
    let ids = unlock_ids(metadata).and(operation_id);
    changed.insert(UNLOCK_IDS.to_string(), ids);
    changed
}

/// The lock id as stored, even when the rest of the lock is damaged.
pub fn stored_lock_id(metadata: &Metadata) -> Option<&str> {
    metadata.get(LOCK_ID).map(String::as_str)
}

/// The save that wrote the content.
pub fn save_id(metadata: &Metadata) -> Option<&str> {
    metadata.get(SAVE_ID).map(String::as_str)
}

/// The force unlocks an object remembers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockIds {
    ids: Vec<String>,
    whole: bool,
}

/// The force unlocks in `metadata`.
pub fn unlock_ids(metadata: &Metadata) -> UnlockIds {
    let entries: Vec<&str> = match metadata.get(UNLOCK_IDS) {
        None => Vec::new(),
        Some(text) => text.split(',').collect(),
    };
    let ids: Vec<String> = entries
        .iter()
        .filter(|e| is_ulid(e))
        .map(|e| e.to_string())
        .collect();
    let whole = ids.len() == entries.len() && ids.len() <= MAX_UNLOCK_IDS;
    UnlockIds { ids, whole }
}

impl UnlockIds {
    /// Whether operation `id` took effect.
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|known| known == id)
    }

    /// Whether an id missing here never took effect: the list is undamaged
    /// and has never been full enough to drop one.
    pub fn is_complete(&self) -> bool {
        self.whole && self.ids.len() < MAX_UNLOCK_IDS
    }

    /// The stored list with `id` added and the oldest dropped.
    fn and(&self, id: &str) -> String {
        let oldest = (self.ids.len() + 1).saturating_sub(MAX_UNLOCK_IDS);
        let marker = (!self.whole).then_some(DAMAGED);
        let kept = self.ids[oldest..].iter().map(String::as_str);
        marker
            .into_iter()
            .chain(kept)
            .chain([id])
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// How a lock names its holder: the display name and the machine, or the
/// machine alone. Characters that could disguise the text are dropped, and a
/// long name is cut before the machine is.
pub fn holder_label(display_name: &str, machine: &str) -> String {
    let machine = match plain(machine, MAX_HOLDER_BYTES / 2) {
        name if name.is_empty() => "unknown machine".to_string(),
        name => name,
    };
    let room = MAX_HOLDER_BYTES - machine.len() - " ()".len();
    match plain(display_name, room) {
        name if name.is_empty() => machine,
        name => format!("{name} ({machine})"),
    }
}

/// `text` without unsafe characters, trimmed and at most `max` bytes long.
fn plain(text: &str, max: usize) -> String {
    let safe: String = text.chars().filter(|c| !is_unsafe_char(*c)).collect();
    let safe = safe.trim();
    let mut end = safe.len().min(max);
    while !safe.is_char_boundary(end) {
        end -= 1;
    }
    safe[..end].trim_end().to_string()
}

/// Control, invisible format and bidirectional characters: they can hide or
/// reorder the text around them.
pub fn is_unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{0600}'..='\u{0605}' | '\u{061C}' | '\u{06DD}' | '\u{070F}'
            | '\u{0890}'..='\u{0891}' | '\u{08E2}' | '\u{180E}' | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}' | '\u{110BD}' | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}' | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}' | '\u{E0001}' | '\u{E0020}'..='\u{E007F}')
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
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
