# Design: Remote shared diagram storage

Track `remote_diagram_storage_20261228`. Implements the approved [handover](../../solution-handover.md),
[requirements](../../solution/requirements.md) and [solution design](../../solution/solution-design.md) (**SD**).

## Overview

Shared UML and BPMN diagrams live on one machine today. This adds an opt-in **remote space**: a private
Google Cloud Storage (GCS) bucket that several machines' Sebenza daemons share. An existing remote
diagram must be **locked** before it is edited; a **force unlock** clears a lock someone left behind.
Each diagram is one GCS object with its lock in the object's metadata, and every write is conditional
on the version read, so a former holder cannot overwrite newer work. Local diagrams do not change.

## Terms

| Term | Meaning |
|---|---|
| Shared diagram | A diagram kept outside any inbox item (a unit of work in Sebenza's inbox), served today by `/api/diagrams` |
| Push | A client saving an existing remote diagram: Save in the web app, the existing `diagrams put` in the CLI |
| Revision | Existing hash of a diagram's content; a save or delete names the one it read |
| Version | A GCS object's generation (changes with content) and metageneration (changes with metadata) |
| Holder label, actor | Configured display name plus the machine's hostname; the hostname alone if no name is set |
| Operator token | Existing credential for changes, given to the signed-in web app or by `sebenza-cli login` |
| Control token | Existing weaker credential that worktree agents hold; it cannot change shared diagrams |
| Worktree agent | A coding agent Sebenza runs on the same machine, as the same user; untrusted here |
| Sensitive-text confirmation | Existing flow: a save with text that looks sensitive is refused, listing where; the user may resend it confirmed. Remote save, create and copy all use it |

## Actors

- **Editor** (person): the operator who creates, copies, locks, edits, releases and deletes remote diagrams.
- **Viewer** (person): anyone who can reach a daemon whose credentials can read the bucket.
- **Force unlocker** (person): an operator clearing another holder's lock.
- **Bucket administrator** (person): creates the bucket and controls access, outside Sebenza.
- **Sebenza daemon** (system): the only component that contacts GCS.
- **GCS** (system): stores the objects and decides which conditional write wins.

## Use Cases

`AC-nn`, `FR-nn` and `NFR-nn` are defined in the approved requirements; AC-01 to AC-16 are also the inbox note
"Acceptance Criteria". `P-n` are sections of SD. "Operator ruling" marks decisions made after SD was approved.
UC-08a replaces SD's rule for deletes; SD's rule for releases still holds.

| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Bucket administrator, Editor | Team wants shared diagrams | 1. Administrator makes a private bucket and grants access 2. Editor sets bucket, optional prefix and display name 3. Daemon restarts 4. Status shows remote enabled | FR-01, NFR-03, NFR-04, AC-16 |
| UC-01a | Editor | No bucket configured | 2'. No GCS client is made; local diagrams behave as before | AC-01 |
| UC-01b | Any | Bucket's public access prevention is not `enforced`, or cannot be read | Every remote operation is refused with the reason and the fix; local diagrams work | NFR-04, SD P-1 |
| UC-02 | Viewer | Opens the remote space (web or CLI) | 1. List with type, title and lock state 2. Choose a diagram 3. See it read-only, no lock needed | AC-02, AC-03, AC-05 |
| UC-02a | Viewer | Another user holds the lock | 3'. Diagram still opens; holder and start time shown | AC-05 |
| UC-02b | Viewer | An object cannot be used | 1'. Listed as unusable with a reason; the others still list | As local diagrams |
| UC-02c | Any | GCS unreachable or access denied | Clear error; local diagrams still work | AC-14 |
| UC-03 | Editor | Saves a new diagram to remote | 1. Draw 2. Save 3. Content checks pass 4. Stored unlocked, only if the name is unused | AC-02, AC-15 |
| UC-03a | Editor | Size, BPMN or sensitive-text check fails | 3'. Refused as for a local save; edits kept | AC-15 |
| UC-03b | Editor | Response lost and success cannot be proved | 4'. Told the outcome is unknown; edits kept | AC-14, SD P-2 |
| UC-04 | Editor | Copies a local diagram to remote | 1. Choose copy 2. Checks run 3. New remote diagram, new id 4. Local one stays | AC-04 |
| UC-05 | Editor | Edits an existing remote diagram | 1. Acquire lock 2. Latest revision loads 3. Edit 4. Save, lock kept 5. Release (UC-06) | AC-02, AC-03, AC-06, AC-15 |
| UC-05a | Editor | Lock already held | 1'. Refused with holder and start time; stays read-only | AC-08 |
| UC-05b | Editor | Two machines request the lock together | 1'. Exactly one gets it; the other sees UC-05a | AC-07 |
| UC-05c | Editor | Save without the current token, or at a stale revision | 4'. Refused; stored diagram unchanged | AC-09, AC-15 |
| UC-05d | Former holder | Saves after a force unlock | 4'. Refused, even racing the new holder; copy edits or save as new | AC-12 |
| UC-05e | Editor | GCS fails during a save | 4'. Clear error; edits kept | AC-14 |
| UC-05f | Editor | Diagram was deleted meanwhile | 4'. The push creates a new diagram with a new id 5'. User is told the original was deleted and the edits are saved under the new id | Operator ruling |
| UC-05g | Anyone | Any change without operator authorisation | Refused before GCS is contacted; audited | AC-17 |
| UC-06 | Editor | Finished editing | 1. Release 2. Lock cleared 3. Others can lock | AC-10, AC-17 |
| UC-06a | Former holder | Lock already gone or replaced | 2'. Told so; a newer lock is untouched | SD P-2 |
| UC-07 | Force unlocker | A lock was left behind | 1. See holder and age 2. Confirm 3. Intent journalled 4. That lock cleared 5. Outcome journalled | AC-11, AC-13, AC-17 |
| UC-07a | Force unlocker | Lock changed after it was shown | 4'. Nothing removed; asked to confirm again | SD P-3 |
| UC-07b | Force unlocker | Lock data is damaged | 1'. Shown as unknown holder and age; cleared only if still damaged at that version | SD P-3 |
| UC-07c | Force unlocker | Journal cannot be written | 3'. Refused; lock intact | SD P-5 |
| UC-07d | Sebenza daemon | Response lost, or daemon stopped midway | 5'. Outcome later reconciled by reading GCS, never by resending | SD P-5 |
| UC-08 | Editor | Deletes a remote diagram | 1. Lock 2. Confirm 3. Removed if token and revision match | AC-09 |
| UC-08a | Editor | Delete response lost | 3'. Object gone: told it no longer exists, not that this request deleted it. Object exists: never success; `lock_lost` if the lock changed, else `remote_outcome_unknown` | Operator ruling |
| UC-09 | Editor | Reloads the browser tab, or runs the next CLI command | 1. Saved token found 2. Editing continues under the same lock | Operator confirmed |
| UC-09a | Editor | Saved token is lost | 1'. Force unlock (UC-07), then lock again | Operator confirmed |

This approximates a UML use-case diagram.

```mermaid
flowchart LR
  admin([Bucket administrator])
  viewer([Viewer])
  editor([Editor])
  unlocker([Force unlocker])
  daemon([Sebenza daemon - system])
  gcs([GCS - system])
  admin --> UC01[UC-01 Set up remote storage]
  editor --> UC01
  viewer --> UC02[UC-02 List and view]
  editor --> UC03[UC-03 Create remote diagram]
  editor --> UC04[UC-04 Copy local to remote]
  editor --> UC05[UC-05 Lock, edit and save]
  editor --> UC06[UC-06 Release lock]
  editor --> UC08[UC-08 Delete]
  editor --> UC09[UC-09 Resume a held lock]
  unlocker --> UC07[UC-07 Force unlock]
  daemon --> UC07
  UC02 --> gcs
  UC03 --> gcs
  UC04 --> gcs
  UC05 --> gcs
  UC06 --> gcs
  UC07 --> gcs
  UC08 --> gcs
```

## Activity

One editing session on an existing remote diagram (UC-05). The bucket privacy check, which precedes
every operation and every write, is left out.

```mermaid
flowchart TD
  open[Open diagram read-only] --> lock[Request lock]
  lock --> free{Lock free?}
  free -- "no, UC-05a" --> held[Show holder and start time]
  held --> force{Force unlock?}
  force -- no --> open
  force -- "yes, UC-07" --> open
  free -- yes --> load[Load latest revision, start editing]
  load --> save[Save with token and revision]
  save --> result{Result}
  result -- saved --> more{More edits?}
  more -- yes --> save
  more -- no --> release[Release lock]
  result -- "lock lost, UC-05d" --> keep[Keep edits: copy or save as new]
  result -- "failed or unknown, UC-05e" --> keep
  result -- "deleted, UC-05f" --> fresh[Push creates a new diagram]
```

## Class

`SharedDiagram` is the existing type, stored unchanged as the object's content.

```mermaid
classDiagram
  class RemoteObject {
    +String name
    +i64 generation
    +i64 metageneration
  }
  class SharedDiagram {
    +Ulid id
    +DiagramFields fields
    +revision() String
  }
  class LockState {
    <<enumeration>>
    Unlocked
    Locked
    Malformed
  }
  class Lock {
    +String lockId
    +String tokenSha256
    +String holderLabel
    +DateTime startedAt
  }
  class Evidence {
    +String saveId
    +String[] unlockIds
  }
  class UnlockJournalEntry {
    +String operationId
    +Ulid diagramId
    +String confirmedLockId
    +String previousHolder
    +String actor
    +DateTime at
    +Outcome outcome
  }
  RemoteObject *-- "1" SharedDiagram : content
  RemoteObject *-- "1" LockState : metadata
  RemoteObject *-- "1" Evidence : metadata
  LockState o-- "0..1" Lock
  UnlockJournalEntry ..> RemoteObject : records version unlocked
```

## Component

The operator's deployment diagram is carried into [technical-architecture.md](./technical-architecture.md).

```mermaid
flowchart LR
  subgraph clients ["Clients"]
    web["Web app"]
    cli["CLI"]
  end
  subgraph daemon ["Sebenza daemon"]
    localr["/api/diagrams routes (unchanged)"]
    remoter["/api/remote-diagrams routes (new)"]
    locals["DiagramSpaceService"]
    remotes["RemoteDiagramService (new)"]
    checks["Shared content checks (extracted)"]
    port["Remote object port (new)"]
    gcsad["GCS adapter (new)"]
    fake["In-memory fake, tests only (new)"]
  end
  files[("Local diagram files")]
  journal[("Force-unlock journal (new)")]
  bucket[("GCS bucket")]
  web -- HTTP --> localr
  web -- HTTP --> remoter
  cli -- HTTP --> localr
  cli -- HTTP --> remoter
  localr --> locals
  remoter --> remotes
  locals --> checks
  remotes --> checks
  locals --> files
  remotes -- "read copy source" --> locals
  remotes --> journal
  remotes --> port
  port --> gcsad
  port --> fake
  gcsad -- HTTPS --> bucket
```

## Architecture

| Domain | Document | Status |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | In scope |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | In scope |
| Security | [security-architecture.md](./security-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | In scope |

## Impact Analysis

- **New API:** `/api/remote-diagrams` and its ts-rest contract. `/api/diagrams` is unchanged.
- **Refactor:** content checks move out of `DiagramSpaceService`, and durable-append helpers out of `review_log`; existing tests must pass unmodified.
- **New dependency:** `google-cloud-storage`, in `sebenza-server` only; about 66 more locked packages.
- **Configuration:** optional `remoteDiagrams:` block in `~/.ai/sebenza.yaml`; existing files still load.
- **New local state:** journal and CLI token files under `~/.ai/sebenza/remote-diagrams/`.
- **CLI:** `diagrams` gains `--remote`, `status`, `lock`, `unlock`, `force-unlock` and `copy`.
- **Web:** the diagrams page gains a Local/Remote switch, lock controls and copy to remote.
- **Documentation:** README, `tech-stack.md`, the example configuration and an administrator setup guide.
- **Not verified:** nothing runs against real GCS in this track.

## Confirmed Decisions

The operator confirmed these on 2026-12-28, answering the solution design's open questions.

1. A push after a delete creates a **new id**. The old lock token and force-unlock history are not carried over.
2. Shared diagrams only; GCS is opt-in; nothing uploads automatically.
3. Locks never expire; any bucket writer may force unlock.
4. Unverified holder labels are acceptable in the journal.
5. The administrator keeps public access prevention `enforced` on the bucket itself and grants every user `storage.buckets.get`.
6. One bucket per daemon, with an optional prefix.
7. A held lock is resumed from browser tab storage or an owner-only CLI file.
8. Inbox items cannot import remote diagrams yet.
9. The 500-diagram limit is a soft limit remotely.
10. No test bucket is available, and none may be created or borrowed. The two-machine check is reported as **not run**, with the criteria left unverified against real GCS, including AC-03 and AC-07.

## Open Questions for Refinement

1. Should the setup guide recommend a bucket recovery setting (soft delete)? Proposed: recommend it; Sebenza neither checks nor changes it.
2. After a push that follows a delete, should the client lock the new diagram automatically? Proposed: no; it starts unlocked.
3. Should the setup guide recommend a dedicated Google identity over personal credentials? Proposed: recommend, not require.
4. With no bucket, may automated evidence replace the workflow's manual check of remote flows? Proposed: yes.
