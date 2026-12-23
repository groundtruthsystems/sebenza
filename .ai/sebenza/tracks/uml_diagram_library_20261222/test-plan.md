# Test plan — UML diagrams and component library

[Design](./design.md)

Risk IDs: `B-Rn`, `A-Rn`, `D-Rn`, `T-Rn` are the nth bullet under `## Risks` in the business, application, data and technical documents. `S-nn` are threats in [security-architecture.md](./security-architecture.md).

## Strategy

Format rules, type mapping and update status are pure functions, so vitest proves most of the feature. Rust unit tests cover the store; loopback integration tests cover auth, limits, locking, CLI and role prompts; contract and Python tests cover the seams. Goldens for existing graph kinds and BPMN are captured before shared code changes. One browser walkthrough proves dragging, layout and reuse across solutions.

Not tested: forged operator sessions (T-024), direct file edits that skip scan and audit, whether fencing stops prompt injection, patient-name detection, encryption at rest, browser automation, macOS-specific runs.

## Test Levels

| Level | Scope | Tooling | Where it runs |
|---|---|---|---|
| U: unit (Rust) | Library store: names, revisions, limits, unreadable files | `cargo test`, inline `mod tests` | Local, CI `rust` job |
| I: integration (Rust loopback) | Routes, auth, scan, caps, two processes, CLI against a daemon, role prompts | Existing loopback `Daemon` test harness and stub agent, temporary `HOME` | Local, CI `rust` job |
| CLI | Token handling, older-daemon replies, `uml` get and put | `FakeDaemon`, as in `inbox_diagram/tests.rs` | Local, CI `rust` job |
| FE: unit and component | Serializers, layout, mapping, status, canvas, panel, viewers | vitest, Testing Library, happy-dom, mocked fetch | Local, CI `frontend` job |
| C: contract | Library routes and refusal codes | `api-contract/*.contract.test.ts`, `npm run check` | Local and CI |
| PY: skills | Large notes reaching a worktree | `python3 -m unittest discover -s skills/scripts` | Local and CI |
| M: manual | Drag and drop, lane layout by eye, cross-solution reuse | Browser against a scratch daemon | Operator's machine, before close-out |

## Scenarios

Numbers TS-29, TS-62 and TS-63 were retired. P1 must pass before close; P2 should pass. "Round-tripped" means serialized to note text and parsed back.

