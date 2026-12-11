# Data Architecture — BPMN diagram notes ([design](./design.md))

## Narrative
A diagram is one more `InboxNote` (type `diagram`) in the item's single draft, `<ULID>.md`. That draft is the only source of truth for current content. `NOTES_SCHEMA_VERSION` is unchanged, because `is_valid_type` already accepts new type slugs.

**Storage format.** `note_codec::escape_body` escapes only column-0 lines that begin `<!-- sebenza:note`, so BPMN comments and multi-line XML pass through byte-identically. Before validation and hashing, the daemon normalises CRLF and lone CR to LF, as an XML parser does, so AC-04 compares normalised XML.

**History (new, Q1).** Under the item lock, every replace or delete first makes a *durable* append (fsync) of a `note_version` event to `<ULID>.events.jsonl`, then writes the draft. If the append fails, the write aborts. A write that leaves the note byte-equal is a no-op: no event and no draft write. Every write gets a `write_id`. Its events record it and `prev_write`, the draft's last committed write id. The draft front matter gains `last_note_write` and `note_generations`, written in the same temp-file-then-rename as the body, so the commit and the content cannot diverge. *Committed* entries are those on the chain walked back from `last_note_write` through `prev_write`; anything else is a failed attempt. This holds after restart, and for deleting the last note (the recreated `n1` gets a new generation). The list, fetch and deleted routes show committed entries only, so a failed draft write or a partly appended `save_body` exposes nothing. Uncommitted entries stay in the log, unlisted. Before appending, a log whose last byte is not a newline first gets one, so a torn tail is never joined to the new line. Which superseded bodies are kept is set out under *Confirmed and withheld content* below. The version number is the note's last version plus one, found by a streaming scan that checks each line's `type` before parsing any body. A torn final line is skipped. Delete writes a final version with `kind: deleted`, which ends the note's generation; a reused id starts the next one. In `save_body`, the scan covers changed notes only.

**Confirmed and withheld content (Q7 = B, operator decision 2026-12-11).** A replaced or deleted body is kept in history only if its sha256 matches the sha256 of content the operator confirmed on an earlier committed write of the same note. Any other superseded body or title that hits the scan is *withheld*. A withheld version still writes its `note_version` event, with the version number, note id, `note_hash`, `sha256`, actor (`author`, `caller`), `ts`, `withheld: true` and `withheld_reason: "sensitive_content"`, but no body (and the title becomes `[withheld]` if the title hit). Version numbers therefore stay contiguous. `GET …/versions` lists it with `withheld: true` and its reason. `GET …/versions/{n}` returns 200 with `status: "withheld"`, the reason and `body: null`; a kept version has `status: "kept"`. Cleanup is never blocked, and unconfirmed sensitive text is never copied into history. This covers bodies written before the scan existed and bodies that reach the draft outside the pipeline, such as an external editor.
- *Confirmed replace.* Its version event records `sensitive_confirmed`, the scan categories and `confirmed_sha256`: the sha256 of the note as the write saved it.
- *Confirmed add.* An add supersedes nothing, so it writes a version *marker* instead: a `note_version` line with `kind: "confirmed"`, version 0, the note id, the saved content's `sha256` and `confirmed_sha256`, the scan categories, the actor and `ts`. It has no title and no body (the body is in the draft). A note that a confirmed whole-body save adds gets a marker the same way. When the note is later replaced, its body is kept exactly as for a confirmed replace.
- The marker goes in the same append as the write's other events, under the same item lock and `write_id`/`prev_write`. Like any entry, it counts only if it is on the commit chain, so a marker from a write whose draft write failed confirms nothing. Markers are not versions: they are never listed or fetched, never numbered, and never shown as deleted notes. Folds skip them as they skip every `note_version` line.
- A confirmation covers only that note and exactly those bytes. Other bytes on the same note, or the same bytes on another note, are withheld if they hit the scan. The decision reads only the committed events in `events.jsonl`, never the audit or tracing log. Only the operator credential can confirm; role proposals never can. The audit records the category and note id, never the matched text.
- Lines from earlier builds that recorded a SHA-1 `confirmed_hash` are still honoured; new lines never write it.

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
    +String kind  %% replaced | deleted | confirmed (marker, version 0, no body)
    +bool withheld  %% no body: unconfirmed scan hit
    +String withheld_reason  %% sensitive_content
    +String confirmed_sha256  %% content the operator confirmed
    +String[] sensitive_categories  %% never the matched text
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
- Retention matches the item's lifetime. There is no purge in v1. The save-time scan keeps secrets and PHI out unless the operator confirms; a confirmed write's event records `sensitive_confirmed`, the category and `confirmed_sha256`, and a confirmed add writes a marker (Q7).
- A superseded body is kept only if its sha256 matches confirmed content; any other scan hit is withheld with a reason, its event and number kept (Q7 = B, operator decision 2026-12-11).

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
| `note_version.body` | Same class as the body, and outlives deletion of the note | Same handling; erased only by deleting the item. Present only for content that did not hit the scan or that the operator confirmed |
| `confirmed` marker (`kind: confirmed`) | Internal: note id, hashes, categories, actor, time | No title, no body; erased with the item |
| Note id, type, title | Internal; title is free text of at most 120 chars | Existing handling |
| Hashes, version, kind | Internal | Ordering and integrity |
| `caller`, `ts` | Internal. `caller` is self-declared, recorded but never trusted | Existing handling |
| Request payload (JSON) | Transient copy of the body | Never persisted or logged |
