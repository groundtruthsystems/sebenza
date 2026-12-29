# Spec: Remote shared diagram storage

Refines the approved [design](./design.md); scenarios are in the [test plan](./test-plan.md). `FR`, `NFR` and `AC` keep the numbers of the approved [requirements](../../solution/requirements.md), where the full wording is.

## Overview

Shared UML and BPMN diagrams live on one machine. This track adds an opt-in remote space in a private Google Cloud Storage (GCS) bucket that several machines' daemons share. An existing remote diagram is locked before it is edited, a force unlock clears a lock left behind, and every write depends on the version read, so nobody overwrites newer work. Local diagrams do not change.

## Functional Requirements

- FR-01: Remote storage is enabled only when `remoteDiagrams` names a bucket; without it no GCS client is made.
- FR-02: The web app and CLI list, open, create, update and delete remote diagrams, always chosen explicitly.
- FR-03: Title, description, tags, type and body survive a remote round trip unchanged.
- FR-04: Copying a local diagram creates a new remote one and leaves the local file unchanged.
- FR-05: Remote saves apply local's size, BPMN, sensitive-text, revision and space-limit checks.
- FR-06: Viewing and creating need no lock.
- FR-07: The web editor stays read-only for an existing remote diagram until locked, then loads the latest revision.
- FR-08: Each lock has a unique token and stores a holder label and start time.
- FR-09: A refused lock request returns the holder and start time, never the token.
- FR-10: Saving or deleting an existing diagram needs its current token and expected revision.
- FR-11: The holder can release the lock; locks do not expire.
- FR-12: Force unlock shows holder and age, needs confirmation, and removes only the lock shown.
- FR-13: Lock, release and force unlock work from both the web app and CLI.
- FR-14: Every refused, failed or unclear save keeps the edits, to copy or save as new.
- FR-15: GCS failures give a fixed error code and never affect local diagrams.
- FR-16: Force unlock writes a journal intent before clearing the lock, and an outcome after.
- FR-17: Pushing to a deleted diagram creates an unlocked new one and names the deletion and new id.
- FR-18: A delete whose response was lost never claims success while the diagram exists (UC-08a).
- FR-19: A held lock is resumed after a tab reload or by the next CLI command.
- FR-20: An unusable object returns `diagram_unusable`, never "not found".
- FR-21: Creating or copying after the bucket or prefix changed returns `remote_space_changed` and writes nothing.
- FR-22: A setup guide covers bucket duties and permissions, and recommends soft delete and a dedicated Google identity.

## Non-Functional Requirements

- NFR-01: Exactly one of several simultaneous lock requests succeeds.
- NFR-02: Every write is conditional on generation and metageneration, and is sent once without automatic retry.
- NFR-03: Google credentials and lock tokens are never logged or put in diagrams; credentials are never stored or returned.
- NFR-04: Every operation and write first confirms public access prevention is `enforced`; Sebenza never changes the bucket.
- NFR-05: Changes need the operator token and are audited, refusals included.
- NFR-06: All rules are tested without a live bucket, with over 80% coverage of new code.
- NFR-07: Slow or hung remote work never blocks local diagrams.
- NFR-08: Only `sebenza-server` depends on the GCS client, and Rust 1.89 still builds.

## Acceptance Criteria

AC-01 to AC-16 are items 1 to 16 of the inbox note "Acceptance Criteria". "Pass" means against the fake.

| ID | Requirement | Criterion | Verified by |
|---|---|---|---|
| AC-01 | FR-01 | Without GCS settings, local behaviour and existing tests are unchanged | TS-02, TS-03 |
| AC-02 | FR-02 | UML and BPMN list, open and save from web and CLI | TS-08, TS-16, TS-21, TS-22, TS-62, TS-74 |
| AC-03 | FR-03 | A second machine opens identical fields and body | TS-08, TS-69; TS-64 not run |
| AC-04 | FR-04 | Explicit copy; the local one remains | TS-20 |
| AC-05 | FR-06 | Viewing works without a lock, even while another holds it | TS-09 |
| AC-06 | FR-07, FR-10 | Read-only until locked | TS-21 |
| AC-07 | NFR-01 | One winner of simultaneous lock requests | TS-25, TS-65; TS-64 not run |
| AC-08 | FR-08, FR-09 | A refusal shows holder and start time | TS-24 |
| AC-09 | FR-10 | No current token: refused, stored diagram unchanged | TS-26, TS-50, TS-65, TS-70 |
| AC-10 | FR-11 | After release, another user can lock | TS-13, TS-22 |
| AC-11 | FR-12 | Force unlock confirms, shows holder and age, removes the lock | TS-41, TS-42, TS-75 |
| AC-12 | NFR-02, FR-14 | Former holder refused even when racing; edits kept | TS-29, TS-30, TS-32, TS-65, TS-70 |
| AC-13 | FR-16 | Force unlock logged without content | TS-41 |
| AC-14 | FR-14, FR-15 | Clear GCS errors; edits kept; local works | TS-14, TS-15, TS-32, TS-33, TS-62, TS-82 |
| AC-15 | FR-05 | Same content checks as local | TS-03, TS-17, TS-26 |
| AC-16 | NFR-03 | No credential in responses, logs, files or lock data | TS-58, TS-77 |
| AC-17 | FR-13, NFR-05 | Lock operations work from both clients; refused without authorisation | TS-22, TS-38, TS-42, TS-62, TS-76 |
| AC-18 | FR-17 | Push after delete saves under a new id and says so | TS-34, TS-35, TS-36, TS-37, TS-73 |
| AC-19 | FR-18 | Unclear deletes are reported as UC-08a requires | TS-51, TS-52, TS-53 |
| AC-20 | FR-19 | Locks resume, or can be recovered | TS-54, TS-55, TS-56, TS-57 |
| AC-21 | FR-20, FR-21 | Damaged objects and changed buckets never cause a wrong write | TS-10, TS-11, TS-79, TS-83 |
| AC-22 | FR-16 | Interrupted force unlocks are reconciled by reading only | TS-46, TS-47, TS-48, TS-72, TS-80, TS-81, TS-84 |
| AC-23 | NFR-04 | Any other privacy state refuses every operation | TS-05, TS-06, TS-07 |
| AC-24 | FR-22, NFR-08 | Guide covers each duty; dependency checks pass | TS-61, TS-63 |

## Confirmed With the Design Approval

- With no test bucket, automated evidence replaces the workflow's manual check of remote flows.
- The guide recommends soft delete and a dedicated Google identity; Sebenza checks neither.
- After a push that follows a delete, the new diagram starts unlocked.

## Out of Scope

- Running anything against real GCS: the two-machine check is reported as **not run**.
- Diagrams inside inbox items, and importing remote diagrams into them.
- Creating the bucket or changing its access; more than one bucket per daemon.
- Lock expiry, verified holder identity, offline editing or merging.
- Preventing someone with bucket access from bypassing Sebenza.
