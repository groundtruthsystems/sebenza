# Test Plan — Shared diagram space

[Back to the design](./design.md)

## Strategy

Each check sits at the cheapest level that can fail: Rust unit tests for the store and rules, HTTP
tests for access, refusals, audit and independent imports, CLI tests against a fake daemon, Vitest
for dashboard flows, static tests for bundle splitting and raw HTML, one timing test run by hand, and
a short check in a real browser.

The changes to existing code listed in the application architecture are proved by today's tests passing unedited. There is no new tooling.

Not tested: how good the sensitive-text scan is, a same-user agent bypassing the daemon, and whether
labels actually stop prompt injection.

## Test Levels

| Level | Scope | Tooling and pattern to follow | Where it runs |
|---|---|---|---|
| U: Rust unit | `DiagramSpaceService`, `JsonDirStore` | `cargo test`; `diagram_library_tests.rs` | Local, CI |
| S: server | `/api/diagrams`, access, audit, imports | `cargo test`; `library_e2e_tests.rs` | Local, CI |
| C: CLI | `diagrams` commands | `cargo test`; `diagram_library/tests.rs` | Local, CI |
| F: component | Page, picker, Save to shared, editors | Vitest; `umlLibrary`, `umlNotes`, `BpmnEditor`, `NotesPanel`, `CoordinatorTab` tests | Local, CI |
| T: static | On-demand chunks, raw HTML | Vitest; `umlStatic`, `viewerStatic`, `editorStatic` tests | Local, CI |
| K: contract | API shapes | Vitest; `diagram.contract.test.ts` | Local, CI |
| P: timing | Listing 500 large files | Ignored test; `timed` in `admission_tests.rs` | By hand, release build |
| M: manual | What a simulated DOM cannot show | Release binary, real browser | Operator's machine |

## Scenarios

