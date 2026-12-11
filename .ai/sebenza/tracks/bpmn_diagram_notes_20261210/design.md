# Design — BPMN diagram notes in the inbox

Track `bpmn_diagram_notes_20261210` · inbox item "Sebenza Inbox Solution and BPMN diagramming support".

**Sources:**
- Brief: [`.ai/sebenza/solution-handover.md`](../../solution-handover.md). The approved solution design, revision 3, wins on conflict.
- FR, NFR and AC ids come from the solution item's `requirements.md` (daemon state); the handover quotes AC-01..AC-13 in §3. Inbox acceptance items 1–9 are AC-01..AC-09. TS ids are in [test-plan.md](./test-plan.md).
- c1-P-3 (admission on every brief-growing write) and c1-P-6 (size limits on note routes) are solution-review problems.
- Threat ids come from [`SECURITY.md`](../../SECURITY.md). Open-question numbers Q1–Q8 are kept stable; Q4–Q6 were folded into item 6.

## Overview
Operators can draw, import, export and version BPMN 2.0 diagrams as `diagram` notes on an inbox item. The daemon is the only authority on validity. Every diagram write runs the pipeline (steps 0–4; see Terms) before anything is stored. Solution roles receive each current diagram once, fenced as untrusted data, and the daemon authorises every effect a role reply proposes. Diagrams are never executed.

## Terms
| Term | Meaning |
|---|---|
| FR-02 elements | Start, end and intermediate events; tasks; exclusive and parallel gateways; sequence flows; pools (participants); lanes |
| DI, plane | BPMN layout (diagram interchange). v1 supports one `BPMNDiagram` with one `BPMNPlane`, bound to the collaboration or the single process |
| Pipeline | Diagram writes: 0 size and LF normalisation → 1 hardened parse and sensitive-content scan → 2 XSD → 3 plane DI → 4 admission. Other note writes: the existing size cap, the scan, then step 4 if the brief grows. Steps 0–3 run before the item lock |
| Brief | Everything one role's request carries: the role prompt; the solution documents; the catalogue (the registered-project list, fenced as `project-catalogue`); each note's latest body, fenced; and the reviewer-findings slot (the `review-findings` fence, counted at its maximum size) |
| Scan | The existing `content_scan` (`likely_phi` and secret patterns). It is best-effort pattern matching, not a guarantee |
| Admission | For every solution role (coordinator, system analyst, solutions architect, solution reviewer): `tokens(brief) + max_output ≤ context_window`, else `item_budget_exceeded` |
| Role budget | Optional keys `context_window`, `max_output` and `tokenizer` on the role's entry in `~/.ai/sebenza.yaml`. `tokenizer: bytes` counts one token per byte, an upper bound for byte-level tokenizers; `exact` uses a token-count API, where the conformance table records one for that CLI. Missing keys use `DEFAULT_CONTEXT_WINDOW` (proposed 128,000) and `DEFAULT_MAX_OUTPUT` (proposed 16,384), with a warning (Q8) |
| Item lock | `InboxStore::with_item_lock`, the per-item mutex every draft and solution-document write takes. The separate log lock only serialises appends to one `events.jsonl` |
| Proposal | A change to a note suggested by the coordinator in its reply (`note_proposals`). It waits until the operator applies it (`apply_proposal`); `base_hash` is the note hash it was made against |
| Solution documents | `requirements.md` and `solution-design.md`, which the system analyst and solutions architect write on the solution item |
| Tokens | Control token: held by the UI and agents, checked by `check()` on inbox routes. Operator token: only the operator holds it, checked by `require_operator` on approve and apply routes (`SECURITY.md` T-024) |
| Revision | The item's draft `body_hash`, which changes on every note write. A dispatch records it. A reviewer verdict is dropped if the documents or notes it saw have changed. Solution documents are rejected only on a phase or dispatch mismatch |
| Phase (= stage) | `SolutionPhase` (`crates/common/src/domain/solution.rs:81`): Requirements, Designing, Reviewing, Revising, Escalated, Agreed, Approved, Handover. Moves are checked by `can_move_to` |
| Dispatch | One role job (`RoleJob`, run by `role_runner`). Its dispatch id records item, role, phase and revision. Document writes are checked on dispatch and phase; verdicts and proposals are also checked on the hashes they saw |
| Error code | The machine code in the existing `ApiError` body `{error, code}`. 413 `too_large` while the body streams; 422 for validation, scan and admission; 409 `conflict` for a stale `expectedHash` (the existing PUT field: the SHA-1 note hash the client last read) |
| Conformance table | The per-CLI capability table in `role_runner` (see `tech-stack.md`, "Software factory") |
| Slice 1 | The daemon slice (handover §5 step 1). Its authorisation fixes land before any diagram reaches a role |

