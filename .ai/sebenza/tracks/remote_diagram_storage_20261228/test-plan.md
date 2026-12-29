# Test Plan: Remote shared diagram storage

Part of [design.md](./design.md).

## Strategy

Rules are proven where they live: `RemoteDiagramService` against the in-memory fake, with two services sharing one fake to stand for two machines, and pause and fault hooks for races and lost responses. Server tests prove routes, guard and audit. CLI and web tests prove client behaviour against scripted daemons. The GCS adapter is tested through the client library's own stubs and a loopback HTTP server, which show exactly what it sends. Nothing contacts a cloud service or reads Google credentials.

Not tested: real GCS, Google credentials, bucket creation and access rules (the administrator's work, checked by document review), proxies, latency targets, and a real process kill. A daemon stop is simulated by rebuilding the service over the same journal and fake.

A green run means "correct against the fake", not "verified against GCS".

## Test Levels

| Level | Scope | Tooling | Where it runs |
|---|---|---|---|
| UNIT | Metadata codec, configuration, journal file, the fake itself | `cargo test` | Inline in new `crates/common` modules; CI |
| SVC | Privacy gate, locks, conditional writes, cache, journal, two machines | `cargo test`, fake | `crates/common/src/services/remote_diagram_space_tests.rs` |
| ADP | Requests sent, error classification, time limits, single sends | `cargo test`, library stubs, loopback server | Inline in `crates/sebenza-server/src/adapters/gcs_store.rs` |
| SRV | Routes, guard, audit, status codes, secrets | `cargo test`, loopback daemon, fake | `crates/sebenza-server/src/remote_diagram_e2e_tests.rs` |
| CLI | Commands, token file, messages | `cargo test`, scripted daemon | Beside `crates/sebenza-cli/src/diagrams.rs` |
| WEB | Read-only state, locking, kept edits, confirmations | vitest, Testing Library | `frontend/src/lib/diagram/shared/remoteDiagrams.test.tsx` |
| CON | ts-rest schemas for responses and errors | vitest | `frontend/src/lib/api-contract/remoteDiagrams.contract.test.ts` |
| BUILD | Existing suites, dependency audit, targets | `cargo audit`, CI | `.github/workflows/ci.yml`, release build |
| DOC | Setup guide, example configuration | Checklist | Pull request review |
| GCS | Two-machine check | Ignored test | **NOT RUN** |

## Scenarios

P1 blocks the track, P2 must pass, P3 is documentary. `P-n` are the solution design's required tests. Risks are numbered by document and bullet: B business, A application, D data, T technical.

| ID | Covers | Level | Priority | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| TS-01 | UC-01 | SRV | P2 | Given bucket, prefix, name, enforced privacy; when status is read; then enabled and bucket return, never prefix. | SRV |
| TS-02 | UC-01a, AC-01 | SRV | P1 | Given no bucket; when remote routes are called; then `remote_not_configured` returns and the store factory was never invoked. | SRV |
| TS-03 | AC-01, AC-15 | BUILD | P1 | Given checks extracted; when existing local, review-log and frontend suites run; then all pass with their test files unmodified. | Existing suites, `git diff` |
| TS-04 | UC-01, UC-01a | SRV | P2 | Given old or malformed configuration; when the daemon starts; then local listing works and status gives the disabled reason. | SRV, UNIT |
| TS-05 | UC-01b, P-1 | SVC | P1 | Given privacy inherited, empty or unreadable; when each operation runs; then the matching refusal names the fix, with zero object calls. | SVC |
| TS-06 | UC-01b, P-1, RT-07 | SVC | P1 | Given a successful read and warm cache; when privacy is disabled; then the very next read and write are both refused. | SVC |
| TS-07 | UC-01b, P-1, RT-07 | SVC | P1 | Given privacy disabled between an operation's read and write; when each write type proceeds; then it is refused, object version unchanged. | SVC |
| TS-08 | UC-02, AC-02, AC-03 | SVC | P1 | Given UML and BPMN saved by machine A; when B lists and opens; then type, title, description, tags, body are identical. | SVC |
| TS-09 | UC-02, UC-02a, AC-05 | SRV | P1 | Given another holder's lock; when a viewer opens without token; then body, holder, start time return, no token or hash. | SRV, WEB |
| TS-10 | UC-02b, RT-10, RT-11 | SVC | P1 | Given newer-format, oversized, compressed, undecodable or misnamed objects; when listed; then each shows a reason and others list. | SVC, WEB |
| TS-11 | UC-02b, RT-11, A1 | SRV | P1 | Given an unusable object, or BPMN with a DOCTYPE; when opened, saved, deleted, or (newer format) locked or force unlocked; then `diagram_unusable`, never 404, object unchanged. | SRV, CLI |
| TS-12 | UC-02, RT-13, D2, T4 | SVC | P2 | Given over 2,000 objects; when listed twice; then cap noticed, eight reads at once at most, no unchanged object downloaded again. | SVC |
| TS-13 | UC-02, P-4, AC-10 | SVC | P1 | Given B's warm cache; when A locks, releases, force unlocks; then each following B listing shows the new lock state. | SVC |
| TS-14 | UC-02c, AC-14 | SRV | P1 | Given the fake denies or is unreachable; when remote and local are listed; then 502 or 503 fixed code, local returns 200. | SRV, WEB, CLI |
| TS-15 | AC-14, A5, T1, T3 | ADP | P1 | Given each provider error, including HTTP 412 and 403 bodies without `status`; when classified; then the documented failure results, doubtful ones `ResponseLost`. | ADP |
| TS-16 | UC-03, AC-02 | SVC | P1 | Given a new diagram; when created; then stored unlocked with `saveId`, only if the name is unused. | SVC |
| TS-17 | UC-03a, AC-15, RT-06 | SRV | P1 | Given oversize, invalid BPMN, sensitive or full-space input; when saved remotely; then status and code match local, nothing stored. | SRV |
| TS-18 | UC-03b, UC-06, P-2 | SVC | P1 | Given applied create, save, lock or release with lost response; when re-read; then success only on matching evidence. | SVC |
| TS-19 | UC-03b, UC-05e, T3, D1 | SVC | P1 | Given a write lost before applying, or applied late; when it returns; then `remote_outcome_unknown`, exactly one write sent. | SVC |
| TS-20 | UC-04, AC-04 | SRV | P1 | Given a local diagram; when copied; then a new unlocked remote id exists and local file bytes are unchanged. | SRV, CLI, WEB |
| TS-21 | UC-05, UC-06, AC-02, AC-06 | WEB | P1 | Given an existing diagram; when opened then locked; then read-only until the latest revision is refetched, then saves and releases. | WEB |
| TS-22 | UC-05, UC-06, AC-02, AC-10, AC-17 | CLI | P1 | Given the CLI; when `lock`, `put`, `put` with the printed revision, `unlock` run; then each succeeds with one token, then another lock succeeds. | CLI, SRV |
| TS-23 | UC-05, D1, A4 | SVC | P1 | Given a lock, unlock ids and unknown keys; when saved; then all survive and only `saveId` changes. | SVC |
| TS-24 | UC-05a, AC-08 | SVC | P1 | Given a held lock; when another locks; then `diagram_locked` with name, machine, start time, no token; over-long or bidirectional names still lock validly. | SVC, WEB, CLI |
| TS-25 | UC-05b, AC-07 | SVC | P1 | Given two services paused after reading unlocked; when both write; then exactly one gets a token, the other `diagram_locked`. | SVC, both orders |
| TS-26 | UC-05c, AC-09, AC-15, D5 | SVC | P1 | Given missing or wrong token, stale revision or changed type; when saving, deleting, releasing; then `lock_required`, `lock_lost`, `stale_revision` or `invalid_diagram`; object unchanged. | SVC, SRV |
| TS-27 | UC-05c, RT-02 | SVC | P1 | Given an outside metadata edit between read and write; when saving; then one rerun; a second clash gives `remote_unavailable`. | SVC |
| TS-28 | UC-05c, RT-02 | SVC | P1 | Given a direct bucket write replaces content between read and write; when saving; then refused and outside content preserved. | SVC |
| TS-29 | UC-05d, AC-12 | SVC | P1 | Given a force unlock happened; when the former holder saves; then `lock_lost` and content unchanged. | SVC, SRV |
| TS-30 | UC-05d, AC-12 | SVC | P1 | Given A paused before writing; when B unlocks, locks, saves, and A resumes; then A gets `lock_lost`, B's content remains. | SVC |
| TS-31 | UC-05c, P-2 | SVC | P1 | Given two saves with the same token and revision, loser's response lost; when resolved; then the loser gets `remote_outcome_unknown`. | SVC |
| TS-32 | UC-03a, UC-03b, UC-05d, UC-05e, AC-12, AC-14 | WEB | P1 | Given each refused, failed or unknown save; when shown; then canvas keeps edits and offers copy or save as new. | WEB |
| TS-33 | UC-05d, UC-05e, AC-14 | CLI | P1 | Given `put` is refused, fails or is unknown; when it exits; then non-zero with reason, input file byte-identical. | CLI |
| TS-34 | UC-05f, A3 | WEB, CLI | P1 | Given diagram deleted; when pushed; then `diagram_not_found`, one create, message names deletion and new id. | WEB, CLI |
| TS-35 | UC-05f | SVC | P1 | Given a deleted, previously force-unlocked diagram; when pushed as new; then the new id has no lock or unlock ids. | SVC |
| TS-36 | UC-05f, UC-03a | WEB, CLI | P1 | Given deleted diagram and confirmed sensitive text; when the create fails; then edits kept; the request carried the confirmation. | WEB, CLI |
| TS-37 | UC-05f, A2 | WEB, CLI | P1 | Given a save returns `remote_outcome_unknown`; when handled; then no create request is sent. | WEB, CLI |
| TS-38 | UC-05g, AC-17, RT-01 | SRV | P1 | Given no, wrong or control token; when each changing route is called; then refused, audited, zero store calls. | SRV |
| TS-39 | UC-05g, RT-03 | SRV | P1 | Given foreign Host or Origin; when reads and changes are called; then refused with zero store calls, refusal audited. | SRV |
| TS-40 | UC-06a | SVC | P1 | Given the lock was replaced; when the former holder releases; then `lock_lost` and the newer lock is unchanged. | SVC |
| TS-41 | UC-07, AC-11, AC-13, RT-12 | SVC | P1 | Given a held lock; when force unlocked; then cleared; journal holds intent, outcome, id, holder, actor, time, no content. | SVC |
| TS-42 | UC-07, AC-11, AC-17, B2 | WEB, CLI | P1 | Given a lock; when confirmation is shown then declined; then holder and age were displayed, no unlock request sent. | WEB, CLI |
| TS-43 | UC-07a, UC-07b, P-3 | SVC | P1 | Given the confirmed lock was replaced, or recovery races a new lock; when force unlocking; then `lock_changed`, new lock intact. | SVC |
| TS-44 | UC-07b, P-3 | SVC | P1 | Given each malformed state in turn, all fields damaged included; when operations then versioned force unlock run; then `lock_malformed`, then cleared, holder unknown. | SVC, WEB, CLI |
| TS-45 | UC-07c, P-5 | SVC | P1 | Given the journal cannot be written; when force unlocking; then `audit_unavailable`, lock intact, zero writes. | SVC |
| TS-46 | UC-07d, P-5 | SVC | P1 | Given a crash after intent and a competing save keeping `lockId`; when restarted; then outcome `refused`, lock intact. | SVC |
| TS-47 | UC-07d, P-5 | SVC | P1 | Given unchanged version, or lost response then reacquisition; when reconciled, also before the next unlock; then pending, `committed`. | SVC |
| TS-48 | UC-07d, P-5 | SVC | P2 | Given object deleted, exactly 10 ids, fewer than 10, another bucket, unreadable GCS; when reconciled; then `unknown`, `unknown`, `refused`, ignored, pending. | SVC |
| TS-49 | UC-07, RT-12 | UNIT | P2 | Given torn line, symlink or duplicate outcome; when the journal is used; then tail cut, symlink refused, first outcome final, owner-only. | UNIT |
| TS-50 | UC-08, AC-09 | SRV | P1 | Given lock and matching revision; when delete is declined, then confirmed; then nothing is sent, then 200 `deleted`, object gone. | SRV, WEB, CLI |
| TS-51 | UC-08a | SVC, WEB, CLI | P1 | Given delete applied, response lost; when the re-read finds nothing; then `gone`, without claiming this request deleted it. | SVC, WEB, CLI |
| TS-52 | UC-08a | SVC | P1 | Given a delete fails, its response is lost, another user force unlocks before the re-read; then `lock_lost`, never success, diagram stored. | SVC, also with reacquisition |
| TS-53 | UC-08a | SVC | P1 | Given delete response lost, same lock remains or re-read fails; then `remote_outcome_unknown` and token kept. | SVC, CLI, WEB |
| TS-54 | UC-09 | WEB | P2 | Given a token in session storage; when the page remounts; then saving works under the same lock, or it is read-only if the lock changed. | WEB |
| TS-55 | UC-09, RT-04 | CLI | P1 | Given a lock; when the next command runs; then it uses a `0600` token file, symlinks refused, token never printed, file removed on release, delete, `gone` and push-as-new. | CLI |
| TS-56 | UC-09, RT-04 | CLI | P2 | Given the token file cannot be written; when `lock` runs; then the lock is released at once. | CLI |
| TS-57 | UC-09a | SVC | P2 | Given the token is lost; when force unlock then lock run; then a new working token is issued. | SVC, CLI |
| TS-58 | AC-16, RT-05 | SRV | P1 | Given sentinel tokens and provider error text; when all flows run; then none appears in responses, logs, audit, journal, objects. | SRV, SVC |
| TS-59 | UC-02, RT-09, RT-10 | CLI, WEB | P1 | Given hostile holder, title and body, bidirectional characters included; when displayed; then controls stripped, text fenced untrusted, no script or remote load. | CLI, WEB |
| TS-60 | UC-04, RT-06, RT-08 | SRV, WEB | P1 | Given a configured bucket; when routes are enumerated and copy offered; then none writes settings and the destination bucket shows. | SRV, WEB, CLI |
| TS-61 | RT-14, T5 | BUILD | P1 | Given the new dependency; when audit and builds run; then no vulnerability, server-only crate, Rust 1.89 and three targets build. | `cargo audit`, `cargo tree`, `cargo +1.89 check --workspace`, manual release workflow run |
| TS-62 | AC-02, AC-14, AC-17 | CON | P2 | Given each remote response and error fixture; when parsed by the contract; then every one validates. | CON |
| TS-63 | UC-01, RT-02, RT-06, RT-07, RT-12, B2-B5, A2, D3, D4, T2 | DOC | P3 | Given the setup guide; when checked against administrator and user duties; then each duty is written. | Pull request checklist |
| TS-64 | AC-03, AC-07, B1, T1 | GCS | P1 | Given no test bucket; when results are reported; then the two-machine check reads NOT RUN with the unverified list. | Final report, ignored test |
| TS-65 | AC-07, AC-09, AC-12, T1 | ADP | P1 | Given library stubs; when each write runs; then create sends generation 0, others send both versions, reads pin the generation, update and delete carry `NeverRetry`. | ADP |
| TS-66 | UC-03b, T3, A5 | ADP | P1 | Given a loopback server answering 503 or never answering; when an upload runs; then exactly one request arrives and the result is `ResponseLost`. | ADP |
| TS-67 | UC-06, A4, T1 | ADP | P1 | Given GCS returns a metadata map other than the one sent; when releasing; then `ResponseLost`, never success. | ADP |
| TS-68 | RT-11, RT-13, T2, T4 | ADP | P2 | Given stubs with many pages, long or compressed content, slow reads, an authentication error; when read; then each documented bound applies and the client is rebuilt. | ADP |
| TS-69 | UC-01, AC-03 | UNIT | P1 | Given a diagram with and without a prefix; when encoded; then name, `sebenza-*` keys and last-10 trimming match golden values; prefixes stay separate. | UNIT |
| TS-70 | UC-06a, UC-08, AC-09, AC-12 | SVC | P1 | Given A paused before delete, or before release; when B force unlocks and locks, then A resumes; then `lock_lost`, object and B's lock intact. | SVC |
| TS-71 | UC-07a, P-5 | SVC | P1 | Given a save lands between force unlock's read and write; when it writes; then `lock_changed`, one write, outcome `refused`, lock intact. | SVC |
| TS-72 | UC-07d, P-5 | SRV | P1 | Given a pending intent, or none; when the daemon starts; then its outcome is recorded, or no client is built. | SRV |
| TS-73 | UC-05f, UC-08 | SRV | P1 | Given a deleted diagram; when `PUT` or `DELETE` is sent with the old token; then 404 `diagram_not_found` and nothing is created. | SRV |
| TS-74 | UC-01a, UC-02, UC-03, AC-02 | WEB, CLI | P1 | Given remote on, then off; when listing, opening, creating UML and BPMN; then remote only when chosen; switch hidden when not configured. | WEB, CLI |
| TS-75 | UC-07a, AC-11 | WEB, CLI | P1 | Given a confirmed force unlock answered `lock_changed`; when handled; then the shown `lockId` was sent, and nothing more without fresh confirmation. | WEB, CLI |
| TS-76 | UC-08a, AC-17, RT-12, RT-06 | SRV | P1 | Given each change succeeds; when audited; then one entry each, `gone` marked unconfirmed, confirmed sensitive findings logged without text. | SRV |
| TS-77 | AC-16, RT-05 | SRV | P1 | Given library logging enabled and `RUST_LOG=trace`; when its log targets emit; then the daemon's filter drops them. | SRV |
| TS-78 | UC-02, UC-05d, A1 | SVC | P1 | Given a save lands between another request's metadata and content reads; when it continues; then never `diagram_not_found`; reader gets the new content. | SVC |
| TS-79 | UC-05c, RT-08, RT-04 | SRV | P1 | Given the bucket changed during an edit; when saving with the old token; then `lock_lost`, nothing created in the new bucket. | SRV, WEB, CLI |
| TS-80 | UC-07d, P-5, D1 | SVC | P1 | Given a damaged `unlockIds`; when force unlock's response is lost; then `committed` on reconcile, and earlier intents never become `refused`. | SVC |
| TS-81 | UC-01b, P-1, P-5 | SVC | P1 | Given privacy lost before an unlock's write, a rerun or a reconcile; when each proceeds; then intent `refused`, no write, still pending. | SVC |
| TS-82 | UC-02c, AC-14, RT-13 | SRV | P2 | Given GCS hangs and many remote requests; when local diagrams are listed; then they answer, and excess remote requests get `remote_unavailable`. | SRV |
| TS-83 | UC-04, UC-05f, UC-03, RT-08 | SRV | P1 | Given bucket or prefix changes after the destination is shown, or between `PUT` and fallback `POST`; when creating or copying; then `remote_space_changed`, no write, edits kept. | SRV, WEB, CLI |
| TS-84 | UC-07d, P-5, T1 | SVC | P1 | Given GCS keeps the original lock beside the new unlock id; when resolved, also after restart; then `unknown`, never `committed`; a different `lockId` stays `committed`. | SVC |

## Traceability

Generated from the Covers column. UC-01 step 1 is the administrator's work outside Sebenza, so it is checked by document review only.

| Use case | Scenarios |
|---|---|
| UC-01 | TS-01, TS-04, TS-63, TS-69 |
| UC-01a | TS-02, TS-04, TS-74 |
| UC-01b | TS-05, TS-06, TS-07, TS-81 |
| UC-02 | TS-08, TS-09, TS-12, TS-13, TS-59, TS-74, TS-78 |
| UC-02a | TS-09 |
| UC-02b | TS-10, TS-11 |
| UC-02c | TS-14, TS-82 |
| UC-03 | TS-16, TS-74, TS-83 |
| UC-03a | TS-17, TS-32, TS-36 |
| UC-03b | TS-18, TS-19, TS-32, TS-66 |
| UC-04 | TS-20, TS-60, TS-83 |
| UC-05 | TS-21, TS-22, TS-23 |
| UC-05a | TS-24 |
| UC-05b | TS-25 |
| UC-05c | TS-26, TS-27, TS-28, TS-31, TS-79 |
| UC-05d | TS-29, TS-30, TS-32, TS-33, TS-78 |
| UC-05e | TS-19, TS-32, TS-33 |
| UC-05f | TS-34, TS-35, TS-36, TS-37, TS-73, TS-83 |
| UC-05g | TS-38, TS-39 |
| UC-06 | TS-18, TS-21, TS-22, TS-67 |
| UC-06a | TS-40, TS-70 |
| UC-07 | TS-41, TS-42, TS-49 |
| UC-07a | TS-43, TS-71, TS-75 |
| UC-07b | TS-43, TS-44 |
| UC-07c | TS-45 |
| UC-07d | TS-46, TS-47, TS-48, TS-72, TS-80, TS-84 |
| UC-08 | TS-50, TS-70, TS-73 |
| UC-08a | TS-51, TS-52, TS-53, TS-76 |
| UC-09 | TS-54, TS-55, TS-56 |
| UC-09a | TS-57 |

| Criterion | Scenarios |
|---|---|
| AC-01 | TS-02, TS-03 |
| AC-02 | TS-08, TS-16, TS-21, TS-22, TS-62, TS-74 |
| AC-03 | TS-08, TS-64, TS-69 |
| AC-04 | TS-20 |
| AC-05 | TS-09 |
| AC-06 | TS-21 |
| AC-07 | TS-25, TS-64, TS-65 |
| AC-08 | TS-24 |
| AC-09 | TS-26, TS-50, TS-65, TS-70 |
| AC-10 | TS-13, TS-22 |
| AC-11 | TS-41, TS-42, TS-75 |
| AC-12 | TS-29, TS-30, TS-32, TS-65, TS-70 |
| AC-13 | TS-41 |
| AC-14 | TS-14, TS-15, TS-32, TS-33, TS-62, TS-82 |
| AC-15 | TS-03, TS-17, TS-26 |
| AC-16 | TS-58, TS-77 |
| AC-17 | TS-22, TS-38, TS-42, TS-62, TS-76 |

| Risk, threat or required test | Scenarios |
|---|---|
| RT-01 | TS-38 |
| RT-02 | TS-27, TS-28, TS-63 (Sebenza cannot prevent it) |
| RT-03 | TS-39 |
| RT-04 | TS-55, TS-56, TS-79 |
| RT-05 | TS-58, TS-77 |
| RT-06 | TS-17, TS-60, TS-63, TS-76 |
| RT-07 | TS-06, TS-07, TS-63 |
| RT-08 | TS-60, TS-79, TS-83 (a hand-edited settings file is not preventable) |
| RT-09 | TS-59 |
| RT-10 | TS-10, TS-59 |
| RT-11 | TS-10, TS-11, TS-68 |
| RT-12 | TS-41, TS-49, TS-63, TS-76 |
| RT-13 | TS-12, TS-68, TS-82 |
| RT-14 | TS-61 |
| P-1 | TS-05, TS-06, TS-07, TS-81 |
| P-2 | TS-18, TS-31 |
| P-3 | TS-43, TS-44 |
| P-4 | TS-13 |
| P-5 | TS-45, TS-46, TS-47, TS-48, TS-71, TS-72, TS-80, TS-81, TS-84 |
| B1 | TS-64 |
| B2 | TS-42, TS-63 |
| B3 | TS-63 |
| B4 | TS-63 |
| B5 | TS-63 |
| A1 | TS-11, TS-78 |
| A2 | TS-37, TS-63 |
| A3 | TS-34 |
| A4 | TS-23, TS-67 |
| A5 | TS-15, TS-66 |
| D1 | TS-19, TS-23, TS-80 |
| D2 | TS-12 |
| D3 | TS-63 |
| D4 | TS-63 |
| D5 | TS-26 |
| T1 | TS-15, TS-64, TS-65, TS-67, TS-84 |
| T2 | TS-63, TS-68 |
| T3 | TS-15, TS-19, TS-66 |
| T4 | TS-12, TS-68 |
| T5 | TS-61 |

## Not verified against real GCS

**Two-machine check: NOT RUN.** No test bucket exists, and none may be created or borrowed.

| Criterion | What the fake proves | What stays unverified |
|---|---|---|
| AC-02 | Service and routes against the fake; clients against scripted daemons | Real listing, upload and download |
| AC-03 | A second service reads identical fields and body | Round trip between two machines through GCS |
| AC-04 | New id, checks, local file kept | The copy landing in GCS |
| AC-05 | Viewing needs no lock or token | Real read-only permissions and listed metadata |
| AC-07 | One winner when preconditions are enforced | GCS and the adapter enforcing them under contention |
| AC-08 | Holder and start time returned from metadata | Metadata round trip |
| AC-09 | Token and revision refusals | Conditional update and delete, and their error codes |
| AC-10 | Release, then another acquires | That omitted metadata keys are really removed |
| AC-11 | Confirmation and lock removal | The same metadata removal |
| AC-12 | Former holder refused in both race orders | Real preconditions rejecting the late write |
| AC-13 | Journal content and reconciliation rules | Outcomes derived from real versions and metadata |
| AC-14 | Fixed codes and kept edits for injected faults | Real network, permission, expiry and timeout errors |
| AC-15 | Content checks identical to local | The revision-conditional write |
| AC-16 | No sentinel reaches Sebenza's outputs | Real credential errors and client library logging |
| AC-17 | Refusal without authorisation | Release and force unlock taking effect |

AC-01 involves no GCS, and AC-06 is a web and daemon rule. Also unverified: reading public access prevention, and that no network layer resends a write.

## Test Data & Environments

- Synthetic diagrams only: existing UML text and the `minimal.bpmn` fixture. No real PHI or PII.
- Sensitive-text cases use obviously fake values; never a real or expired credential.
- Holder names, bucket and prefix are invented.
- Each test uses its own temporary home, journal and token directory; never `~/.ai/sebenza`.
- The fake, behind `test-fakes`, follows the GCS rules in [technical-architecture.md](./technical-architecture.md) and is shared between services.
- Its faults: not sent, lost before or after applying, applied late, privacy change, and pauses before any write and before a re-read.
- The server takes an injectable store factory, which also counts client creation (TS-02).
- CI needs no Google credentials; adapter tests use anonymous ones. The ignored GCS test takes its bucket only from an explicit argument, never from `~/.ai/sebenza.yaml`.

## Entry & Exit Criteria

- [ ] Entry: a compile-checked client spike confirms both preconditions and disabled retries; otherwise stop and report.
- [ ] Entry: the fake's own tests show stale versions are rejected and every fault can be injected.
- [ ] Entry to adapter work: TS-05 to TS-07, TS-13, TS-18, TS-31 and TS-43 to TS-48 pass.
- [ ] Exit: all P1 and P2 scenarios pass, none skipped except TS-61's release build if the operator declines the push; TS-64 is recorded as NOT RUN.
- [ ] Exit: existing local tests pass unmodified.
- [ ] TS-61's release build needs the branch pushed; ask the operator first, or report it as not run.
- [ ] Exit: over 80% coverage of new code.
- [ ] Exit: `cargo test`, `fmt --check`, `clippy`, `cargo audit`, `npm run check` and `CI=true npm test` are clean.
- [ ] Exit: the final report contains the unverified table and calls no criterion "verified against GCS".

## Coverage Map

Not drawn: 30 use-case rows against 84 scenarios would be unreadable. The traceability tables are authoritative.

## Open Questions

1. With no bucket, remote flows cannot be checked by hand. Proposed: automated evidence replaces the workflow's manual check for them.
