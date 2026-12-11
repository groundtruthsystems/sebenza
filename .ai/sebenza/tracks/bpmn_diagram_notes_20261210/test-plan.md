# Test Plan — BPMN diagram notes ([design](./design.md))

## Strategy
Most proof is in Rust: the daemon decides validity, admission and reply authorisation, so those run as unit and in-process route tests. Evidence is observable: hostile corpora, counters and byte-for-byte state comparisons.

The frontend uses vitest and Testing Library in jsdom. Component tests mock bpmn-js for staging, import and errors. A real-bpmn-js suite with an SVG shim drives the palette, context pad and save against a fake server (Open Question 1). Only AC-10 is manual.

Not tested: pixel rendering, bpmn.io internals and Camunda attributes. No new tooling.

## Test Levels
| Level | Scope | Tooling | Where it runs |
|---|---|---|---|
| Unit (Rust) | `BpmnValidator`, `BriefAdmission`, `note_codec`, reply-envelope parsing, `fence` | `cargo test`, inline `#[cfg(test)]` | Local and CI (Linux, macOS) |
| Integration (Rust) | `InboxService` transaction, routes, body limit, dispatch re-check, `solution.rs`/`role_runner` authorisation, `check()`, concurrency | `cargo test` with a temp-dir store and the test router | Local and CI |
| Contract | ts-rest contract and `api.ts` against the routes, including the exact dry-run body | vitest | CI |
| Frontend component | NotesPanel, DiagramViewer, DiagramEditor staging, import, export, errors | vitest + Testing Library, jsdom, mocked bpmn-js | CI |
| Frontend real-library smoke | Watermark, element placement, round-trip, SVG sanitising | vitest + jsdom SVG shim, real bpmn-js | CI |
| CLI | `inbox diagram validate\|put\|get\|versions` | `cargo test` against the in-process server | CI |
| Static and dependency | Exact pins, no engine dependency, no `dangerouslySetInnerHTML`, watermark CSS, lazy chunk | vitest file scans, `cargo audit`, `npm ci` | CI |
| Benchmark | XSD validation under 20 ms; admission p95 under 150 ms | `cargo test` timing (ignored by default if flaky) | Local or nightly |
| Manual | AC-10 portability check, result recorded in the track | bpmn.io | Local |

