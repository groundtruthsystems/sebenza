# Security Architecture — BPMN diagram notes ([design](./design.md))

## Narrative
Diagram XML is untrusted at four boundaries: the browser write, the role prompt, the viewer render and the file import or export.

- **Writes.** Every new route goes through the existing `check()` guard (control token, origin and host). Approval, merge and applying a proposal stay on `require_operator` (the operator token). Version reads are authenticated but not audited, an accepted Low risk.
- **Sensitive content.** History now keeps full prior bodies (Q1), so the save-time `likely_phi` and secret scan refuses a hit and the operator alone may confirm it (Q7, revised 2026-12-11). Agents hold only the control token, so they cannot confirm. Deleting the item is the only erasure path. Erasing a single note is not supported.
- **Prompts.** `fence()` is hygiene only. The control is the daemon authorising each effect against its dispatch. The audit below found gaps that slice 1 closes before any diagram reaches a role.
- **Render.** Labels are SVG text; documentation and SVG export go through DOMPurify.

## Diagram
```mermaid
flowchart LR
  subgraph Untrusted["Untrusted: files, browser, role replies"]
    F[.bpmn file]
    B[Browser SPA]
    R[Role reply]
  end
  subgraph Daemon["Daemon: loopback, control token"]
    G[check: token, origin, host]
    V[Size, pre-pass caps, scan, libxml2 XSD, plane DI]
    A[Admission under item lock]
    X[authorise_reply: dispatch id, role, item, phase; hashes for verdicts and proposals]
    P[render_brief + fence]
  end
  subgraph Store["Local store: 0600, outside role sandboxes"]
    N[(Draft: latest notes)]
    E[(events.jsonl: note_version)]
  end
  subgraph Op["Operator token"]
    O[Approve, merge, apply proposal]
  end
  F -- pre-check --> B
  B -- "JSON + control token" --> G --> V --> A --> N
  A --> E
  N --> P -- fenced data --> R
  R -- proposal only --> X -- allowed docs --> N
  O -- "via InboxService pipeline" --> N
```

## Decisions
- `check()` guards every new note write and the dry-run. Fetching a version body, listing a note's versions and listing deleted notes need the operator token (`require_operator`), because agents hold the control token (T-024, T-037); without it the answer is 401/403 with no metadata.
- The pre-pass rejects DOCTYPE and ENTITY and caps depth and elements before libxml2 runs. Parser options are pinned and tested, and the fetch and parser counters are tested at 0.
- The Q7 scan runs in step 1 on every note write, including `save_body` and `apply_proposal`, and refuses with `sensitive_content` (category and location, never the text). `confirm_sensitive` is honoured only with the operator token and never for a proposal. A confirmation is logged with item, note and category only, and recorded on the version event.
- Every reply effect is bound to its dispatch (id, role, item, phase), re-checked under the item lock. A reviewer verdict is bound to the hashes of the documents and notes it saw; a proposal to its `base_hash`.
- Frontend: no `dangerouslySetInnerHTML` on diagram text; exact locks and `npm ci`; the watermark is kept.

## Risks
- **High:** a role CLI with filesystem read access could see history (T-NEW-10).
- **High:** until the slice-1 fixes land, an injected diagram could win a stale `Agreed` verdict or a stale document write (T-NEW-5). Gate: TS-28 to TS-34 and TS-66 pass before any diagram reaches a role. A CLI left unverified closes as Accepted, not Mitigated.
- **Medium:** libxml2 is C code that parses attacker input inside the process that holds the tokens (T-NEW-9). The caps and the semaphore bound it. A worker process is deferred until a libxml2 CVE reaches a parse path. Acceptance is asked for in this track's design approval request.
- **Medium:** approval does not bind note hashes (design open question 7).
- **Medium (accepted for this track):** codex and grok receive the role prompt in argv, so while an agent runs, other local processes can read it through `ps` and `/proc/<pid>/cmdline`. That includes note content holding `likely_phi` that the operator confirmed under Q7 (T-NEW-4). The same argv limit also caps the dispatchable size (`technical-architecture.md`, Prompts in argv). Follow-up chore B removes it; the reason is privacy first and size second.