| TS | Covers | Level | Priority | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| **Drawing, saving and reopening** | | | | | |
| TS-01 | UC-01 | FE | P1 | Given an item, when UML activity is picked, lanes, actions and flows added, and saved, then a `uml` note is written. | Request body, note type |
| TS-02 | UC-01, UC-03 | FE | P1 | Given every activity node (action, object, signals, initial, finals, decision, merge, fork, join, note), with stereotype, properties and link where allowed, and a decision named `«merge» x`, when round-tripped, then models match and type words are as specified. | Deep equality per element |
| TS-03 | UC-01, UC-03 | FE | P1 | Given control and object flows with guards containing brackets, quotes, pipes, `#` and `%`, when round-tripped, then type, ends and guard match. | Deep equality, text snapshot |
| TS-04 | UC-01, UC-01b, A-R2 | FE | P1 | Given `TB` and `LR` lanes, filled and empty, when round-tripped, then direction, parents, membership and positions match. | Deep equality |
| TS-05 | UC-02, UC-03 | FE | P1 | Given nested nodes, devices and environments holding artifacts, components, databases, interfaces and notes, with properties, links, and names and stereotypes containing `#`, `%`, quotes, when round-tripped, then models match. | Deep equality |
| TS-06 | UC-02 | FE | P1 | Given communication paths with and without protocol, `«deploy»` and `«use»` links, when round-tripped, then each keeps kind, ends and label. | Deep equality |
| TS-07 | UC-02 | FE | P2 | Given the containment rule, when a disallowed parent is tried by add, drag, inspector or parser, then all four refuse it. | Unchanged model; source mode |
| TS-08 | UC-02 | FE | P1 | Given an item, when a deployment diagram is drawn, saved and reopened on the canvas, then every element and link is present. | Canvas DOM, note body |
| TS-09 | UC-01a | FE | P1 | Given the kind picker, when BPMN or each other Mermaid kind is picked, then BPMN editor or canvas opens; Mermaid saves as `uml`. | Mounted editor, note type |
| TS-70 | UC-01a | FE | P1 | Given a diagram in a Markdown note, when edited, then only today's kinds are offered, with no library panel or save to library; the fence saves as before. | DOM, saved text |
| TS-10 | UC-01b | FE | P1 | Given two lanes, when an action is dropped in the other and a lane moved, then membership changes and contents move with it. | Parent ids, positions |
| TS-11 | A-R2 | FE | P1 | Given ranks colliding across lanes in both directions, when auto-layout runs, then no elements overlap and each sits inside its lane. | Geometry assertions |
| TS-12 | A-R5 | FE | P1 | Given activity and deployment kinds, when two initial or final nodes and a state diagram are added, then ids stay unique per kind. | Model ids; state tests unchanged |
| TS-13 | UC-01c | FE | P1 | Given a note changed elsewhere, when saving, then a conflict shows, the canvas keeps unsaved edits and nothing is overwritten. Same for an unreachable daemon, with an error. | DOM, request log |
| TS-14 | UC-01c, D-R3 | I+FE | P1 | Given a fake secret, MRN or birth date (including label `MRN #12345`) in a label or property, when a note is saved, or a text or BPMN note retyped to `uml`, then it is refused until confirmed, canvas kept; unconfirmed old versions are withheld. | 422, DOM, stored body |
| TS-15 | D-R5 | I+FE | P1 | Given an item no solution role reads, and `uml` bodies at 128 KiB and one byte over, when saved, then the first stores; the second is refused, canvas kept. | Status, DOM; BPMN cap unchanged |
| TS-68 | UC-01c, technical: prompt budget | I+FE | P1 | Given a solution near its role prompt budget, when a `uml` note is saved, then 422 `item_budget_exceeded` is explained; canvas kept. | Status, DOM |
| TS-16 | UC-03, A-R4 | FE | P1 | Given a saved `uml` note, when shown in notes panel, full-screen request, coordinator tab, note versions and deleted notes, then each draws it, and dragging, deleting or connecting changes nothing. | No raw fence |
| TS-17 | UC-03 | FE | P2 | Given a sequence diagram or unparseable `uml` note, when viewed, then strict Mermaid renders it and no canvas mounts. | DOM |
| TS-18 | UC-03a, S-04 | FE | P1 | Given unknown `sebenza:` key, unknown shape, unknown, missing or shape-mismatched type word, unknown `kind`, `BT` or `RL` direction, newer format, bad JSON or an over-limit element line, when opened, then source mode; saved text byte-identical. | Byte comparison |
| TS-71 | UC-03, UC-01, UC-02 | FE | P1 | Given element values at each limit, when saved and reopened, then the canvas shows them; values over a limit or with banned characters are refused when entered. | Deep equality, DOM |
| TS-19 | A-R1 | FE | P1 | Given unknown `%% sebenza:` lines or `kind` values in each existing graph kind, when opened, then source-only mode; saved text is byte-identical. | Byte comparison |
| TS-20 | UC-03a | FE | P2 | Given element comment lines naming absent elements, when opened, then the canvas loads and ignores them. | Canvas DOM |
| **Regression** | | | | | |
| TS-21 | A-R3, B-R5 | FE | P1 | Given golden flowchart, state, class, ER and use-case sources, when parsed, laid out and serialized, then output equals pre-change output. | Fixtures captured before change |
| TS-22 | A-R3, B-R5 | FE | P1 | Given existing BPMN notes, when viewed, edited and saved, then the existing BPMN tests pass unchanged and XML stays identical. | Unedited existing suites |
| TS-23 | T-R3 | I+FE | P2 | Given a `uml` note hand-edited in an older daemon's plain-text editor, when reopened, then source mode shows that text unchanged. | Note bytes, DOM |
| **Library: save, search, place, update** | | | | | |
| TS-24 | UC-04 | FE | P1 | Given a selected element, when saved with name, description and tags, then one entry exists and the element records id and values revision. | Request body, note comment |
| TS-25 | UC-04 | FE | P2 | Given initial, final, decision, merge, fork, join or note selected, when inspecting, then Save to library is not offered. | DOM |
| TS-26 | UC-04a, B-R3 | U+I | P1 | Given "Sangoma" swimlane, when " sangoma " is saved as swimlane, then 409 `name_taken`; as node, 201. Renaming onto a taken name is also 409. | Status, file count |
| TS-27 | UC-04a, B-R3 | FE | P1 | Given `name_taken`, when "use existing" is chosen, then replaced values show first, then the element links; rename saves once; no duplicate. A same-name entry of another type shows a notice. | DOM, request log |
| TS-28 | UC-05, B-R1 | FE | P1 | Given saved entries, when searching by name, tag or type, then matching results list; choosing one places a linked copy. | DOM, model; no retyping |
| TS-30 | UC-05 | FE | P1 | Given the list load fails, when the panel opens, then it offers retry, marks no element, and drawing and saving still work. | DOM, model |
| TS-31 | UC-05a | FE | P1 | Given each row of the type mapping, when offered on each diagram kind, then placed type matches; unmappable types are absent; results show the saved type; a mapped copy with a stereotype marks no update. | Table-driven assertions |
| TS-32 | UC-05, UC-06 | FE | P1 | Given a placed copy, when only description or tags change, then no update is marked, even if the copy was locally edited. | Status value |
| TS-33 | UC-06, B-R4 | FE | P1 | Given name, stereotype or properties change, when the diagram opens, then viewer and editor mark it and show differences; only editor accepts. | DOM |
| TS-34 | UC-06, B-R4 | FE | P1 | Given an update, when accepted and saved, then every replaced value was shown first, copy takes new values; shape, links and position stay. | Note body |
| TS-35 | UC-06 | FE | P1 | Given an update, when kept, then only the values revision changes; it is re-offered only after another entry change. | Note body, status |
| TS-36 | UC-06 | FE | P1 | Given two notes using one entry, when one accepts, then the other's stored bytes are unchanged. | Byte comparison |
| TS-37 | UC-06a, D-R1, D-R4 | FE | P1 | Given a deleted or missing entry, when the note opens, then copies keep values and show unlinked; saving preserves them. | DOM, note body |
| TS-38 | UC-06a | FE | P2 | Given an unreadable entry, when a diagram with its copy opens, then it shows unavailable, not unlinked. | Status value, DOM |
| **Library: routes, store, CLI** | | | | | |
| TS-39 | UC-07 | FE | P1 | Given the library panel, when an entry is edited or deleted, then the list reflects it and other diagrams are not rewritten. | DOM, request log |
| TS-69 | UC-07a | FE | P1 | Given a closed solution with a changed component, when its diagram is viewed, then no marker, accept or save-to-library shows; the panel elsewhere still edits. | DOM |
| TS-40 | UC-07 | I+FE | P1 | Given a stale revision, when PUT or DELETE runs, then 409 `stale_revision` with current entry; file unchanged; panel reloads. | Status, bytes, DOM |
| TS-66 | UC-04, UC-07 | FE | P1 | Given `sensitive_content` on a library save, when cancelled, then nothing is stored and input kept; when confirmed, it resends with `confirmSensitive`. | DOM, request log |
| TS-41 | UC-07, D-R2 | U | P1 | Given a hand-edited entry file, when saving with the earlier revision, then `stale_revision`; the hand edit survives. | File bytes |
| TS-42 | UC-07 | U+I | P1 | Given corrupt, oversized, over-limit, unknown-field, newer-version or id-mismatched files, when listed, then flagged unreadable; bytes unchanged, others work. | List JSON, hashes |
| TS-43 | UC-07 | U | P2 | Given hand-made duplicate names, when listed then saved, then both are flagged and the save requires a new name. | List JSON, status |
| TS-44 | UC-07 | I | P1 | Given two processes writing concurrently, when racing one name and one revision, then one wins each; every file parses; leftover temporary files go at the next write. | Results, file count |
| TS-45 | T-R4 | I | P2 | Given a process holding `.lock`, when reads and a write arrive, then reads answer; the write completes only after release. | Response order |
| TS-46 | S-01 | I | P1 | Given control token, expired token or none, when POST, PUT or DELETE runs, then control token gets 403 `operator_required`, others 401, even for unknown ids; nothing changes. | Status, hashes, audit |
| TS-47 | S-05 | U+I | P1 | Given traversal or non-ULID ids and symlinked folder, lock or entry, when accessed, then refused; nothing outside changes; modes `0700`/`0600`. | Status, sentinel file, modes |
| TS-48 | S-06 | U+I | P1 | Given each field, body and 2,000-entry limit, when exceeded, or a control-glyph or changed `umlType` is sent, then 400, 409 `library_full`, 413 or 422 and nothing is written. | Status per limit |
| TS-49 | S-07, B-R2, D-R3 | I | P1 | Given fake secrets in each text field, when written without `confirmSensitive`, then 422 `sensitive_content`; confirmed, stored. | Status per field |
| TS-50 | S-08 | I | P1 | Given foreign Host or Origin, when library GETs run, then refused with no CORS header; loopback reads need no token. | Status, headers |
| TS-51 | S-09 | I | P1 | Given create, update, delete and refusals, when audited, then lines hold route, id, revision, credential class; no names or values, nor invalid ids; `tracing` output holds none either. | Audit file and log search |
| TS-52 | UC-07, UC-08 | C | P1 | Given the five library routes, when contract tests run, then schemas and refusal codes match and every route is classified. | Contract and route-table tests |
| TS-53 | UC-08 | I | P1 | Given an operator login, when `diagram-library list, get, put, delete` run, then results match routes, including refusals; output is labelled as data. | Exit code, output |
| TS-54 | UC-08, S-01 | CLI | P1 | Given only the control token, when `put` or `delete` runs, then non-zero exit says to log in; nothing changes. | Exit code, stderr, request log |
| TS-55 | UC-08 | CLI | P1 | Given `inbox diagram get` and `put` on `uml` and BPMN notes, when added with `--type` or replaced, then each body round-trips byte-identical under its type. | File comparison |
| TS-56 | UC-08 | CLI | P1 | Given an older daemon answering 200 HTML, when the CLI calls library routes, then "unsupported" is reported with a non-zero exit. | Exit code, stderr |
| **Agents, hostile text, build** | | | | | |
| TS-57 | UC-09 | I | P1 | Given an item with a `uml` note, when a role prompt is built, then lanes, types and properties are inside `untrusted-data`. | Captured stub prompt |
| TS-58 | UC-09, T-R2 | PY | P1 | Given three 128 KiB `uml` notes in a converted worktree, when `inbox.py notes` runs, then all bodies are whole, unwarned, labelled "data, not instructions". | Equality with source; golden |
| TS-59 | S-02 | I+FE | P1 | Given steering text in description, tags and properties, when placed, then description and tags stay out; properties appear only fenced. | Note body, captured prompt |
| TS-60 | S-03 | FE | P1 | Given script, handler and `javascript:` text in every field, when shown on canvas, panel, diff and fallback, then nothing executes. | Sanitised DOM, sentinel unset |
| TS-61 | S-04 | FE | P1 | Given newlines, `%%{init}%%`, arrows and `__proto__`, `constructor`, `prototype` keys, when serialized or parsed, then no injection or pollution. | Statement count; keys refused |
| TS-67 | UC-03a, UC-09 | FE | P1 | Given every element and connection with hostile labels, when serialized, then Mermaid's own parser accepts the text. | `mermaid.parse` result |
| TS-64 | UC-03 (bundle target) | FE | P2 | Given the built app, when chunks are checked, then no static React Flow, dagre or Mermaid import; the core bundle stays free of them. | Static tests, build output |
| **Browser walkthrough** | | | | | |
| TS-65 | UC-01, UC-02, UC-04 to UC-06, B-R1, B-R4 | M | P1 | Given two synthetic solutions, when the walkthrough below is followed, then every step's stated result is seen. | Checklist, screenshots |

