# Application Architecture: Remote shared diagram storage

Part of [design.md](./design.md).

## Narrative

The rules live in the `common` crate as synchronous code, like the existing `DiagramSpaceService`. Only the GCS adapter is asynchronous, and it lives in `sebenza-server`. The adapter keeps a runtime `Handle` and runs its calls with `block_on` inside the existing `spawn_blocking` pattern.

`RemoteDiagramService` owns every rule: privacy gate, content checks, locks, conditional writes, lost responses, cache and journal. Routes only authorise, audit and translate, reusing the `Write` guard, `DiagramWire` and the request bodies. The adapter only moves bytes and classifies failures.

Web and CLI are thin clients that behave alike. The web app reuses the diagram list, preview and both editors by passing them a save target, local or remote.

## Interfaces

**Placement**, under `crates/`

| Part | Location | Notes |
|---|---|---|
| Content checks | `common/src/services/diagram_checks.rs` | Moves `screened` and `FieldFindings` out of `diagram_space.rs`; `DiagramSpaceError` keeps its variants, so local error mapping is unchanged |
| Lock, evidence, version, metadata codec | `common/src/domain/remote_diagram.rs` | Content reuses `shared_diagram::{encode, decode, revision}` |
| Port trait (sync, `Send + Sync`) | `common/src/adapters/remote_object_store.rs` | |
| Fake | `common/src/adapters/fake_object_store.rs` | Behind a `test-fakes` feature, so server tests can use it |
| `RemoteDiagramService`, privacy gate | `common/src/services/remote_diagram_space.rs` | The gate is the only path to a port write |
| Durable log helpers | `common/src/adapters/durable_log.rs` | Moves the lock, append with roll-back, directory sync and torn-line repair out of `review_log`, the existing log of completed tracks; both logs call them. `review_log` re-exports the test hook its inline test uses |
| Journal | `common/src/adapters/unlock_journal.rs` | Record types and fold only; the service reconciles it |
| GCS adapter | `sebenza-server/src/adapters/gcs_store.rs` | Client made on first use; `NeverRetry` on writes |
| Routes | `sebenza-server/src/remote_diagram_routes.rs` | Also the daemon-wide limits on remote work, `route_table.rs` and the ts-rest contract |
| Settings | `common/src/config.rs` | `remoteDiagrams:` in `~/.ai/sebenza.yaml`: `bucket`, `prefix`, `displayName` |

**Port operations.** *Version* means generation plus metageneration.

| Operation | Returns | Failures |
|---|---|---|
| `privacy()` | `Enforced`, or the other value | Denied, Unavailable |
| `list(max)` | name, version, size, content encoding, metadata per object; stops paging at `max` | Denied, Unavailable |
| `stat(name)` | version, size, content encoding, metadata | NotFound, Denied, Unavailable |
| `read(name, generation, max_bytes)` | bytes | NotFound, TooLarge, Denied, Unavailable |
| `create(name, bytes, metadata)` | new version | PreconditionFailed, Denied, Unavailable, ResponseLost |
| `replace(name, version, bytes, metadata)` | new version | PreconditionFailed (also when the object is gone), Denied, Unavailable, ResponseLost |
| `set_metadata(name, version, metadata)` | new version | as `replace`, or NotFound; ResponseLost if GCS returns a different map |
| `delete(name, version)` | nothing | as `replace`, or NotFound |

For writes, `Unavailable` means the request was certainly not sent. Any other inconclusive failure is `ResponseLost`.

**From outcome to code**

| Outcome | Result |
|---|---|
| `stat` NotFound | `diagram_not_found`; nothing else proves absence. After a lost response, a save is `remote_outcome_unknown` instead, and a delete is `gone` |
| ResponseLost | `stat` again. A create or save succeeded only if the stored `saveId` is this request's, a lock only if the token hash is, a release if that lock is gone (SD P-2), a force unlock by the journal rules in [data-architecture.md](./data-architecture.md); otherwise `remote_outcome_unknown` |
| `read` NotFound, or a write's PreconditionFailed or NotFound | `stat` again and classify from the fresh state; a replaced generation is read once more |
| `privacy()` Denied | `remote_privacy_unverified` |
| Any other Denied | `remote_access_denied` |
| Unavailable | `remote_unavailable` |
| TooLarge | `diagram_unusable` |

**Order of checks for save, delete and release:** token present (`lock_required`); token made for this bucket and prefix (`lock_lost`); object exists (`diagram_not_found`); object usable (for release, only that its format is not newer); lock well formed; token matches (`lock_lost`); then, except for release, revision and type.

**Error codes.** `sensitive_content`, `stale_revision`, `space_full`, `too_large` and validation errors keep their local statuses.