## Threat Model
| id | STRIDE | Threat | Mitigation | Test |
|---|---|---|---|---|
| T-NEW-1 | T | XXE through a DTD or external entity | Pre-pass reject; pinned parser; vendored resolver | TS-03, TS-05 |
| T-NEW-2 | D | XML bomb or oversize body (related to T-035) | Streaming limit, size checked before XML, depth and element caps, semaphore | TS-02, TS-11, TS-21b |
| T-NEW-3 | T | Hostile SVG export | DOMPurify SVG profile | TS-60 |
| T-NEW-4 | I | PHI or secrets persist in versions (T-005, T-007 now cover history) | Save-time scan refuses a hit unless the operator confirms (Q7); a superseded body that hits is withheld from history (event, number and reason kept, no body) unless its sha256 matches content the operator confirmed; item deletion erases; history never sent to roles | TS-36, TS-37, TS-18b, TS-72 |
| T-NEW-5 | T | Stale or replayed reply; proposal applied twice or over newer edits | Dispatch binding; proposal `base_hash`; applied marker (an `applied` event in `events.jsonl`) written under the lock | TS-32, TS-33, TS-34 |
| T-NEW-6 | T | Compromised npm package or crate | Exact locks, lockfile review, `cargo audit` | TS-42 |
| T-NEW-7 | T | Watermark removed (licence breach) | Watermark untouched; THIRD_PARTY_NOTICES | TS-44, TS-45, TS-63 |
| T-NEW-8 | E | Diagram executed or simulated | Modeler, Viewer and auto-layout only | TS-41 |
| T-NEW-9 | E | Memory-safety bug in libxml2 reachable by input | Pre-pass caps, pinned and patched version, semaphore; residual risk accepted | TS-05, TS-11 |
| T-NEW-10 | I | Role agent reads `events.jsonl` or drafts from disk (affects drafts today too) | claude already denies `Read(~/.ai/**)` (`role_runner/mod.rs:248`). grok and codex have no path deny: slice 1 adds one where the CLI supports it. Once any item holds retained history, dispatch refuses every role launch on a CLI not verified for store isolation (`cli_unverified`), whatever item it is for, unless the operator sets `accept_unverified_history: true` on that role. This changes existing grok and codex role setups | TS-66 per CLI, TS-76 |
| T-001 (upd) | E | Cross-origin write or history read | `check()` on all new routes; version bodies operator-only | TS-35, TS-71 |
| T-004 (upd) | T | Stored XSS through labels or documentation | SVG text nodes; DOMPurify; no raw HTML | TS-61 |
| T-006 / T-027 (upd) | E | Label injection steers a role | `fence()` defusal plus `authorise_reply` | TS-25, TS-29–TS-34 |
| T-008 (upd) | R | Replace not attributable | Proposal origin is recorded (mitigated); `caller` is self-declared (best-effort) | TS-17 |

## Authorisation audit (handover §2.6)
| Check | State | Evidence → slice-1 fix |
|---|---|---|
| Solution role: schema, role name, document allow-list | Enforced | `output.rs:79-90, 206-211, 153-180` |
| Solution role: dispatched item | By construction | The reply has no item field; `RoleJob.item_id` (`solution.rs:487-501`). A test is added |
| Solution role: matching phase | **Gap** | `write_docs` overwrites without a check (`solution.rs:956-963`) → check dispatch and phase under the lock |
| Reviewer: verdict never approves | Enforced | Only the operator approves (`solution.rs:1481`) |
| Reviewer: verdict bound to its round | **Gap** | `phase_to` checks only `can_move_to` (`solution.rs:421-431`) → bind the verdict to the dispatched hash set; drop it on mismatch |
| Coordinator: transitions | Not in the code | The envelope allows only `reply`, `note_proposals` and `problem_resolutions` (`output.rs:231`). None is added; a transition field is rejected as unknown |
| Coordinator: approve, merge, delete, config | Enforced | No such fields |
| Coordinator: apply bound to revision | **Gap** | `apply_proposal` reads the current hash (`solution.rs:743`), and its "already applied" check is outside the lock (`:714`) → store `base_hash`, return 409 on change, record the applied marker under the lock |
| Coordinator: proposal passes the pipeline | **Gap until slice 1** | `apply_proposal` goes through the `InboxService` transaction, so a changed `note_type` is re-validated |
| Stale or replayed replies | **Gap** | No dispatch id → mint one per `RoleJob` |

## Compliance
- Sebenza is a developer tool, not a clinical system. The Q7 scan is best-effort: undetected or operator-confirmed PHI persists in history until the item is deleted, and confirmed content reaches roles in the brief. Single-note erasure is not supported (accepted, Q7, revised 2026-12-11).
- Roles get the latest body only, never history.
- Store files are mode 0600 (asserted by TS-67), the daemon is loopback by default, and fixtures hold no PHI.
- Licence: the bpmn-js licence requires the visible bpmn.io watermark (UC-06) and its text goes in THIRD_PARTY_NOTICES; bpmn-auto-layout is MIT.