| ID | Covers | Level | Priority | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| TS-01 | UC-01, UC-02 | U, S | P1 | Given an empty space, when UML and BPMN are created, then 201, listed without body or revision, read back whole | Tests |
| TS-02 | UC-01 | F | P1 | Given New diagram, when each type is drawn with details and saved, then one create carries them and it is listed | Test |
| TS-03 | UC-01a, T-005 | S, F | P1 | Given fake sensitive text in any field, or entity-encoded in UML, when saved, then 422 names fields; confirming saves; the next edit asks again | Tests |
| TS-04 | UC-01b, T-035 | S, F | P1 | Given invalid BPMN or an oversize body, when saved, then a coded refusal, nothing written, canvas kept | Tests |
| TS-05 | UC-01b, field limits | U | P1 | Given each field at and over its limit, then the limit passes, over is refused, tags dedupe, line ends become LF | Table test |
| TS-06 | T-035, 500 cap | U, S | P1 | Given 500 files, some unusable, when creating, then 409 `space_full`; update and delete still work | Tests |
| TS-07 | UC-02 | F | P2 | Given several diagrams, when searching or filtering by type, then only matches show; selecting one previews it | Test |
| TS-08 | UC-02 | F | P2 | Given the list fails or nothing matches, when the page or picker opens, then retry or an empty state shows | Test |
| TS-09 | UC-02a, T-002 | U, S, F | P1 | Given corrupt, oversize, unknown-version and symlinked files, then each is listed with a reason, left untouched, and 404 by id; valid ones beside them still open | Tests |
| TS-10 | UC-03 | S, F | P1 | Given an open UML and BPMN diagram, when the canvas or only description or tags change, then Save works, Close asks first; a changed type is 422 | Tests |
| TS-11 | UC-03a, overwrite risk | S, F | P1 | Given a stale UML and BPMN edit, when saving, then 409; Load theirs replaces canvas and details; Keep mine overwrites only when chosen | Tests |
| TS-12 | UC-03b | F | P1 | Given an open UML and BPMN diagram since deleted, when saving, then refused, canvas kept, and save-as-new creates a new id | Test |
| TS-13 | UC-04 | F | P2 | Given a 120-character title, when duplicated, then a new entry ending " (copy)" opens; the original is unchanged | Test |
| TS-14 | UC-04 | F | P2 | Given a full space or sensitive text, when duplicating, then the refusal or confirmation shows; nothing is created unconfirmed | Test |
| TS-15 | UC-05 | S, F | P1 | Given an imported diagram, when delete is cancelled nothing changes; confirmed, it is gone and the note stays | Tests |
| TS-16 | UC-05 | S, F | P2 | Given a stale revision or a deleted id, when deleting, then 409 or 404 shows and nothing else changes | Tests |
| TS-17 | UC-06, copy risks | S | P1 | Given UML imported into two solutions, when the original is edited then deleted, then both notes stay byte-identical | Test |
| TS-18 | UC-06, copy risks | S | P1 | Given BPMN imported into two solutions, when the original is edited then deleted, then both notes stay byte-identical | Test |
| TS-19 | UC-06, T-006 | F | P1 | Given the picker on an item or solution, when importing with a new title, then one last note has only type, title, body | Tests |
| TS-20 | UC-06a, autosave risk | F | P1 | Given the notes changed, when importing, then refusal shows, notes reload, picker stays; Import again adds one note | Test |
| TS-21 | UC-06a, budget risk | S, F | P1 | Given a diagram over the item's budget, when importing, then `item_budget_exceeded` shows, picker stays, notes unchanged | Tests |
| TS-22 | UC-06, UC-07, closed solution | F, S | P1 | Given a closed solution, then Import and Save to shared are disabled; from a stale tab, the refusal says closed, not "notes changed" | Tests |
| TS-23 | UC-06 | F | P2 | Given a diagram deleted or unusable since listing, when chosen, then the reason shows and no note is added | Test |
| TS-24 | UC-06b, T-005, T-024 | F, S | P1 | Given sensitive text, when importing, then confirm adds and cancel does not; an agent cannot confirm | Tests |
| TS-25 | Hand-edited file | S | P1 | Given a hand-edited file with bad BPMN or sensitive text, when imported, then 422 with the BPMN code or `sensitive_content`, notes unchanged | Test |
| TS-26 | Component links | S, F | P2 | Given UML linked to a component since changed or deleted, when imported, then body is unchanged and the element shows "update" or "unlinked" | Tests |
| TS-27 | UC-07 | F | P1 | Given a UML or BPMN note, when saved to shared, then preview, title and tags show; an entry is added; note unchanged | Test |
| TS-28 | UC-07 | F | P2 | Given a full space or sensitive text, when saving to shared, then refusal or confirmation shows; cancel creates nothing | Test |
| TS-29 | UC-08, T-006 | C | P1 | Given `list`, `get`, `put`, `delete` and `import`, then each sends the right requests; `put` of `get --json` output or a note's JSON creates, sending only accepted fields | Tests |
| TS-48 | UC-08, T-006 | C | P1 | Given `import`, then only type, title (or `--title`) and body are sent; `put --id` uses the file's revision; confirm is sent only when asked | Tests |
| TS-30 | UC-08, T-024 | C | P1 | Given a stale, sensitive, invalid, full or missing reply, or no sign-in, then a non-zero exit names the code | Tests |
| TS-31 | Older daemon | C | P1 | Given a daemon answering 200 with HTML, when any command runs, then it fails and never claims success | Test |
| TS-32 | UC-08a, T-024, T-001 | S | P1 | Given only the control token, when writing, then refused before body or store is read; import succeeds | Test |
| TS-33 | T-001, T-020 | S | P1 | Given a foreign `Host` or `Origin`, when calling any route, then 403; a write or `validate` without a token is 401 | Test |
| TS-34 | T-024, audit | S | P1 | Given allowed and refused writes, then the audit has id, revision and credential class, a confirmed save also logs field and category; never content | Test |
| TS-35 | T-006 | C | P1 | Given instruction-like, multi-line text in every field, when listed or read, then output is labelled data; description and body are fenced | Test |
| TS-36 | T-063 | F | P1 | Given UML naming a remote address, when previewed on page or picker, then no element carries it | Test |
| TS-37 | T-004, T-063 | T | P1 | Given the page, picker and wrappers, then no raw-HTML sink; previews use only the guarded viewers | Static test |
| TS-38 | Bundle size | T | P2 | Given the entry and new page, then no static import reaches the canvas, Mermaid or BPMN libraries | Static test |
| TS-39 | T-002 | S | P1 | Given traversal or malformed ids, when calling id routes, then 400; nothing outside the folder changes | Test |
| TS-40 | T-002, file modes | U | P1 | Given a symlinked folder or file, when listing or reading by id, then refused; a new folder is 0700 and files 0600 | Test |
| TS-41 | UC-01c, T-035 | S, F | P1 | Given `validate` with valid, invalid, oversize or sensitive XML, then ok or a coded refusal; nothing stored. A valid file loads unsaved and saves; a refused one keeps the canvas | Tests |
| TS-42 | Lock, concurrent writes | U | P2 | Given a held lock or racing updates, then reads answer, writes wait, and one update wins | Test |
| TS-43 | API contract | S, K | P1 | Given the new routes, then each has a route-table entry and its replies match the contract | Tests |
| TS-44 | Moves of existing code | U, S, F, T | P1 | Given each move lands alone, when the existing suites run, then all pass with no test file edited | CI, `git diff` |
| TS-45 | Listing target, T-035 | P | P2 | Given 500 maximum-size files, when listed by a release build with a warm cache, then time is recorded against 1 second | Recorded time |
| TS-46 | UC-01, UC-03, UC-06 | M | P1 | Given UML then BPMN drawn by mouse and imported into two solutions, when the original is edited, then copies look unchanged | Sign-off |
| TS-47 | UC-02, T-063 | M | P2 | Given the release binary, when reloading `/inbox/diagrams` and using rail, previews, full screen, then all render; no remote loads | Sign-off |

