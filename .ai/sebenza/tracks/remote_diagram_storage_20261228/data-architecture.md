# Data Architecture: Remote shared diagram storage

Part of [design.md](./design.md).

## Narrative

The GCS object is the only source of truth for a remote diagram: its content holds the diagram, and its custom metadata holds the lock and the write evidence. Local files stay the source of truth for local diagrams. A copy starts an independent diagram with no link back.

The daemon keeps one in-memory cache: listing summaries (never bodies), keyed by bucket, object name and generation, at most 2,000 entries. It never holds lock state. Every listing takes a fresh object list, then downloads only the generations it has not seen, at most eight at a time. Opening a diagram reads metadata fresh, then content pinned to that generation. Failed reads are never cached.

Outside the bucket, the daemon keeps only the force-unlock journal, the sole record of who forced what. Clients keep lock tokens.

GCS replaces custom metadata on a content write. So every write, of content or metadata, sends the whole metadata map as read at the precondition version, with only its own keys changed. A save changes only `sebenza-save-id`.

## Formats

**Stored object**

| Item | Format and bound | Rule |
|---|---|---|
| Name | `<prefix>/diagrams/<ULID>.json`; no leading slash without a prefix | Other names under `diagrams/` are unusable, and their names are not echoed |
| Content | `SharedDiagram` JSON, schema 1, at most `MAX_FILE_BYTES` | Reported size checked before download, bytes counted while reading, compressed objects refused; `decode` on read, plus, when opening BPMN, the existing XML pre-pass, which refuses DOCTYPE, entities and XInclude |
| `sebenza-format` | Decimal; this daemon writes `1` | Above 1: unusable. Not a number: malformed |
| `sebenza-lock-id` | ULID | Lock key |
| `sebenza-lock-token-sha256` | 64 lowercase hex | Lock key |
| `sebenza-lock-holder` | Display name and machine, one line, 1 to 200 bytes, no control, format or bidirectional characters | Lock key. The writer strips those characters and truncates to fit |
| `sebenza-lock-started-at` | RFC 3339 UTC | Lock key |
| `sebenza-save-id` | ULID | New on every content write |
| `sebenza-unlock-ids` | Comma-separated ULIDs, last 10 | Absent means empty. To a damaged value, force unlock appends its id and never rewrites it as valid. Reconciliation finds an exact id even in a damaged value, but its "fewer than 10" rule needs every id valid |
| Other keys | Not interpreted | Preserved |

| State | Condition |
|---|---|
| Unlocked | No lock keys, and format `1` or absent |
| Locked | All four lock keys valid, format `1` |
| Malformed | Some but not all lock keys, any invalid, lock keys without a format, or a format that is neither `1` nor above 1. Force unlock removes the lock keys and writes format `1` |
| Unusable | Newer format, or content that is oversized, compressed, or fails `decode` or the pre-pass. Listed with a reason. Open, save and delete return `diagram_unusable`; so do lock, release and force unlock when the format is newer, the only fault visible without reading content |

**Listing**

| Field | Source |
|---|---|
| Type, title, description, tags, created and updated time | Content summary; not the object's own update time, which lock changes move |
| Lock state, `lockVersion`, `lockId`, holder, start time | This listing's metadata |
| Unusable objects | Separate `unreadable` list of id and reason, as for local |
| Limits | Reads at most 2,000 objects and says so if there are more; creates are refused with `space_full` at 500, a soft limit because two machines may both pass it |

**Journal**: `~/.ai/sebenza/remote-diagrams/unlock-journal.jsonl` (directory `0700`, file `0600`, symlinks refused)

| Record | Fields |
|---|---|
| Intent | `schemaVersion`, `kind: "intent"`, `operationId`, `ts`, `bucket`, `prefix`, `diagramId`, `confirmedLockId` (or `malformed`), `generation`, `metageneration`, `previousHolder` (or `unknown`), `actor` |
| Outcome | `schemaVersion`, `kind: "outcome"`, `operationId`, `ts`, `outcome` |