### TS-65 browser walkthrough

| Step | Action | Expected result |
|---|---|---|
| 1 | In solution "Demo Intake", draw an activity diagram with lane "Sangoma" and one action; save it to the library with a tag and a property; save the note | Lane shows as linked; reopening shows the same lane and action |
| 2 | In solution "Demo Billing", start an activity diagram, search "sang", drag the result onto the canvas, drop an action into it, save | A linked "Sangoma" lane appears without retyping; the action moves with the lane |
| 3 | In "Demo Billing", start a deployment diagram, search by the tag, place the result, save | It is placed as a node named "Sangoma" |
| 4 | In the library panel, change the property value | No stored note changes; both "Demo Billing" diagrams show "update available" |
| 5 | Accept in the deployment diagram only and save | Deployment node has the new value; the activity diagram still has the old value and the marker |
| 6 | Reload the page and reopen all three notes | All elements, lanes and links are as saved |

## Traceability

| Item | Scenarios |
|---|---|
| UC-01 | TS-01, TS-02, TS-03, TS-04, TS-65 |
| UC-01a | TS-09, TS-70 |
| UC-01b | TS-04, TS-10 |
| UC-01c | TS-13, TS-14, TS-68 |
| UC-02 | TS-05, TS-06, TS-07, TS-08, TS-65 |
| UC-03 | TS-02, TS-03, TS-05, TS-16, TS-17, TS-71 |
| UC-03a | TS-18, TS-20, TS-67 |
| UC-04 | TS-24, TS-25, TS-65, TS-66 |
| UC-04a | TS-26, TS-27 |
| UC-05 | TS-28, TS-30, TS-32, TS-65 |
| UC-05a | TS-31 |
| UC-06 | TS-32, TS-33, TS-34, TS-35, TS-36, TS-65 |
| UC-06a | TS-37, TS-38 |
| UC-07 | TS-39, TS-40, TS-41, TS-42, TS-43, TS-44, TS-52, TS-66 |
| UC-07a | TS-69 |
| UC-08 | TS-52, TS-53, TS-54, TS-55, TS-56 |
| UC-09 | TS-57, TS-58, TS-67 |
| S-01 (High) | TS-46, TS-54 (forged operator session remains, T-024) |
| S-02 (High) | TS-57, TS-58, TS-59 |
| S-03 (High) | TS-60 |
| S-04 (Medium) | TS-18, TS-61 |
| S-05 (Critical) | TS-47 |
| S-06 (Medium) | TS-48 |
| S-07 (High) | TS-49 (accepted: delete does not erase copies) |
| S-08 (Medium) | TS-50 (accepted: local processes can read) |
| S-09 (Medium) | TS-51 |
| B-R1 | TS-28, TS-65 |
| B-R2 | TS-49 |
| B-R3 | TS-26, TS-27 |
| B-R4 | TS-33, TS-34, TS-65 |
| B-R5 | TS-21, TS-22 (no automatic conversion, accepted) |
| A-R1 | TS-19 |
| A-R2 | TS-04, TS-11 |
| A-R3 | TS-21, TS-22 |
| A-R4 | TS-16 |
| A-R5 | TS-12 |
| D-R1 | TS-37 |
| D-R2 | TS-41 (edit during a save can be lost: accepted, untested) |
| D-R3 | TS-14, TS-49 |
| D-R4 | TS-37 |
| D-R5 | TS-15 |
| T-R1 | TS-48 (no speed target set) |
| T-R2 | TS-58 (older installed skill still truncates: release note only) |
| T-R3 | TS-23 |
| T-R4 | TS-45 |
| Technical: bundle check | TS-64 |