## Actors
- **Operator**: a person. Creates, edits, imports, exports, versions and deletes notes.
- **Item viewer**: a person reading item views that only display a diagram.
- **Solution role**: a system (the coordinator, analyst, architect and reviewer agents). Receives the brief and replies with proposals.
- **Daemon**: a system (`sebenza-server` and `common`). Validates, admits, stores, fences and authorises.
- **CLI user**: a person using `sebenza-cli`. `workflow.md` rule 8 requires CLI/UI parity.

## Use Cases
| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Operator | "New diagram" on a solution item | 1. Lazy editor opens 2. Place and connect FR-02 elements 3. Save 4. Pipeline 0–4 5. `diagram` note stored | AC-01, AC-02, AC-03 |
| UC-01a | Daemon | Save fails steps 0–3, or the scan finds secrets or PHI (Q7) | 4xx with one reason; note and history unchanged | AC-07, AC-11 |
| UC-01c | Operator | Save hits the scan (Q7) | 1. 422 `sensitive_content` names category and location, not the text 2. Operator confirms 3. Client resends with `confirm_sensitive: true` and the operator token 4. Saved; the version event records the confirmation | AC-17 |
| UC-01b | Daemon | Save fails step 4 | `item_budget_exceeded`; nothing stored | handover §2.4 |
| UC-02 | Operator | Edit a saved diagram | 1. Reopen (renders as saved) 2. Edit 3. Save as replace 4. Pipeline 5. New version; prior one kept | AC-04, AC-05 |
| UC-02a | Daemon | Stale `expectedHash` (existing request field), or lost admission race | 409 `conflict`, or 422 `item_budget_exceeded`; the client re-reads and may retry | handover §2.4 |
| UC-03 | Operator | "Versions" on a note | 1. List versions 2. Open one read-only | AC-05 |
| UC-03a | Operator | Delete a note | A final version is kept; "Deleted notes" lists it, read-only (no restore in v1), until the item is deleted | Q1 |
| UC-04 | Operator | Import a `.bpmn` file | 1. Client pre-check, then a source dry-run. It refuses on size, parse, scan, or a `schema_invalid` with any reason outside the BPMNDI namespace. DI faults (`di_*`, or DI-only schema reasons) and budget are deferred to the staged candidate 2. A hidden staging modeler loads it 3. Dry-run (`POST …/notes/diagram/validate`) 4. Swap into the editor's unsaved draft 5. Save as UC-01/UC-02 | AC-06 |
| UC-04a | Operator | Pre-check fails (size, DOCTYPE, ENTITY) | Show reason; draft and unsaved edits untouched | AC-07, AC-11 |
| UC-04b | Operator | File has no DI, or fails the plane rules | bpmn-auto-layout in staging, then dry-run | AC-06 |
| UC-04c | Operator | Auto-layout cannot produce valid DI | Client-only reason `layout_unsupported`; draft untouched | handover §2.7 |
| UC-04d | Daemon | Dry-run rejects the staged XML | Show reason; draft and unsaved edits untouched | AC-07 |
| UC-05 | Operator | Export | `.bpmn` via `saveXML({format:true})`; SVG via `saveSVG()` + DOMPurify | AC-06, AC-10 |
| UC-06 | Item viewer | Open an item view that does not edit | Lazy Viewer renders read-only, with watermark | AC-04, AC-09, AC-12 |
| UC-07 | Solution role | Dispatch | 1. Re-render the brief 2. Re-check admission 3. Each current note fenced once, latest only | AC-08 |
| UC-07a | Daemon | Brief no longer fits at dispatch | Fail the job with code `item_budget_exceeded`, naming the role; never truncate | handover §2.4 |
| UC-08 | Daemon | Role reply arrives | Under the item lock, check dispatch id, role, item and phase for every reply, plus the seen hashes (solution-document and note hashes) for verdicts and proposals; apply allowed effects only | handover §2.6 |
| UC-08a | Daemon | Reply asks for approval, carries a transition field, is stale, or targets another item | Reject; state unchanged | handover §2.6 |
| UC-09 | Operator | Add or grow a text note (including a whole-body save) | Step 4 under the item lock. An over-budget item may shrink, never grow (Q3) | operator decision on c1-P-3 |
| UC-10 | CLI user | `sebenza-cli inbox diagram …` | `validate`, `put` from file, `get` (latest or version n), `versions` | `workflow.md` rule 8 |