| Concern | Rule |
|---|---|
| Append | Through the durable log helpers shared with `review_log`: file lock, one line, data sync, roll-back on failure |
| Fold | By `operationId`; the first outcome is final, checked and appended under one lock |
| Outcome values | `committed`, `refused` or `unknown`, by the rules in the [solution design](../../solution/solution-design.md) section 5 |
| Contradiction | Checked before SD's first rule: if the operation id is in `sebenza-unlock-ids` but the confirmed lock is still there (same `lockId`, or still malformed), the metadata was not replaced as sent. The outcome is `unknown` and the user gets `remote_outcome_unknown`. A different `lockId` is a later lock, so `committed` stands |
| Pending | If GCS cannot be read, or the recorded version is unchanged, write nothing. `unknown` is written only for a contradiction or by SD's last reconciliation rule |
| Scope | Reconcile only intents for the configured bucket and prefix |
| File safety | The journal refuses anything but a regular file and sets the mode on open; `review_log`'s behaviour is unchanged |
| Damage | Cut a torn final line; skip unreadable or newer lines without rewriting them |
| Retention | Never rotated or deleted by Sebenza; two short lines per force unlock |

**Lock tokens** are `<space tag>.<64 hex>`, keyed by diagram id. The tag is 16 hex digits of a hash over bucket and prefix; `/status` returns it as `space`, and creates and copies must send it back. The daemon checks it first, so a token from before a bucket change gives `lock_lost`: nothing is created in a bucket nobody chose.

| Store | Shape | Lifetime | Removed |
|---|---|---|---|
| CLI: `~/.ai/sebenza/remote-diagrams/tokens/<diagramId>.json` (`0700`, `0600`) | `schemaVersion`, `diagramId`, `lockId`, `token`, `acquiredAt` | No expiry. If it cannot be written, release the lock at once | On release, delete, `gone`, or once a push has created the new diagram; otherwise kept until the next lock replaces it |
| Browser `sessionStorage`: `sebenza.remoteLock.<diagramId>` | `lockId`, `token` | Ends with the tab | Same |

## Diagram

```mermaid
flowchart LR
  local[("Local diagram file")]
  edits["Editor's unsaved edits"]
  create["Create: checks, new id, new saveId, unlocked"]
  obj[("GCS object: content and metadata")]
  cache["Summary cache, memory only"]
  listing["Listing"]
  tokens[("Tab storage or CLI token file")]
  unlock["Force unlock"]
  journal[("Unlock journal on acting machine")]
  local -- "copy, local stays" --> create
  edits -- "new diagram" --> create
  edits -- "original deleted: no old token or unlock history" --> create
  create -- "only if name unused" --> obj
  edits -- "save, whole metadata map carried" --> obj
  obj -- "acquire returns token once" --> tokens
  tokens -- "token header" --> edits
  obj -- "content by generation" --> cache
  cache -- "title, type, tags, times" --> listing
  obj -- "fresh lock state" --> listing
  unlock -- "1 intent" --> journal
  unlock -- "2 conditional write" --> obj
  unlock -- "3 outcome" --> journal
  obj -- "read-only reconcile" --> journal
```

## Decisions

- Cache summaries only, not bodies: listings stay small and opens stay current.
- Keep title and tags out of metadata: content stays the single copy.
- A newer metadata format is unusable, not malformed, so an older daemon cannot force unlock it.
- Journal intents record bucket and prefix, so reconfiguring cannot reconcile them against the wrong object.
- A copy and a push after a delete get new ids and timestamps, and start unlocked without unlock history.

## Risks

- A write could drop metadata and silently unlock; test that lock, `unlockIds` and unrelated keys survive.
- A first listing may download 500 objects, about 128 MiB at worst; limit concurrency.
- Losing the machine loses its journal; document that it is not backed up.
- Bucket soft delete or versioning can keep deleted content; the administrator's checklist says so.
- Duplicating a browser tab copies the token; the revision check still prevents a silent overwrite.

## Classification

| Data | Class | Where it lives | Protection |
|---|---|---|---|
| Diagram body, title, description, tags | Internal, possibly sensitive | Object content; summaries in memory | Private bucket, privacy gate, content checks; never logged |
| PHI | Not permitted | Nowhere intended | The scan is a heuristic and an operator may confirm flagged text, so some could arrive. State the no-PHI rule; an administrator removes any, retained copies included |
| Holder and actor labels | PII (name, machine), unverified | Object metadata, journal | Bounded and escaped; every bucket reader sees holders; journal is owner-only |
| Lock token (32 random bytes) | Secret | Tab storage, CLI file | Acquire response, then request header only; never logged, printed or in URLs |
| Token hash, `lockId`, `saveId`, `unlockIds` | Internal | Metadata, journal, token files | No content |
| Bucket name and prefix | Internal | Settings, journal | Owner-only journal |
| Google credentials | Secret | Application Default Credentials only | Never copied, stored or logged |