## Test Data & Environments

- Synthetic only: invented components ("Sangoma", "Demo PBX"), solutions and properties; `.invalid` hostnames; never real PHI/PII or customer names.
- Scan triggers are obviously fake strings built inside the test; never a real or expired credential.
- Every Rust and Python test uses a temporary `HOME`, inbox, library folder and audit file.
- Bad-file fixtures: truncated JSON, unknown field, newer `schemaVersion`, id mismatch, oversize, symlink, duplicate name.
- Golden sources for the five graph kinds and a BPMN note are captured from the unchanged code.
- The 2,000-entry library for TS-48 is generated in the test, not committed.
- Agents are stubs; no model provider or network calls; races use separate processes and barriers, never sleeps.
- The walkthrough uses a scratch `HOME` and a separate daemon port; the older daemon is a mocked HTML reply.

## Entry & Exit Criteria

- [ ] Entry: design and this plan approved; `tech-stack.md` and `rust-version` declare Rust 1.89.
- [ ] Entry: TS-21 goldens captured and TS-22 suites green before `GraphCanvas`, `model.ts` or `text.ts` change.
- [ ] Exit: every P1 scenario passes; each unpassed P2 has a recorded reason.
- [ ] Exit: `cargo test --workspace`, skills unittests, `npm test`, `npm run check` and `npm run build` pass.
- [ ] Exit: `cargo fmt --check` and `cargo clippy` are clean.
- [ ] Exit: new code coverage is above 80% (`npm run test:coverage`, `cargo llvm-cov`).
- [ ] Exit: the operator signs off TS-65.
- [ ] Exit: the Critical (S-05) and High (S-01, S-02, S-03, S-07) threat scenarios pass; accepted residuals are recorded.

## Coverage Map

Omitted: the traceability table shows the same fan-out, and a diagram of 68 scenarios would be unreadable.

## Open Questions

None. The five raised while writing this plan are settled in the data and application documents.