**Coordinator transitions** (handover §2.6, solution design §5) do not exist in today's reply envelope. The operator decided on 2026-12-10, in this session (review F-1, recorded on the inbox item and carried into the approval request as a change to the approved scope), that none is added here: a transition field is rejected and state is unchanged (TS-30). The missing capability is recorded as a follow-up item.

This diagram approximates a UML use-case diagram.

```mermaid
flowchart LR
  op([Operator])
  iv([Item viewer])
  cli([CLI user])
  role([Solution role - system])
  dmn([Daemon - system])
  op --> UC01[UC-01 Create diagram]
  op --> UC02[UC-02 Edit and version]
  op --> UC03[UC-03 Versions and delete]
  op --> UC04[UC-04 Import .bpmn]
  op --> UC05[UC-05 Export bpmn / SVG]
  op --> UC09[UC-09 Text note admitted]
  iv --> UC06[UC-06 View read-only]
  cli --> UC10[UC-10 CLI diagram commands]
  role --> UC07[UC-07 Receive fenced notes]
  role --> UC08[UC-08 Reply authorised]
  dmn --> UC01a[UC-01a/b Reject save]
  op --> UC01c[UC-01c Confirm sensitive save]
  dmn --> UC07
  dmn --> UC08
  UC04 -.-> UC04x[UC-04a-d Import failures]
```

## Activity
Save and import share the daemon pipeline. Import adds the client staging steps. Steps 0–3 run before the item lock is taken.

```mermaid
flowchart TD
  imp[Import file] --> pre{client pre-check ok?}
  pre -- no --> keep[Show reason, draft untouched]
  pre -- yes --> stg[Staging modeler import]
  stg --> di{DI present and plane-valid?}
  di -- no --> lay[bpmn-auto-layout]
  lay -- fails --> keep
  di -- yes --> dry[POST validate dry-run]
  lay -- ok --> dry
  dry -- reject --> keep
  dry -- pass --> swap[Swap into live draft]
  swap --> save[Save: create or replace]
  edit[Edit in editor] --> save
  save --> s0{0 size <= MAX_DIAGRAM_BYTES}
  s0 -- no --> r[4xx one reason, nothing changed]
  s0 -- yes --> s1{1 hardened parse, caps, scan}
  s1 -- no --> r
  s1 -- yes --> s2{2 XSD valid}
  s2 -- no --> r
  s2 -- yes --> s3{3 plane DI ok}
  s3 -- no --> r
  s3 -- yes --> lk[take item lock]
  lk --> s4{4 every role admits}
  s4 -- no --> r
  s4 -- yes --> st[append note_version, write draft]
```

