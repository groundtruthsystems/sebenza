# Data Architecture — BPMN diagram notes ([design](./design.md))

## Narrative
A diagram is one more `InboxNote` (type `diagram`) in the item's single draft, `<ULID>.md`. That draft is the only source of truth for current content. `NOTES_SCHEMA_VERSION` is unchanged, because `is_valid_type` already accepts new type slugs.

**Storage format.** `note_codec::escape_body` escapes only column-0 lines that begin `<!-- sebenza:note`, so BPMN comments and multi-line XML pass through byte-identically. Before validation and hashing, the daemon normalises CRLF and lone CR to LF, as an XML parser does, so AC-04 compares normalised XML.

**History (new, Q1).** Under the item lock, every replace or delete first makes a *durable* append (fsync) of a `note_version` event to `<ULID>.events.jsonl`, then writes the draft. If the append fails, the write aborts. A write that leaves the note byte-equal is a no-op: no event and no draft write. Every write gets a `write_id`. Its events record it and `prev_write`, the draft's last committed write id. The draft front matter gains `last_note_write` and `note_generations`, written in the same temp-file-then-rename as the body, so the commit and the content cannot diverge. *Committed* entries are those on the chain walked back from `last_note_write` through `prev_write`; anything else is a failed attempt. This holds after restart, and for deleting the last note (the recreated `n1` gets a new generation). The list, fetch and deleted routes show committed entries only, so a failed draft write or a partly appended `save_body` exposes nothing. Uncommitted entries stay in the log, unlisted. Before appending, a log whose last byte is not a newline first gets one, so a torn tail is never joined to the new line. If a superseded body (written before the scan existed) hits the Q7 scan, the event keeps its hashes and sets `withheld: true` with no body. Cleanup is never blocked, and the sensitive text is not copied into history. The version number is the note's last version plus one, found by a streaming scan that checks each line's `type` before parsing any body. A torn final line is skipped. Delete writes a final version with `kind: deleted`, which ends the note's generation; a reused id starts the next one. In `save_body`, the scan covers changed notes only.

The first data task checks that older binaries keep unknown front-matter keys when they rewrite a draft.

**Lifetime.** Versions persist after a note is deleted and live as long as the item. Deleting the item removes `events.jsonl`, and that is the only purge (Q7).

## Diagram
```mermaid
classDiagram
  class InboxItem {
    +ULID id
    +String body_hash  %% revision
  }
  class InboxNote {
    +String id
    +String note_type  %% diagram is new
    +String title
    +String body  %% XML, cap 128 KiB diagram / 16 KiB other
    +hash() SHA1  %% over type\ntitle\nbody
  }
  class NoteVersionEvent {
    <<InboxEvent kind note_version>>
    +String note_id
    +String note_type
    +String title
    +u32 version  %% last + 1
    +String body  %% superseded body, may hold PII
    +String note_hash  %% SHA-1, = audit hash_before
    +String sha256  %% same bytes, lowercase hex
    +String kind  %% replaced | deleted
  }
  class RoleBudget {
    +String role
    +u64 context_window
    +u64 max_output
  }
  class RolePrompt
  InboxItem "1" *-- "1..*" InboxNote : draft .md
  InboxItem "1" *-- "0..*" NoteVersionEvent : events.jsonl
  InboxNote "1" --> "0..*" NoteVersionEvent : append before write
  RoleBudget ..> RolePrompt : admission bound
  InboxNote ..> RolePrompt : latest only, fenced
```

Actor and time are the event envelope's `caller` and `ts`. They are not repeated in the payload.

## Decisions
- A diagram is an `InboxNote` type: no sidecar and no second copy.
- The `note_version` append is durable and happens before the draft write. Delete records the final body.
- Every write path records versions, including `save_body` (diffed per note) and `apply_proposal`.
- Older binaries tolerate the new event kind through `InboxEventKind::Unknown`, so no schema bump is needed.
- Retention matches the item's lifetime. There is no purge in v1. The save-time scan keeps secrets and PHI out unless the operator confirms; a confirmed write's event records `sensitive_confirmed` and the category (Q7).

## Risks
- An edit-heavy item grows `events.jsonl` by up to 128 KiB per replace.
- Existing folds must skip `note_version` without loading bodies. A tolerance test covers this.
- Version events hold full note text, which the hash-only audit never did. They stay as safe as the scan that keeps sensitive content out.
- A crash can leave a duplicate version. It is visible to readers and harmless.
- SHA-1 and SHA-256 detect accidental change only. They do not stop an attacker who can write the log.

## Classification
| Entity / field | Class | Handling |
|---|---|---|
| Diagram body (labels, documentation) | Confidential process detail. Free-text labels could carry PII or PHI | The scan refuses the save on a hit unless the operator confirms (Q7). Local only, never logged |
| `note_version.body` | Same class as the body, and outlives deletion of the note | Same handling; erased only by deleting the item |
| Note id, type, title | Internal; title is free text of at most 120 chars | Existing handling |
| Hashes, version, kind | Internal | Ordering and integrity |
| `caller`, `ts` | Internal. `caller` is self-declared, recorded but never trusted | Existing handling |
| Request payload (JSON) | Transient copy of the body | Never persisted or logged |