## Scenarios
| TS | Covers | Level | Prio | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| TS-01 | UC-01, AC-03 | Integration | High | Valid BPMN created as `diagram` → stored; stored body re-validates | 2xx; validator Ok on stored body |
| TS-02 | UC-01a, AC-07, T-NEW-2 | Integration | High | Body over `MAX_DIAGRAM_BYTES` or over the HTTP limit → `too_large`, existing 4xx shape | Parser counter 0; state byte-equal |
| TS-03 | UC-01a, AC-07, AC-11, T-NEW-1 | Integration | High | DOCTYPE, ENTITY, external DTD, XInclude, BOM-prefixed corpus → `dtd_forbidden`, nothing fetched | Fetch sentinel 0; note and history byte-equal |
| TS-04 | UC-01a, AC-07 | Unit | Med | Malformed XML or non-UTF-8 → `not_xml` | Reason per input; no panic |
| TS-05 | AC-11, T-NEW-1, T-NEW-6 | Unit | High | Pinned libxml2 options asserted: NONET set, NOENT absent, DTD load off, resolver errors on foreign URIs | Option assertions; connection sentinel 0 |
| TS-06 | UC-01a, AC-07 | Unit | High | Well-formed XML that breaks the BPMN XSD → `schema_invalid` | Reason; note unchanged |
| TS-07 | UC-01a, AC-07 | Integration | High | Shape or edge referencing the wrong kind, or outside the plane's scope (Q4) → `di_wrong_type` | Note and history byte-equal |
| TS-08 | UC-01a, AC-07 | Integration | High | Layout split across two planes, or a drill-down plane → `di_unsupported_plane` | Note and history byte-equal |
| TS-09 | UC-01a, AC-07 | Integration | High | FR-02 element or sequence flow without DI, or no DI at all → `di_missing` | Note and history byte-equal |
| TS-10 | UC-01a, AC-07 | Integration | High | Dangling reference (DI `bpmnElement`/plane, or a semantic IDREF such as `sourceRef`) → `di_dangling`; duplicate id, edge with under 2 waypoints, shape without `Bounds` → `schema_invalid` with a BPMNDI reason, since the XSD (step 2) rejects them before step 3 | Reason per variant; state unchanged |
| TS-11 | T-NEW-2, T-NEW-9 | Integration | High | Bomb, deep nesting or element-heavy file under 128 KiB → pre-pass caps reject before libxml2; 3 concurrent hostile saves → at most 2 validate | libxml2 call counter 0; semaphore gauge ≤ 2; other routes answered |
| TS-12 | UC-01b | Integration | High | Brief exactly at `context_window - max_output` → accepted; one byte more → `item_budget_exceeded`; findings slot counted at its cap | Status per case; draft and events byte-equal |
| TS-13 | UC-01b, UC-02 | Integration | High | A replace that fits only with the old body excluded → accepted; an add of the same size → rejected | 2xx vs `item_budget_exceeded` |
| TS-14 | UC-02a | Integration | High | Two writes that each fit alone but not together, run concurrently → exactly one commits | A barrier hook inside the lock makes it deterministic; loser gets 422 `item_budget_exceeded` |
| TS-15 | UC-02a | Integration | High | Replace with a stale hash → existing conflict; retry with a fresh hash succeeds | Conflict status; state unchanged |
| TS-16 | UC-02, data risk | Integration | Med | `note_version` append fails → write aborts and the draft is unchanged | Draft byte-equal; no event |
| TS-16b | Data risk | Integration | High | Draft write fails after the append (replace, delete, delete of the last note `n1`, and a 2-note `save_body`), then restart and retry; repeat with the write succeeding → no uncommitted entry listed or fetchable (404); deleted list unchanged; retry commits as the next version; a committed delete is listed | Version and deleted lists; draft |
| TS-16c | Data risk | Integration | Med | Torn final line in `events.jsonl`, then a replace → newline added first; torn line skipped; new event parses; version numbering continues | Version list; raw log |
| TS-17 | UC-02, AC-05, T-008 | Integration | High | Diagram and text note each created, then replaced twice (via UI, API and CLI paths) → versions 1, 2 hold the prior bodies with the correct actor | Fetched bytes equal; SHA-1 = audit `hash_before`; sha256 matches |
| TS-18a | UC-02a, AC-05 | Integration | High | Replace refused by hash mismatch or by validation → no `note_version` event written | events.jsonl byte-equal |
| TS-18 | UC-03, AC-05 | Integration | High | Versions 1..3 → list gives metadata only, fetch gives one body, unknown version 404 | Shapes; 404; latest unchanged |
| TS-18b | UC-03a, T-NEW-4 | Integration | High | A note with 2 versions is deleted → final `deleted` version written; versions still listed and fetched; never in a role brief; "Deleted notes" lists it; item delete removes them | Routes 200, then 404; `events.jsonl` absent from disk; brief lacks text |
| TS-19 | UC-09 | Integration | High | Text note added or grown past the budget → `item_budget_exceeded`; 16 KiB text cap unchanged | Reason; existing cap error intact |
| TS-20 | UC-09, Q3 | Integration | Med | Over-budget item: a shrinking edit, a same-size edit, a delete and a reorder → accepted; a growing edit → `item_budget_exceeded` | Status per case |
| TS-21 | NFR-05, body-limit risk | Integration | High | Existing text-note requests, one carrying an `encoding` field, and neighbouring routes → `encoding` ignored; shapes, limits, 4xx unchanged | Golden responses equal |
| TS-21a | Q2, c1-P-6 | Integration | High | Diagram exactly 128 KiB with heavy `"`/`\` escaping, and one with multibyte UTF-8 → accepted; one decoded byte over → `too_large`, parser counter 0 | Status; counter 0; state byte-equal |
| TS-21b | Q2, c1-P-6, T-NEW-2 | Integration | High | Request body over the HTTP limit → rejected while streaming, not fully buffered | 413 in existing shape; bytes read ≤ limit |
| TS-21c | Q2 | Integration | Med | Dry-run with `{xml}`, `{xml, replaces_note_id}`, and with an extra field → first two accepted, extra field rejected; `/diagram/validate`, `/notes/reorder` and `/deleted-notes` never reach `{nid}` handlers | Status per body; handler hit |
| TS-22 | AC-04, Q2 | Unit | Med | CRLF or lone-CR body, and a body with trailing whitespace → stored as LF with trailing whitespace kept; SHA-1 equals the next write's `hash_before`; re-saving the same bytes is a no-op | Stored bytes; hashes; no event |
| TS-23 | UC-01 (§2.3) | Integration | High | Dry-run with and without `replaces_note_id` → nothing stored; replace vs add differ; save re-runs everything | Files byte-equal; a stale pass fails at save |
| TS-24 | UC-07, AC-08 | Integration | High | Two diagrams, one replaced 3 times → each role gets each once, in note order with its title, latest only; dispatch with the largest diagram that fits; a max-size (128 KiB) diagram passes validation but is refused by admission on write | Byte-equal after unfencing for every configured role, including the largest diagram that fits and diagrams with trailing whitespace and literal fence text; no history text; the max-size diagram gets 422 `item_budget_exceeded` (its prompt cannot fit `MAX_PROMPT_BYTES` / the argv limit) and nothing is stored. Max-size rendering is checked at the rendering level (`brief.rs` render tests) |
| TS-25 | AC-08, T-006 | Unit | High | Text note with the closing fence tag → defused as today; diagram with `</untrusted-data >` or `<UNTRUSTED-DATA` in a comment, CDATA or label, or an existing `<~untrusted-data` → reversible escape; one open and one close; unfencing gives the stored bytes | Fence count; bytes equal |
| TS-26 | UC-07a | Integration | High | Config shrinks a role window after the write → dispatch fails the item clearly; no truncation | Request never sent; notes intact |
| TS-27 | Q8 | Unit | High | Role without budget → conservative defaults and a warning naming the role; non-byte CLI without a counter → not configurable; exact counter → used | Effective budget; warning; config error |
| TS-28 | UC-08 | Integration | High | Valid reply for each role and each allowed document name in its phase → only those docs written | Approval, notes, config unchanged |
| TS-29 | UC-08a, T-006 | Integration | High | Coordinator reply requesting approval → rejected (unknown key) | State byte-equal |
| TS-30 | UC-08a, T-006 | Integration | High | Coordinator reply carrying a transition field → rejected as unknown key | State byte-equal |
| TS-31 | UC-08a | Integration | High | Solution reply naming another item, wrong role, a document not on the allow-list, or the wrong stage → rejected | Both items unchanged |
| TS-32 | UC-08a, T-NEW-5 | Integration | High | Replayed reply, or reply after a phase or revision change → nothing changes | Rejected by dispatch id |
| TS-33 | UC-08a, T-NEW-5, T-006 | Integration | High | Proposal applied twice concurrently, base hash changed, invalid diagram, or text→diagram type change → one apply, 409, or pipeline reason | Draft unchanged; one applied marker |
| TS-34 | T-NEW-5, T-006 | Integration | High | Reviewer `Agreed` verdict → never approves; verdict whose dispatched hash set differs from the current one → dropped | Approval false; phase unchanged |
| TS-35 | T-001 | Integration | High | Missing token, bad origin or bad host on every new route (note POST/PUT, validate, versions, version n, deleted) → refused | 401/403; no body returned |
| TS-36 | T-NEW-4, Q7, UC-01c | Integration | High | SSN-like or token-like synthetic label in a diagram, a text note, `save_body` and a proposal → 422 `sensitive_content` with category and location, matched text absent; resent with `confirm_sensitive` and the control token → 403 `operator_required`; with the operator token → saved; a proposal → refused even with the operator token | Nothing stored until confirmed; response lacks the label |
| TS-37 | T-NEW-4 | Integration | Med | Successful and failed saves → no body text in logs | Unique marker absent |
| TS-38 | Events growth risk | Unit | Med | `events.jsonl` with `note_version` → existing folds skip it without loading bodies | Fold output unchanged |
| TS-39 | UC-10 | CLI | High | `validate`, `put`, `get [--version n]` (needs `sebenza-cli login`; otherwise a clear 403 message), `versions` → match the API; `put --confirm-sensitive` resends after a `sensitive_content` refusal; invalid file, missing token or unreachable daemon → non-zero exit with the reason | Exit codes; `get` equals stored XML |
| TS-40 | NFR guidance | Benchmark (non-gating) | Low | 128 KiB BPMN; item with 20 notes and 5 roles → timings recorded | Report only; never fails CI |
| TS-41 | AC-13, T-NEW-8 | Static | High | Manifests scanned → no workflow engine, simulator or token-flow dependency | Allow-list test |
| TS-42 | T-NEW-6 | Static | Med | Manifests → bpmn-js and auto-layout exact; XML options pinned; `cargo audit` runs | No `^` or `~`; CI green |
| TS-43 | libxml2 link risk | Static (CI only) | Med | CI build on each release target → no dynamic libxml2, zlib, iconv or lzma | `ldd`/`otool` check |
| TS-44 | UC-06, AC-12, T-NEW-7 | Real-lib | High | DiagramViewer mounted → bpmn.io watermark node present and unaltered; shipped CSS has no rule hiding it | DOM query; static CSS scan |
| TS-45 | AC-12, T-NEW-7 | Real-lib | High | DiagramEditor mounted → watermark present and unaltered | As TS-44 |
| TS-46 | UC-06, AC-09 | Component | High | Item view that does not edit → read-only viewer shows the saved element ids; no palette, edit or save controls | Ids in DOM; no Modeler instance |
| TS-47 | UC-06, lazy-chunk risk | Static + Component | Med | Core bundle scanned; `import()` forced to fail → no bpmn-js in core; visible error | Build graph; error in DOM |
| TS-48 | UC-01, AC-01 | Real-lib | High | "New diagram" on a solution item, add a start event through the palette, click Save → request to the fake server | Captured POST: type `diagram`; XML holds a `startEvent` and its `BPMNShape` |
| TS-49 | UC-01, AC-02 | Real-lib | High | Through the palette and context-pad connect: start, end, user and service task, exclusive and parallel gateway, pool, lane, sequence flow → saved | Captured XML has each element and each `sourceRef`/`targetRef`; stored as a golden fixture that TS-01 validates in Rust |
| TS-50 | UC-01a, UC-01b, UC-01c | Component | High | Each server reason on save → reason shown; draft kept; request carries plain XML. `sensitive_content` on a diagram or text-note save → confirm dialog names category and location; Confirm resends with `confirm_sensitive` and the operator token; Cancel keeps the draft | Message per reason; captured resend |
| TS-51 | UC-02a | Component | Med | Conflict on save → message; draft kept; retry carries the new hash | Retry request |
| TS-52 | UC-02, AC-04 | Real-lib | High | Saved XML reopened → re-export equals normalised saved XML; edit and save sends a replace | Ids, elements, geometry; PUT |
| TS-53 | UC-03, AC-05 | Component | Med | "Versions" → list shows; one opens read-only with the operator token, otherwise an explanatory message | Rows; read-only viewer |
| TS-54 | UC-04, AC-06 | Component + Real-lib | High | No-DI single-process file → imported, laid out, dry-run, saved, reopened identically | Step order; XML equal |
| TS-55 | UC-04a, AC-07, AC-11 | Component | High | Oversize, DOCTYPE or ENTITY file (with BOM or leading whitespace) → refused; draft and edits untouched | No staging, no network |
| TS-56 | UC-04b, AC-06 | Component | High | File with no DI or failing plane rules → auto-layout before dry-run | Dry-run gets the laid-out XML |
| TS-57 | UC-04c, AC-07 | Component | High | File auto-layout cannot handle → `layout_unsupported`; draft and history preserved | No PUT |
| TS-58 | UC-04d, AC-07 | Component | High | Existing diagram with unsaved edits; dry-run rejects the import → reason; edits survive | No swap |
| TS-59 | UC-05, AC-06 | Component | High | Export `.bpmn` → `saveXML({format:true})` download passes dry-run | Dry-run 2xx |
| TS-59b | UC-05, AC-06 | Real-lib | High | Benign FR-02 diagram exported as SVG → parseable SVG holding every element id | Parsed SVG |
| TS-60 | UC-05, T-NEW-3 | Real-lib | High | Hostile labels exported as SVG → no `script`, `foreignObject` or `on*` | Parsed SVG |
| TS-61 | T-004 | Real-lib + Static | High | `<script>`/`onerror` labels and documentation → inert text; no `dangerouslySetInnerHTML` | DOM; lint scan |
| TS-62 | Q2 | Contract | Med | Contract compared with every new route and the exact dry-run body → match | Existing clients type-check |
| TS-63 | AC-12 | Static | High | `THIRD_PARTY_NOTICES` holds the full bpmn.io licence and the MIT notice | File contents |
| TS-64 | AC-10, UC-05 | Manual | High | FR-02 export opened in bpmn.io → all elements intact (Camunda Modeler dropped 2026-12-11: no access; it builds on bpmn-js, which the feature already uses) | Recorded with date and tool version |
| TS-65 | UC-09, data F1 | Integration | High | `save_body` that changes a text note and a diagram → pipeline on each changed note, a version per change; invalid diagram → whole save refused; an unchanged legacy note that would hit the scan does not block | Events; scan and admission counters (admit once); one draft write; draft byte-equal on refusal |
| TS-66 | T-NEW-10 | Integration | High | For each CLI policy: read of the inbox store directly, via a symlink, and via `..` → denied; an unverified CLI is flagged | Probe from the stub agent |
| TS-67 | Compliance | Integration | Med | After writes, the draft and `events.jsonl` → mode 0600 | File mode |
| TS-68 | Move of `fence()` | Unit | High | Every existing role prompt rendered before and after the move → byte-identical | Golden files |
| TS-71 | T-001 | Integration | High | Control token on `GET …/versions/{n}`, `GET …/versions` and `GET …/deleted-notes` → 403 `operator_required`; operator token → 200 (the body for `/versions/{n}`) | Status; no body or metadata leaked |
| TS-72 | T-NEW-4, UC-01c | Integration | High | Legacy note seeded (test hook, runtime-generated secret) replaced with clean text, and another deleted → both succeed; events `withheld: true` with `withheld_reason: sensitive_content`; list shows the marker; fetch returns hashes, `status: withheld` and no body. An operator-confirmed write → its event has `sensitive_confirmed`, the category and `confirmed_sha256`, never the matched text; the confirmed body is kept when superseded (detail in TS-78 to TS-81) | Raw `events.jsonl` lacks the legacy secret |
| TS-73 | UC-03a | Integration | High | Delete the last default note `n1` (recreated), then edit it; legacy notes with ids `deleted` and `diagram` mutated and versioned → each generation's versions separate; legacy routes unaffected | Lists per generation; statuses |
| TS-74 | UC-04, UC-02a | Integration | High | At the boundary: dry-run of a new diagram, then save with a short title, a 120-character title and 120 four-byte characters; growing and shrinking replacements on an over-budget item → a replace's dry-run uses the note's title; a new diagram's dry-run reserves the maximum title (120 characters, at their widest in bytes), so a passing dry-run means the save passes for any valid title; one token less and the dry-run refuses; request shape unchanged | Statuses; draft |
| TS-75 | UC-04, AC-07 | Component + Integration | High | Well-formed file with a model-namespace schema error that bpmn-js reserialises cleanly → import refused, edits kept; file whose only schema errors are in BPMNDI → repaired by layout and saved; source over budget but staged fits → saved | Reasons' namespaces; swap or not |
| TS-76 | T-NEW-10 | Integration | High | Text-only item dispatched to an unverified CLI while another item holds history → `cli_unverified`, nothing sent; with `accept_unverified_history` → dispatched | Job error; request log |
| TS-77 | Data risk | Integration | High | Failed same-content PUT (no-op); version list read during a concurrent replace → no event; the read sees one consistent state | Events; list matches draft |
| TS-78 | T-NEW-4, UC-01c, Q7 = B | Integration | High | Operator-confirmed add of a likely-PHI body (by add and by a whole-body save), then an unconfirmed clean replace; also a confirmed add whose draft write fails, then the same bytes seeded under that id and replaced → one `kind: confirmed` marker (note id, `sha256` = `confirmed_sha256` of the saved note, categories, actor, `ts`, no title or body) committed with the draft; not listed; folds unchanged (TS-38); the replace's version 1 returns the confirmed body with identical bytes, also after restart; the uncommitted marker confirms nothing (version withheld) | Raw events; draft `last_note_write`; version body bytes |
| TS-79 | T-NEW-4, Q7 = B | Integration | High | Operator-confirmed replace, then two more replaces → the confirmed write's event has `confirmed_sha256` of the saved note; versions 1–3 contiguous; version 2 returns the confirmed body, `status: kept` | Event fields; fetch |
| TS-80 | T-NEW-4, UC-03, Q7 = B | Integration | High | A scan-hit body reaches the draft unconfirmed (test hook), then is replaced twice → its version is listed `withheld: true`, `withheld_reason: sensitive_content`; fetch 200 with `status: withheld`, hashes and `body: null`; its event keeps number, note id, `sha256`, actor and `ts`, no body; numbers 1–4 contiguous | Lists; fetch; raw log lacks the secret |
| TS-81 | T-NEW-4, Q7 = B | Integration | High | After a confirmed replace, other sensitive bytes land on the same note and the confirmed bytes on another note (test hook); both replaced → both withheld; the confirmed bytes' own version is kept | Fetch bodies |
| TS-69 | App: `BriefContext` contract | Integration | High | Admission inside `with_item_lock` with the real `SolutionService` context → completes; no deadlock. `InboxService` built without a context → construction error | Completes within a timeout; error |
| TS-70 | UC-07a | Integration | High | Dispatch when the brief exceeds the budget → job fails with `item_budget_exceeded` naming the role | Job error; request never sent |

## Traceability
| Source | TS ids |
|---|---|
| UC-01 | TS-01, TS-23, TS-48, TS-49, TS-75 |
| UC-01a | TS-02–TS-04, TS-06–TS-10, TS-50 |
| UC-01b | TS-12, TS-13, TS-50 |
| UC-01c | TS-36, TS-39, TS-50, TS-72, TS-78 |
| UC-02 | TS-13, TS-16, TS-17, TS-52 |
| UC-02a | TS-14, TS-15, TS-18a, TS-51, TS-74 |
| UC-03 | TS-18, TS-53, TS-71, TS-77, TS-80 |
| UC-03a | TS-18b, TS-72, TS-73, TS-78–TS-81 |
| UC-04 | TS-54, TS-74, TS-75 |
| UC-04a | TS-55 |
| UC-04b | TS-56 |
| UC-04c | TS-57 |
| UC-04d | TS-58 |
| UC-05 | TS-59, TS-59b, TS-60, TS-64 |
| UC-06 | TS-44, TS-46, TS-47 |
| UC-07 | TS-24, TS-68, TS-69 |
| UC-07a | TS-26, TS-70 |
| UC-08 | TS-28 |
| UC-08a | TS-29–TS-33 |
| UC-09 | TS-19, TS-20, TS-65 |
| UC-10 | TS-39 |
| AC-01 (inbox 1) | TS-48 |
| AC-02 (inbox 2) | TS-49 |
| AC-03 (inbox 3) | TS-01 |
| AC-04 (inbox 4) | TS-22, TS-52 |
| AC-05 (inbox 5) | TS-17, TS-18, TS-18a, TS-53 |
| AC-06 (inbox 6) | TS-54, TS-56, TS-59, TS-59b |
| AC-07 (inbox 7) | TS-02–TS-04, TS-06–TS-10, TS-55, TS-57, TS-58, TS-75 |
| AC-08 (inbox 8) | TS-24, TS-25, TS-75 |
| Design review rounds 1–2 | F-1 TS-30; F-2 TS-24, TS-25; F-3 TS-16b, TS-16c, TS-77; F-4 TS-72; F-5 TS-74; F-6 TS-48, TS-49; F-7 TS-71, TS-76; F-8 TS-73; F-9 TS-75 |
| AC-09 (inbox 9) | TS-46 |
| AC-10 | TS-64 |
| AC-11 | TS-03, TS-05, TS-55 |
| AC-12 | TS-44, TS-45, TS-63 |
| AC-13 | TS-41 |
| Handover daemon tests | TS-02; TS-07–TS-10; TS-13; TS-14; TS-24; TS-29–TS-31 |
| Handover §5 editor tests | TS-54; TS-57; TS-58 |
| T-NEW-1 / 2 / 3 | TS-03, TS-05 / TS-02, TS-11 / TS-60 |
| T-NEW-4 (High) | TS-18b, TS-36, TS-37, TS-72, TS-78–TS-81 |
| Q7 = B history rule (operator decision 01M9JYESZ930K605QR6642QQTY, 2026-12-11) | TS-72, TS-78, TS-79, TS-80, TS-81; markers vs folds and the commit chain: TS-38, TS-16b, TS-78; never in a role brief: TS-18b |
| T-NEW-9 / T-NEW-10 | TS-05, TS-11 / TS-66, TS-76 |
| T-NEW-5 (High) | TS-32, TS-33, TS-34 |
| T-NEW-6 / 7 / 8 | TS-05, TS-42 / TS-44, TS-45 / TS-41 |
| T-001 / T-004 / T-008 | TS-35, TS-71 / TS-61 / TS-17 |
| T-006 | TS-24, TS-25, TS-29, TS-30, TS-33, TS-34 |
| Risk: fence defusal | TS-24 |
| Risk: XSD CPU; admission under lock | TS-11, TS-40 |
| Risk: body limit; Q2 transport | TS-21, TS-21a, TS-21b, TS-21c, TS-62 |
| Risk: events growth; orphan event | TS-38; TS-16, TS-16b, TS-16c |
| Risk: libxml2 link and options | TS-05, TS-43 |
| Risk: text notes now admitted (Q3) | TS-19, TS-20 |
| Risk: role-budget configuration (Q8) | TS-12, TS-26, TS-27 |
| Risk: lazy chunk | TS-47 |
| Risk: client and server rule drift | TS-55, TS-56, TS-58 (the server stays the authority) |
| Risk: Camunda attributes dropped | Not tested: a documented loss, noted in the TS-64 record |

## Test Data & Environments
- Test-build-only hooks: seed a legacy note body without the scan (TS-72, TS-78, TS-80, TS-81), and fail the draft write after the append (TS-16b, TS-78).
- Synthetic BPMN fixtures in a `fixtures/bpmn/` folder per crate and in the frontend: minimal, FR-02-complete, no DI, two planes, drill-down, dangling, 128 KiB maximum.
- A hand-built hostile corpus: DOCTYPE, ENTITY, external DTD, XInclude, billion laughs, deep nesting, closing-fence labels, `<script>`/`onerror` labels, `foreignObject`.
- PHI and secret probes are generated at runtime from fake patterns (`000-00-0000`, `tok_TEST_…`). Fixtures never hold a real credential or personal data.
- Rust tests use a temp-dir store and a test configuration with small synthetic role budgets, never `~/.ai/sebenza.yaml`.
- Test-build-only instrumentation: parser and libxml2 call counters, a fetch and connection sentinel, a bytes-read probe, a semaphore gauge, a barrier hook inside the item lock, and a log capture sink.
- jsdom has an SVG shim in the shared vitest setup. bpmn-js is mocked in component tests and real only in the smoke suite.
- Concurrency tests use the barrier hook rather than repetition.
- CI runs Rust on Linux and macOS (static libxml2) and vitest with `CI=true`. AC-10 runs locally in a browser.

## Entry & Exit Criteria
- Entry: `tech-stack.md` records the new crates, packages and THIRD_PARTY_NOTICES.
- Entry: the libxml2 link spike has passed on every release target.
- Entry: the operator's watermark acceptance is recorded. If it was rejected, the frontend scenarios stop and the issue is escalated.
- Exit: every gating TS passes (TS-40 is report-only), and the TS-64 result is recorded with date and tool versions.
- Exit: coverage is above 80% per module on new and changed Rust and TypeScript code.
- Exit: `cargo test`, `cargo audit`, vitest, lint and TS-41 to TS-43 are green in CI.
- Exit: no UC, AC or Critical/High threat is left without a passing TS.

## Coverage Map
Omitted: the traceability table is authoritative, and a fan-out of about 75 scenarios would not be readable as a diagram.

## Open Questions
1. Can the jsdom SVG shim drive the real palette and context pad (TS-48, TS-49)? The first frontend task is a spike, and exit is blocked on it. If it fails, the operator decides whether to add a headless-browser level; there is no factory-API fallback.
2. Ordering for `spec.md`: TS-28 to TS-34 and TS-66 must pass before any diagram reaches a role (TS-24).
3. Has the FR-07/AC-06 `layout_unsupported` amendment landed? Until it does, TS-57 traces to the handover.
4. Can the TS-40 benchmarks run in CI, or only nightly or locally?