## Traceability

| Use case | Scenarios |
|---|---|
| UC-01 | TS-01, TS-02, TS-46 |
| UC-01a | TS-03 |
| UC-01b | TS-04, TS-05 |
| UC-01c | TS-41 |
| UC-02 | TS-01, TS-07, TS-08, TS-47 |
| UC-02a | TS-09 |
| UC-03 | TS-10, TS-46 |
| UC-03a | TS-11 |
| UC-03b | TS-12 |
| UC-04 | TS-13, TS-14 |
| UC-05 | TS-15, TS-16 |
| UC-06 | TS-17, TS-18, TS-19, TS-22, TS-23, TS-46 |
| UC-06a | TS-20, TS-21 |
| UC-06b | TS-24 |
| UC-07 | TS-22, TS-27, TS-28 |
| UC-08 | TS-29, TS-30, TS-31, TS-48 |
| UC-08a | TS-32 |

| Threat or risk | Scenarios |
|---|---|
| T-004 script in stored text | TS-37 |
| T-063 remote content | TS-36, TS-37, TS-47 |
| T-001 forged request | TS-32, TS-33 |
| T-035 exhaustion | TS-04, TS-06, TS-41, TS-45; off-thread reads and the validation limit by code review |
| T-002 path or symlink | TS-09, TS-39, TS-40 |
| T-024 agent as operator | TS-24, TS-30, TS-32, TS-34 |
| T-006 prompt injection | TS-19, TS-35, TS-48 |
| T-005 sensitive content | TS-03, TS-24, TS-25 |
| T-020 local reads | TS-33 (rebinding only) |
| Permanent overwrite or delete | TS-11, TS-15, TS-16 |
| Copies are independent | TS-15, TS-17, TS-18 |
| Moves touch working paths | TS-44 |
| 409 misread; stale list; item budget | TS-22; TS-20; TS-21 |
| Bundle growth; raw HTML | TS-38; TS-37 |
| Hand-edited files; component links | TS-06, TS-09, TS-25; TS-26 |
| Routes missing from the table or contract | TS-43 |
| Older daemon; hung lock | TS-31; TS-42 |

| Risk no test can address | Why |
|---|---|
| A copy falls behind unnoticed | Intended; no source is recorded |
| Host lost without a backup | Operational |
| Near-duplicate diagrams | Titles may repeat by design |
| A same-user agent takes the token or edits files | Only sandboxing prevents it |
| A persuasive diagram steers an agent | Depends on the model |
| Local processes can read | Accepted |
| The scan misses PHI | Limit of pattern matching |

## Test Data & Environments

- Diagrams are small invented processes, such as parcel dispatch; no patient, person or customer data.
- Sensitive-text cases reuse the fake strings already in the tests, never a real credential.
- BPMN and UML come from the existing fixtures or minimal hand-written text.
- Files for limits, the cap and timing are generated in temporary folders, not committed.
- No test reads or writes the real `~/.ai/sebenza`.
- Agent cases use the control token without operator sign-in.
- Manual checks use the release binary, a throwaway home folder and two throwaway solutions.

## Entry & Exit Criteria

- [ ] Before the first move, `cargo test`, `npm test` and `npm run check` pass on the base branch.
- [ ] Each move of existing code lands alone with existing test files unedited.
- [ ] TS-01 to TS-44 and TS-48 pass.
- [ ] New code has over 80% coverage.
- [ ] Format, lint, type checks and `npm run build` are clean.
- [ ] The TS-45 time is recorded; over 1 second is raised with the operator.
- [ ] The operator signs off TS-46 and TS-47.

## Coverage Map

Not produced: the traceability tables already show it.

## Open Questions

None; the ones raised are settled in the design documents.