## Class
```mermaid
classDiagram
  class InboxNote {
    +String id
    +String note_type  %% "diagram" is new
    +String title
    +String body  %% BPMN 2.0 XML with DI
    +hash() String
  }
  class BpmnValidator {
    +validate(xml) Result~Reason~
  }
  class BriefAdmission {
    +admit(notes, candidate, replaces_note_id) Result~Code~  %% replaces: candidate takes that note's place
  }
  class BriefContext {
    <<trait, implemented in sebenza-server>>
    +fixed_parts(item, role) String
  }
  class RoleBudget {
    +u64 context_window
    +u64 max_output
    +Tokenizer tokenizer
  }
  class NoteVersion {
    +String note_id
    +u32 version
    +String body  %% superseded body
  }
  BriefAdmission --> BriefContext : non-note parts
  BriefAdmission --> RoleBudget : one per role
  BriefAdmission --> InboxNote : renders fenced
  BpmnValidator ..> InboxNote : checks body
  InboxNote "1" --> "*" NoteVersion : history (Q1)
```

## Component
The component view lives in [application-architecture.md](./application-architecture.md) and is authoritative.

## Architecture
| Domain | Document | In scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | yes |
| Application | [application-architecture.md](./application-architecture.md) | yes |
| Technical | [technical-architecture.md](./technical-architecture.md) | yes |
| Data | [data-architecture.md](./data-architecture.md) | yes |
| Security | [security-architecture.md](./security-architecture.md) | yes |

## Impact Analysis
- `common`: the `diagram` type, `fence()` and `render_brief` moved in, `BpmnValidator`, `BriefAdmission`, `RoleBudget`, the `InboxService` transaction, and `note_version` events.
- `sebenza-server`: note-route body limit, new routes, every write through the transaction, and the slice-1 fixes ([audit](./security-architecture.md#authorisation-audit-handover-26)).
- New `roxmltree` and a vendored libxml2 build, behind a link spike; vendored OMG XSDs; a CI matrix for all three release targets; `tech-stack.md` updated first.
- `frontend`: lazy `DiagramViewer` and `DiagramEditor`, contract entries, and exact-locked `bpmn-js` and `bpmn-auto-layout`. A new `THIRD_PARTY_NOTICES` file.
- `sebenza-cli`: `inbox diagram validate|put|get|versions`.
- Behaviour change: any note write can be refused for budget (Q3), and a write that hits the sensitive-content scan needs the operator's confirmation (Q7).
- `SECURITY.md` at close-out: T-NEW-1 to T-NEW-10; updates to T-001, T-004, T-005, T-006, T-007, T-008 and T-027.

## Open Questions for Refinement
1. **Q1 (operator, 2026-12-10):** versions are `note_version` events for all note types, with no purge in v1. Each holds a SHA-1 (equal to the audit's `hash_before`) and a SHA-256.
2. **Q2 (operator):** XML is a plain JSON string; the c1-P-6 base64 rule does not apply. An `encoding` field is ignored.
3. **Q3 (operator):** an over-budget item may shrink or stay the same size, never grow. Deletes and reorders are always allowed.
4. **Q7 (operator, revised 2026-12-11 to B):** a save that hits the existing `likely_phi` or secret scan is refused with a warning, and the operator may confirm and save anyway. Only the operator token can confirm; role proposals stay refused. There is no purge: confirmed content stays in history until the item is deleted.
5. **Q8 (operator):** missing role budgets use conservative defaults with a warning (see Terms, Role budget).
6. _(assumption)_ Plane-membership failures use `di_wrong_type`. `MAX_DIAGRAM_BYTES` (128 KiB, provisional) applies to `diagram` notes only.
7. Approval binds solution-document hashes only, not note hashes. Should a diagram edited after review invalidate approval? This is pre-existing behaviour.
8. Who owns tracking libxml2 CVEs, and the licence notice?
9. Does the jsdom SVG shim run real bpmn-js? Decided in the first frontend task, with an automated fallback.
10. Follow-up (operator, F-1): coordinator routing (route, revise, block), assumed by the approved solution design, is not built here.
11. Handover §6 items still stand: the `layout_unsupported` FR-07/AC-06 amendment by the analyst, Camunda attributes dropped on save, and the provisional cap.
