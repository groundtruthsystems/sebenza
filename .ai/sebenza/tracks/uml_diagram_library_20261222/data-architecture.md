# Data Architecture — UML diagrams and component library

[Design](./design.md)

## Narrative

The only new store is the library: one JSON file per entry, `~/.ai/sebenza/diagram-library/<id>.json`, with no index file.

A **revision** is a SHA-1 of an entry's fields except its timestamps, computed on read, so hand edits change it too. Edit and delete must send it. A second hash, the **values revision**, covers only what is copied into diagrams: name, stereotype and properties. Both hash compact JSON with sorted keys; the values revision keeps its form across format versions, because notes store it. A placed copy stores it, and is marked "update available" when the entry's differs. Accept copies the values and values revision; keep records only the new values revision.

The note is the source of truth for its diagram. Mermaid text holds element ids, UML types, stereotypes, labels, containment and connections. An `element` line exists only for an element with properties or a component link; the existing `kind` and `layout` (positions and sizes) lines are reused:

```text
%% sebenza:kind deployment
%% sebenza:format 1
%% sebenza:layout {"pbx":[40,60,280,180]}
%% sebenza:element pbx {"properties":["site: Demo"],"component":{"id":"...","valuesRevision":"..."}}
```

They are validated on read. A newer format or a bad line opens source mode, rewriting nothing; lines for absent elements are ignored. `%` is JSON-escaped so values cannot form a Mermaid directive. Properties become a list of `key: value` strings, which the content scan recognises. The shared note scan checks every text note as written and with entity codes and `\u0025` decoded, whatever its type, and `update_note_as` rescans on any retype to `uml`, so adding, replacing, retyping and history withholding all find `MRN #12345`.

The same limits apply to an element on the canvas: one validator runs when typing, placing, accepting and before saving, so a saved diagram never reopens in source mode for its values.

| Field | Rule and limit |
|---|---|
| `schemaVersion` | Format version, `1`; any field change raises it |
| `id` | ULID (sortable random id); must match the filename |
| `name` (element label) | One line, 120 characters; required in the library. Notes, guards and protocols: 500 |
| `umlType` | A savable type from the [mapping table](./application-architecture.md#component-type-mapping); fixed once created |
| `stereotype` | One line, 40 characters, without `«`, `»` or `,` |
| `description` | 1,000 characters |
| `tags` | 10, each 40 characters, deduplicated ignoring case |
| `properties` | String map: 20 entries, key 40 without `:`, value 200 characters, one line each |
| `createdAt`, `updatedAt` | UTC timestamps, outside the revision |
| Whole store | 64 KiB per file; 2,000 entries, then 409 `library_full` |

| Condition | Handling |
|---|---|
| Write | Under an exclusive lock on `.lock`, shared between processes: check revision and name, write a temporary file, sync, rename. Reads take no lock |
| Unparseable, oversized, over limits, unknown field, newer version, id mismatch or symlink | Listed separately as unreadable, with id and reason; never rewritten or deleted; other entries still work |
| Copy of an unreadable entry | Shown as unavailable, not unlinked |
| Duplicate name from a hand edit | Both listed and flagged; the next save must rename |

## Diagram

```mermaid
flowchart LR
  op([Operator]) -->|save, edit, delete| api["Daemon checks<br/>limits, scan, name, revision"]
  api --> lib[("Library: id.json<br/>source of truth, all solutions")]
  lib -->|"place: copy values + id + values revision"| note["uml note<br/>source of truth for its diagram"]
  lib -.->|compare values revision| note
  note -->|save element| api
  note --> hist[("events.jsonl<br/>superseded note versions")]
  note --> role["Role agent reads text"]
  note -->|item converted| wt[("Worktree inbox-notes.json")]
  role --> llm["Model provider"]
  wt --> llm
```

## Decisions

- One file per component: one bad file cannot break the library, and no index can drift.
- Content hashes, not counters: they stay correct after hand edits, and nothing extra is stored in the entry.
- Names are unique per `umlType`, comparing trimmed, space-collapsed, lower-cased text, under the library lock.
- Lock with the standard library's `File::lock`, as `tracks_projection.rs` already does; that needs Rust 1.89, so tech-stack.md's stated 1.85 minimum is corrected.
- Delete removes the file, with no history or tombstone; retention is otherwise indefinite, and audit logs record ids and revisions only.

## Risks

- Deleting a component does not erase its text from placed copies or note history.
- Hand editors ignore the lock, so an edit made during a daemon save can be lost.
- The content scan only recognises some secret and PHI shapes; anything it misses spreads with each placement.
- A library restored or copied without matching notes leaves links unlinked or flagged; no backup is provided.
- Fully filled elements can reach the 128 KiB note cap early; the save is then refused.

## Classification

PHI is protected health information; PII is personally identifiable information. The feature requires neither, nor any secret, but all free text can contain them. Library writes therefore get the same content scan and confirmation as note writes. Folder mode is `0700`, files `0600`; nothing is encrypted at rest.

| Data element | Class | Retention and notes |
|---|---|---|
| Component name, stereotype, description, tags, property keys and values | Confidential; may contain PHI/PII or secrets (hostnames, addresses, connection strings) | Until deleted; visible from every solution; scanned |
| Unreadable and leftover temporary files | Same as above | Unreadable stay until the operator removes them; temporary ones are removed at the next write |
| `uml` note body, including comments | Confidential; may contain PHI/PII or secrets | Life of the item; scanned |
| Worktree copy (`inbox-notes.json`) | Same as the note | Until the worktree is removed; not updated by deletes |
| Superseded note versions | Same as the note | As for other notes; existing withholding and redaction apply |
| Search text | Confidential | Not stored or logged |
| Ids, revisions, `umlType`, timestamps | Internal | Carry no personal data |