| Code | Status |
|---|---|
| `diagram_not_found`: the object is absent, and nothing else | 404 |
| `diagram_unusable` (added to SD's list): the object exists but cannot be used | 422 |
| `diagram_locked`, `lock_required`, `lock_lost`, `lock_changed`, `lock_malformed` | 409 |
| `remote_not_configured`, `remote_bucket_not_private` | 409 |
| `remote_space_changed` (added to SD's list): the bucket or prefix changed since the user chose it | 409 |
| `remote_access_denied`: not 403, which means operator sign-in | 502 |
| `remote_privacy_unverified`, `remote_unavailable`, `audit_unavailable` | 503 |
| `remote_outcome_unknown` | 504 |

**Requests.** The token travels in the `X-Sebenza-Lock-Token` header.

| Call | Contract |
|---|---|
| `GET /status` | `configured`, `enabled`, reason code, `bucket`, `space` (the space tag in [data-architecture.md](./data-architecture.md)). `configured` means the settings block is present, even if malformed; `enabled` means its settings are valid and privacy confirmed just now |
| `GET /`, `GET /{id}` | Add `lockState`, `lockVersion`, `lockId` when valid, holder and start time; the list adds `unreadable` and `truncated` |
| `POST /{id}/lock` | Returns `{lockId, token}`; the client then does `GET /{id}` |
| `PUT /{id}`, `DELETE /{id}`, `DELETE /{id}/lock` | Need the token header |
| `POST /{id}/force-unlock` | Exactly one of `{lockId}` or `{lockVersion}` |
| `POST /copies` | `{id, confirmSensitive}` |
| `POST /`, `POST /copies` | Need the `X-Sebenza-Remote-Space` header: the `space` the user was shown. If the daemon now uses another, it refuses before contacting GCS |

**Delete result (UC-08a)**

| Situation | Response | Client says |
|---|---|---|
| GCS confirmed the delete | 200 `{result: "deleted"}` | Deleted |
| Response lost, object absent | 200 `{result: "gone"}` | The diagram no longer exists |
| Response lost, object present, lock changed or cleared | `lock_lost` | Not deleted |
| Response lost, object present with the same lock, or the re-read fails | `remote_outcome_unknown` | Cannot confirm |
| Absent before the request | `diagram_not_found` | The diagram no longer exists |

**Client flows**

| Flow | Web | CLI |
|---|---|---|
| Select remote | Local/Remote switch on the diagrams page, shown when `configured`; if not `enabled`, it shows the reason and the fix | `sebenza-cli diagrams ... --remote`, plus `status`, `lock`, `unlock`, `force-unlock`, `copy` |
| Keep the token | Browser tab session storage | Owner-only file; never printed |
| Edit | Read-only until locked, then re-fetched; saving keeps the lock | `lock`, `get --json > file`, edit, `put file --id`, `unlock`. As today, `put` takes the revision from the file or `--expected-revision`; each `put` prints the new one for the next |
| Resume (UC-09) | A saved token counts as held only while its `lockId` is the diagram's current one; otherwise read-only, and Lock is offered | Same check, with a message |
| Copy (UC-04) | Names the destination bucket | Prints the destination bucket |
| Push after a delete (UC-05f) | `PUT`; on `diagram_not_found`, `POST` with the space the diagram was opened in; then announce the deletion and the new id | Same sequence in `put`; the input file is untouched |

## Diagram

```mermaid
sequenceDiagram
    participant A as Client A
    participant B as Client B
    participant DA as Daemon A
    participant DB as Daemon B
    participant G as GCS
    A->>DA: POST lock
    DA->>G: check privacy, stat at version v1
    DA->>G: check privacy, set lock metadata if still v1
    DA-->>A: lockId and token
    A->>DA: PUT with token and revision
    DA->>G: check privacy, stat at version v2, read content for revision and type
    DA->>G: check privacy, replace if still v2, new saveId, lock kept
    DA-->>A: saved
    B->>DB: POST force-unlock with lockId
    DB->>G: check privacy, stat at version v3
    DB->>DB: journal intent with v3
    DB->>G: check privacy, clear lock and add operation id if still v3
    DB->>DB: journal committed
    DB-->>B: unlocked
    A->>DA: PUT with old token
    DA->>G: check privacy, stat
    DA-->>A: lock_lost, edits kept
    Note over DA,G: If the unlock lands between stat and replace, the replace fails its precondition, then re-read and lock_lost
```

## Decisions

- `PUT` never creates; after a delete, both clients `POST` a create themselves, carrying any sensitive-text confirmation, and keep the edits if it fails.
- The daemon checks existence before comparing the token with the lock, so a push that carries a token for this bucket to a deleted diagram returns `diagram_not_found`, never a lock error.
- A save whose lost response cannot be proved successful is `remote_outcome_unknown`, never `diagram_not_found`, so it never creates a copy by itself.
- Each write is sent once, then re-read if unclear. If it definitely failed its precondition but the operation's rule in SD's "Conditional operations" table still holds (an unrelated metadata edit), the operation reruns once from the fresh version, privacy check included, then reports `remote_unavailable`. Force unlock never reruns: it returns `lock_changed`.
- A malformed `remoteDiagrams` block disables remote with a reason in `/status`; the daemon and local diagrams still start.

## Risks

- Copying the local rule that an unusable file is a 404 would create duplicates; `diagram_unusable` and a test prevent it.
- Saving as new after a lost create response may leave a duplicate; tell the user to check the list first.
- Pushing a CLI file again with a deleted id makes another copy each time; print the new id and the command that uses it.
- A write could drop lock or evidence metadata; one codec builds the full metadata.
- The adapter's error classification is untested against real GCS; ambiguity counts as `ResponseLost`.
