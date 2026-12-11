# Spec — BPMN diagram notes in the inbox

Track `bpmn_diagram_notes_20261210`. Refines [design.md](./design.md), the five architecture documents and [test-plan.md](./test-plan.md). The design and decisions Q1, Q2, Q3, Q7, Q8 and F-1 were approved by the operator on 2026-12-10; Q7 was revised to warn-and-confirm on 2026-12-11.

## Overview
Operators need to describe processes as BPMN 2.0 diagrams on inbox items, and solution roles need to read them safely. This track adds a `diagram` note type with an editor, viewer, import and export. The daemon validates every write, keeps every replaced body as history, checks that each role's brief still fits its budget, and authorises every effect a role reply proposes. Diagrams are never executed.

## Functional Requirements
- FR-01: The note codec accepts `type: diagram` notes holding BPMN 2.0 XML with DI.
- FR-02: Every diagram write runs steps 0–3: size, hardened parse with sensitive-content scan, XSD, plane DI; any failure returns 422 with one code.
- FR-03: The pre-pass rejects DOCTYPE and ENTITY and caps depth and elements before libxml2 runs; libxml2 never loads a DTD or the network.
- FR-04: Note POST, PUT and dry-run have a streaming body limit of `2 × MAX_DIAGRAM_BYTES + 8 KiB`; other routes are unchanged.
- FR-05: `POST /notes/diagram/validate` takes exactly `{xml, replaces_note_id?}`, runs steps 0–4 and stores nothing.
- FR-06: Every note write that grows a role's brief is refused with `item_budget_exceeded` if `tokens(brief) + max_output > context_window` for any solution role.
- FR-07: Writes that shrink or keep an over-budget brief are allowed (Q3).
- FR-08: Role budgets are optional keys; missing ones use 128,000 / 16,384 defaults with a warning naming the role (Q8).
- FR-09: Step 4 and the writes run under `with_item_lock`: admit, append `note_version` durably, then write the draft with its write id.
- FR-10: All write paths (add, update, delete, `apply_proposal`, `save_body`) use that transaction; a byte-equal write is a no-op.
- FR-11: Each replace or delete appends a `note_version` with SHA-1, SHA-256, generation, write id and previous write id; delete ends a generation.
- FR-12: Version list and deleted-notes routes show committed entries only; fetching a version body, the version list and the deleted-notes list need the operator token.
- FR-13: A superseded body that hits the scan is recorded as `withheld` with hashes only.
- FR-14: A scan hit refuses the write with `sensitive_content` naming category and location; the operator token with `confirm_sensitive` saves it (Q7).
- FR-15: Each solution role receives each current note once, latest only, fenced; diagrams use the reversible fence mode and unfence byte-equal.
- FR-16: Every role reply effect is checked against its dispatch (id, role, item, phase); verdicts and proposals also against the hashes they saw.
- FR-17: A coordinator reply with a transition or approval field is rejected and changes nothing (F-1).
- FR-18: Dispatch refuses role launches on a CLI not verified for store isolation once history exists, unless `accept_unverified_history: true`.
- FR-19: The frontend lazy-loads bpmn-js to view (read-only) and edit diagrams, with the watermark visible.
- FR-20: Import pre-checks, dry-runs the source, stages, auto-lays-out DI, dry-runs again, then swaps into the unsaved draft.
- FR-21: Export produces `.bpmn` and sanitised SVG.
- FR-22: `sebenza-cli inbox diagram validate|put|get|versions` matches the API.

## Non-Functional Requirements
- NFR-01: libxml2 is built from vendored source and linked statically on Linux x86_64, Linux aarch64 and macOS aarch64.
- NFR-02: Validation runs outside the item lock behind a semaphore of 2.
- NFR-03: Draft and `events.jsonl` stay mode 0600; no note body reaches logs.
- NFR-04: Existing note requests, responses and role prompts are unchanged (golden tests).
- NFR-05: Coverage of new modules is at least 80%.

## Acceptance Criteria
- AC-01 (FR-19; inbox note "Acceptance Criteria (draft)" 1): create a diagram from the inbox — TS-48.
- AC-02 (FR-19; note 2): place and connect the FR-02 elements — TS-49.
- AC-03 (FR-01, FR-02; note 3): saved body validates as BPMN 2.0 — TS-01, TS-06.
- AC-04 (FR-19; note 4): reopened diagram renders as saved — TS-22, TS-52.
- AC-05 (FR-11, FR-12; note 5): a save creates a retrievable version — TS-17, TS-18, TS-18a, TS-53.
- AC-06 (FR-20, FR-21; note 6): import and export `.bpmn` and SVG — TS-54, TS-56, TS-59, TS-59b.
- AC-07 (FR-02, FR-20; note 7): invalid import errors and changes nothing — TS-02–TS-10, TS-55, TS-57, TS-58, TS-75.
- AC-08 (FR-15; note 8): diagrams reach roles fenced — TS-24, TS-25.
- AC-09 (FR-19; note 9): read-only in non-editing views — TS-46.
- AC-10 (FR-21): opens in bpmn.io (manual, recorded) — TS-64. Camunda Modeler was dropped on 2026-12-11 (no access).
- AC-11 (FR-03): DTD or external entity rejected, nothing fetched — TS-03, TS-05, TS-11, TS-55.
- AC-12 (FR-19): licence recorded, watermark visible — TS-44, TS-45, TS-63.
- AC-13: nothing runs or simulates diagrams — TS-41.
- AC-14 (FR-04, FR-05): size limits and dry-run body exact — TS-21, TS-21a, TS-21b, TS-21c, TS-23, TS-62.
- AC-15 (FR-06–FR-09): admission is exact and race-free — TS-12, TS-13, TS-14, TS-19, TS-20, TS-26, TS-27, TS-69, TS-70, TS-74.
- AC-16 (FR-09–FR-13): history is durable, committed-only and generation-safe — TS-15, TS-16, TS-16b, TS-16c, TS-18b, TS-38, TS-65, TS-71, TS-72, TS-73, TS-77.
- AC-17 (FR-14, NFR-03): sensitive content stored only on operator confirmation, never logged — TS-36, TS-37, TS-39, TS-50, TS-67, TS-72.
- AC-18 (FR-15–FR-18): role replies authorised and role sandbox enforced — TS-28–TS-34, TS-66, TS-68, TS-76.
- AC-19 (FR-19–FR-21): editor and import errors keep the draft — TS-47, TS-50, TS-51, TS-60, TS-61.
- AC-20 (NFR-01, NFR-04): pinned dependencies and static link — TS-35, TS-42, TS-43.
- AC-21 (FR-22): CLI parity — TS-39.
- AC-22 (NFR guidance): timings recorded, non-gating — TS-40.

## Out of Scope
- Coordinator routing (route, revise, block): follow-up item (F-1).
- Executing or simulating diagrams; Camunda extension attributes.
- Purging history or erasing a single note.
- A worker process for libxml2.
- Chore B (follow-up, privacy first, size second): send codex and grok the role prompt on stdin, or through a 0600 temp file in the job scratch dir that is deleted when the job ends, after checking that each pinned CLI supports it; then drop the argv term from `role_runner::prompt_byte_limit`, leaving only `MAX_PROMPT_BYTES`.

## Open Questions
- If the jsdom shim cannot drive the palette (phase 3 spike), the operator decides on a headless-browser level.
- If the libxml2 link spike fails on any target, the operator decides the fallback.
- The analyst still owes the FR-07/AC-06 amendment for `layout_unsupported`.
- Who owns libxml2 CVE tracking and the licence notice.
