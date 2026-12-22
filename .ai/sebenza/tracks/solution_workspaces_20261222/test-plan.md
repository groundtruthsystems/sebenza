# Test Plan — Solution workspaces

Part of [design.md](./design.md). Risk IDs: `B-Rn`, `A-Rn`, `D-Rn`, `T-Rn` are the nth bullet under `## Risks` in the business, application, data and technical documents. `S-nn` are threats in [security-architecture.md](./security-architecture.md).

## Strategy

Rules are proved at the cheapest level that can catch the defect. Rust unit tests cover folds, predicates and entry-state resolution. Loopback integration tests (real router, stub agents) cover auth, freeze, closure, ordering and filesystem effects. Vitest covers rail, workspace, pane, dialog and archive. Manual UAT covers what happy-dom cannot: live tmux, restart, layout and macOS.

`WorktreePane` and the note-state hook get characterisation tests before extraction.

The prerequisite security track owns its own tests; gates TS-01 to TS-04 and TS-26 only prove its effects hold here.

Not tested: control-plane authentication (T-010), forged operator sessions or direct file edits (T-024), tamper evidence, two daemons on one inbox, mixed versions beyond release notes, browser automation.

## Test Levels

| Level | Scope | Tooling | Where it runs |
|---|---|---|---|
| Unit (Rust) | Closure fold, accepted and active predicates, entry states, closure-check codes | `cargo test`, inline `mod tests` | Local, CI `rust` job |
| Integration (Rust loopback) | Routes, auth, freeze, close and reopen, races, ingress, WebSocket upgrades, CLI | `operator_e2e_tests::Daemon`, `stub-role.sh`, `tokio_tungstenite`, tmux, new `solution_workspace_e2e_tests.rs` | Local, CI `rust` job |
| Component (frontend) | Rail, workspace, pane, dialog, archive, client binding, sanitisation | Vitest, Testing Library, happy-dom, mocked fetch, WebSocket and xterm | Local, CI `frontend` job |
| Contract | ts-rest routes and declared 409/422 codes | `npm run check` (local), `api.test.ts` and route tests (CI) | Local and CI |
| Manual / UAT | Real terminals, restart, narrow rail, macOS, release note | Browser against a scratch daemon | Operator's machines, before close-out |

## Scenarios

Levels: U unit, I integration, FE Vitest, C contract, M manual. P1 must pass before close; P2 should pass. "Workspace route" is `GET /api/inbox/{id}/solution/workspace`.

| TS | Covers | Level | Priority | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| TS-01 | Gate, S-01 | I | P1 | Given a foreign Origin, or a foreign Host with matching Origin, when upgrading terminal or agent WebSocket, then refused; same-origin loopback succeeds. | Upgrade statuses; no PTY attach |
| TS-02 | Gate, S-03, B-R2 | I | P1 | Given a closed solution, when the control token deletes it, then refused; all its files remain byte-identical. | Status, file hashes |
| TS-03 | Gate, S-07 | I | P1 | Given a foreign Host, when every inbox GET enumerated from the router is requested, then each is refused. | Status per route |
| TS-04 | Gate, S-06, D-R1 | I | P1 | Given a solution with handover chats, when the operator deletes it or the orphan sweep runs, then chat files are removed. | Directory listing |
| TS-05 | UC-01 | I | P1 | Given approved solutions in each later phase, including `handover`, when `?state=active` is listed, then all show title, phase, projects, request count. | JSON assertions |
| TS-06 | UC-01, B-R4 | FE | P1 | Given two active solutions, when any page renders, then the rail shows both under Worktrees, titled on hover and focus, with badges. | DOM by accessible name |
| TS-07 | UC-01a | I | P1 | Given never-approved solutions, a legacy dropped approved solution and a note, when listing active, then none appear. | Empty list |
| TS-08 | UC-01b | I+FE | P1 | Given an approved solution, when cycled through `revising`, `reviewing`, `escalated`, `agreed`, then always listed; header shows each phase. | JSON per step, header text |
| TS-09 | UC-01 (rail poll) | FE | P1 | Given fake timers, when a solution is approved or closed elsewhere, then the rail adds or drops it without reload; hidden or idle tabs send nothing. | DOM, request log |
| TS-10 | UC-01 (load target) | I | P2 | Given 200 synthetic items, when the active list is requested repeatedly, then p95 is under 200ms with no git or tmux calls. | Timings, command shim log |
| TS-11 | UC-02 | FE | P1 | Given a rail entry, when clicked, then `/inbox/solutions/<id>` shows title, phase and projects. | URL, header DOM |
| TS-12 | UC-02 | FE | P1 | Given a workspace, when Design, Coordinator, Requests and Graph are picked, then each renders that solution and `?page=` survives reload and full screen. | DOM, URL, item id |
| TS-13 | UC-02 | I | P2 | Given the built router, when `/inbox/solutions/<id>` is requested directly, then the SPA is served. | 200, HTML body |
| TS-14 | UC-02 | FE | P2 | Given an unknown id or failed workspace request, when the page loads, then an error shows and no socket opens. | Error text, zero WebSockets |
| TS-15 | UC-02 (note-state hook) | FE | P1 | Given `InboxView` before extraction, when notes are edited, saved, conflicted and switched, then behaviour is identical after. | Same tests pass pre and post |
| TS-16 | UC-02 (full screen) | FE | P2 | Given a workspace page, when a full-screen view opens and closes, then the URL returns to that workspace. | URL, DOM |
| TS-17 | UC-03, A-R1 | FE | P1 | Given the dashboard before extraction, when select, tab, track, mobile chat, upload and Open Session flows run, then behaviour is identical after. | Same tests pass pre and post |
| TS-18 | UC-03, S-05 | I | P1 | Given two projects sharing a branch, when the workspace route is read, then each `live` entry carries its own project's prefix and path. | Entries |
| TS-19 | UC-03 (membership) | U | P1 | Given handovers and `failed` then `created` conversions for one (project, branch), when projected, then one entry exists and `created` wins. | Entry list |
| TS-20 | UC-03 | FE | P1 | Given a `live` entry, when picked, then tabs, terminal and track view work for it, independent of the dashboard's selected branch. | DOM, one WebSocket URL |
| TS-21 | UC-03 | I+FE | P1 | Given a live worktree without a tmux session, when picked, then the pane offers Open Session and using it attaches a terminal. | Button, open request, socket |
| TS-22 | UC-03, A-R2, S-05 | FE | P1 | Given two projects sharing a branch, when switching panes, then every HTTP, upload, track, tab and WebSocket call uses the selected prefix. | All recorded URLs |
| TS-23 | UC-03 | FE | P2 | Given a mounted terminal, when another worktree is picked, then the old socket closes and exactly one stays open. | Mock socket states |
| TS-24 | UC-04, S-08 | FE | P1 | Given a mounted pane, when close is confirmed here or in another tab, then the socket closes and edit controls and Open Session disappear. | Socket state, DOM |
| TS-25 | UC-03, T-R4 | FE | P1 | Given a pending poll or hidden tab, when the timer fires, then nothing new is sent; only the selected project is polled. | Request log, no `EventSource` |
| TS-26 | Gate, S-10 | FE | P1 | Given a hostile track file (script, handler, `javascript:` link, mermaid click), when shown in the pane, then nothing executes. | Sanitised DOM, sentinel unset |
| TS-27 | UC-03a | I+FE | P1 | Given a running `convert` job targeting the entry, with or without an earlier `failed` conversion, when read and picked, then `creating`, no socket. | Entry state, zero WebSockets |
| TS-28 | UC-03a | U | P1 | Given latest conversion `failed` and none `created`, when projected, then the entry is `failed` and carries the error. | Entry state and error |
| TS-29 | UC-03a, S-09, D-R2 | U | P1 | Given removed worktree, other item's origin, or path or branch mismatch, when projected, then `missing`; absent origin with both matching is `live`. | State per fixture |
| TS-30 | UC-03a | FE | P1 | Given `failed` and `missing` entries, when each is picked, then its placeholder (with error if failed) shows and no socket opens. | DOM, zero WebSockets |
| TS-31 | UC-03b | I+FE | P1 | Given drafted, deferred, approved-unconverted and rejected handovers, when opened, then the first three are `pending` and open review; rejected is absent. | Entries, review DOM |
| TS-32 | UC-03c | I+FE | P1 | Given unregistered, unreadable and healthy projects, when opened, then only the first two are `unavailable`, without terminals. | Entry states, DOM |
| TS-33 | UC-04, B-R1 | I | P1 | Given one fixture per code (`busy` to `open_request`), when closure-check runs, then each code returns; clean returns none; nothing changes. | Codes, log unchanged |
| TS-34 | UC-04, B-R1 | I | P1 | Given a never-viewed dirty project, an unavailable one and a hung one, when closure-check runs, then `dirty`, `unknown`, `unknown` within 6s and no `gh` call. | Codes, elapsed time, shim log |
| TS-35 | UC-04, B-R1 | FE | P1 | Given warnings, when the dialog opens, then all list with the request-channel notice; confirm stays enabled; cancel sends no close. | DOM, request log |
| TS-36 | UC-04, D-R4 | I | P1 | Given an operator, when closing with a note, then one `SolutionClosed`; `GET /api/inbox/{id}/solution` shows `closure`; worktrees and archive state unchanged. | Event log, JSON, file hashes |
| TS-37 | UC-04 | I | P1 | Given a closed solution, when close is repeated with another note, then success, still one event and the original note. | Event log |
| TS-38 | UC-04 | I | P2 | Given an unapproved, dropped or unknown item, when close is posted, then 404 (unknown) or 409 `not_accepted`, and nothing is appended. | Status, event log |
| TS-39 | UC-04 | I+FE | P1 | Given a solution with open requests, when closed, then it leaves `?state=active` and the rail, its requests leave summary and badge, and it is marked Closed. | Counts, DOM |
| TS-40 | UC-04a, S-02 | I | P1 | Given no token (401) or the control token (403), when closure-check, close or reopen is called, even for unknown ids, then refused. | Status, log unchanged, audit |
| TS-41 | UC-04a | FE | P1 | Given a signed-out operator, when clicking Close, then sign-in prompts before warnings; cancelling sends nothing; signing in shows the dialog. | Request log, DOM |
| TS-42 | UC-04b | I+FE | P1 | Given a running design or review job, coordinator turn or handover drafting, when close is posted, then 409 `busy`, no event; after it ends or fails, close succeeds. | Status, DOM, event log |
| TS-43 | UC-04b, S-04 | I | P1 | Given forced orderings on the job slot, when conversion wins, then close is `busy` and `conversions[]` records it; when close wins, no worktree is created. | Barrier hooks, frontmatter, worktree list |
| TS-44 | UC-04c, S-06, D-R3 | I | P1 | Given a fake credential-shaped note, when closing without `confirmWarnings`, then 422 `scan_warning` and no event; with it, one event. | Response, event log |
| TS-45 | UC-04c | FE | P1 | Given a scan warning, when shown, then edit or confirm are offered, the note is kept and only confirm sends `confirmWarnings`. | DOM, request bodies |
| TS-46 | S-04, A-R4 | I | P1 | Given a closed solution and one route table that builds the router and drives the test, when each non-exempt mutation is called, then 409 `solution_closed`. | Unclassified route fails; file hashes |
| TS-47 | S-04 (exemptions) | I | P1 | Given a closed solution, when reopen, job-finished and its transcript entry, delivery outcome, conversion back-link, review round record, in-flight chat answer, redaction, operator delete occur, then each succeeds. | Event log, files |
| TS-48 | S-04, T-R2 | I | P1 | Given a closed solution, when `/api/runtime/events` sends a request, or a notice and priority job queued before close run, then no paste, notice or job. | Pane spy, event log, job list |
| TS-49 | UC-04, S-04 | FE | P1 | Given a stale tab with unsaved text, when saving returns 409 `solution_closed`, then the draft is kept and closed state shown. | Editor content, message |
| TS-50 | S-03, D-R3 | I+FE | P1 | Given a closed solution, when the control token redacts a note or closure note (current or earlier cycle), then refused; the operator succeeds; the UI sends operator headers. | Status, JSON, request headers |
| TS-51 | S-11, D-R4 | I | P1 | Given close, reopen and a freeze refusal, when audited, then close/reopen carry credential class, refusals only reach `tracing`, no note text. | Audit file, captured logs |
| TS-52 | UC-04, UC-04b, UC-04c | C | P2 | Given the ts-rest contract, when routes return 409 `busy`, `solution_closed`, `not_accepted` or 422 `scan_warning`, then the client gets typed results. | `npm run check`, `api.test.ts` |
| TS-53 | UC-05 | I+FE | P1 | Given two closed and no active solutions, when "Archived" is opened from the rail group, then both list with close dates. | JSON, DOM |
| TS-54 | UC-05, A-R3, S-08 | FE | P1 | Given a closed solution with live worktrees, when Design, Coordinator, Requests and the inbox item view open, then no edit actions, Open Session, terminal or agent stream. | DOM, zero WebSockets |
| TS-55 | UC-05, B-R3 | I | P1 | Given a closed solution, when worktrees are removed and projects unregistered, then documents, handover instructions, project and branch names remain readable. | Responses |
| TS-56 | UC-05, S-10 | FE | P1 | Given script payloads in title, closure note and archived document, when rendered, then no script, handler or execution. | DOM, sentinel unset |
| TS-57 | S-07 | I | P1 | Given the list and workspace routes, when Host is foreign, then refused without CORS; the list omits paths, note bodies and closure note. | Status, headers, body search |
| TS-58 | UC-06, T-R2 | I | P1 | Given a closed solution, when reopened, then prior phase returns, a notice queued before close is delivered, a refused request is not replayed. | JSON, event log, pane spy |
| TS-59 | UC-06 | FE | P2 | Given an archived solution, when Reopen in its header is clicked, then it returns to the rail; repeat reopen appends nothing. | DOM, event count |
| TS-60 | UC-04, UC-05, UC-06 (CLI parity) | I | P1 | Given a test daemon, when `inbox solution list --state closed`, `show`, `close --note --confirm-warnings`, `reopen` run, then output matches the routes; unsigned close fails. | Exit code, output, events |
| TS-61 | UC-03, T-R3 | M | P1 | UAT: given two real worktrees, when typing, switching, restarting the daemon and opening the dashboard, then pass conditions below hold. | Checklist, screenshots |
| TS-62 | UC-01, UC-02, B-R4, B-R5 | M | P2 | UAT: given 12 active solutions at 1280x600, when using the rail, then pass conditions below hold. | Checklist, screenshots |
| TS-63 | UC-02 to UC-04 (platform) | M | P1 | Given macOS Apple Silicon, when open, terminal, close and reopen run, then all succeed, or a waiver is recorded. | Run record or waiver |
| TS-64 | T-R1, T-R5, D-R5 | M | P2 | Given the release note, when reviewed, then it states rollback, mixed-version, two-daemon, older tab or daemon limits and disk-encryption guidance. | Note text |
| TS-65 | UC-03 (restart) | I | P1 | Given a never-viewed project after daemon restart, when the workspace route is read twice, then first `unavailable` without blocking, later `live`. | Entry states, response time |
| TS-66 | S-04 | U | P1 | Given a closed item, when each append variant and item-locked write runs, then all refuse except allow-listed kinds; a barrier race with close agrees. | Store results, event order |
| TS-67 | UC-04b (behaviour change) | I | P1 | Given a running design job or another project's conversion, when a handover is approved, then 409 `busy`, nothing appended; the slot releases on every error path. | Status, event log, job state |
| TS-68 | UC-01c | I+FE | P1 | Given an accepted solution, when dropped via PATCH, UI or `inbox drop`, then 409 `use_close`, nothing changes, and the UI points to Close. | Status, frontmatter, DOM |
| TS-69 | UC-04b, A-R3 | I | P1 | Given a `convert` job left running on disk, when the daemon restarts and `recover()` runs, then it is interrupted with the partial-worktree hint; phase unchanged. | Job record, phase |
| TS-70 | UC-04b, A-R3 | FE+I | P2 | Given finished and interrupted `convert` jobs, when the Design page renders and jobs are pruned, then both show the `convert` label and step label and count toward `KEEP_JOBS`. | DOM, job store count |

**UAT pass conditions**

- TS-61: each keystroke appears only in the selected worktree's shell; the terminal recovers after a daemon restart on refocus, without page reload; after a tmux server kill, Open Session restores it; any size or zoom coupling with the dashboard is written down.
- TS-62: every entry is identifiable by hover or keyboard focus; all 12 entries and "Archived" are reachable; any solution page or worktree takes at most two clicks from its rail entry.

## Traceability

| Item | Scenarios |
|---|---|
| UC-01 | TS-05, TS-06, TS-09, TS-10, TS-62 |
| UC-01a | TS-07 |
| UC-01c | TS-68 |
| UC-01b | TS-08 |
| UC-02 | TS-11 to TS-16, TS-62, TS-63 |
| UC-03 | TS-17 to TS-23, TS-25, TS-26, TS-61, TS-63, TS-65 |
| UC-03a | TS-27 to TS-30 |
| UC-03b | TS-31 |
| UC-03c | TS-32 |
| UC-04 | TS-24, TS-33 to TS-39, TS-49, TS-52, TS-60, TS-63 |
| UC-04a | TS-40, TS-41 |
| UC-04b | TS-42, TS-43, TS-52, TS-67, TS-69, TS-70 |
| UC-04c | TS-44, TS-45, TS-52 |
| UC-05 | TS-24, TS-53 to TS-56, TS-60 |
| UC-06 | TS-58, TS-59, TS-60 |
| S-01 (Critical) | TS-01 |
| S-02 (High) | TS-40 (forged session remains, T-024) |
| S-03 (High) | TS-02, TS-50 |
| S-04 (High) | TS-43, TS-46 to TS-49, TS-66 |
| S-05 (High) | TS-18, TS-22 |
| S-06 (High) | TS-04, TS-44 |
| S-07 (Medium) | TS-03, TS-57 |
| S-08 (Medium) | TS-24, TS-54 |
| S-09 (Medium) | TS-29 |
| S-10 (High) | TS-26, TS-56 |
| S-11 (Medium) | TS-36, TS-51 |
| B-R1 / B-R2 / B-R3 | TS-33, TS-34, TS-35 / TS-02 / TS-55 |
| B-R4 / B-R5 | TS-06, TS-62 / TS-62 (pile-up and no delivery evidence accepted) |
| A-R1 / A-R2 | TS-17 / TS-22 |
| A-R3 / A-R4 | TS-54, TS-69, TS-70 / TS-43, TS-46, TS-47 |
| D-R1 / D-R2 | TS-04 / TS-29 (hand re-created branch without origin accepted) |
| D-R3 / D-R4 / D-R5 | TS-44, TS-50 / TS-36, TS-51 / TS-64 (accepted limit) |
| T-R1 / T-R2 | TS-64 / TS-48, TS-58 (worktrees keep running: accepted) |
| T-R3 / T-R4 / T-R5 | TS-61 / TS-25 / TS-64 |

## Test Data & Environments

- Synthetic only: invented solution titles, projects and notes; never real PHI/PII or customer names.
- Scan triggers are obviously fake strings built inside the test; never real or expired credentials.
- Each integration test uses temporary `HOME`, inbox, registry, audit file and git repos.
- Agents are `stub-role.sh`; PR state and `gh` are stubbed; no model provider or network calls.
- Two fixture projects share a branch name, with distinct marker files and terminal output.
- Event-log fixtures cover every phase, dropped, repeated close and reopen, and tampered conversions or origin files.
- Race and timeout cases use deterministic barrier hooks and a hanging command shim, never sleeps.
- tmux runs on an isolated socket; UAT uses a scratch `HOME` and a separate daemon port.

## Entry & Exit Criteria

- [ ] Entry: design and this plan approved; `security_hardening_20261222` merged into the base branch; `cargo llvm-cov` installed.
- [ ] Entry: TS-15 and TS-17 pass on unmodified `InboxView.tsx` and `App.tsx` before extraction starts.
- [ ] Exit: every P1 scenario passes, including gates TS-01 to TS-04 and TS-26; each unpassed P2 has a recorded reason.
- [ ] Exit: `cargo test --workspace`, skills unittests, `npm test`, `npm run check` and `npm run build` pass.
- [ ] Exit: `cargo fmt --check` and `cargo clippy --all-targets` are clean.
- [ ] Exit: new code coverage is above 80%, measured by `cargo llvm-cov` and `npm run test:coverage`.
- [ ] Exit: the operator signs off TS-61, TS-62 and TS-64; TS-63 is run on macOS or waived in writing.
- [ ] Exit: no Critical or High threat lacks a passing scenario; the S-02 forged-session residual is recorded as accepted.

## Coverage Map

Omitted: the traceability table shows the same fan-out, and a diagram of 70 scenarios would be unreadable.

## Open Questions

- Is the p95 200ms target a gate or informative on shared CI runners? (TS-10)
- TS-46 needs one route table that builds the router; planning must add that task.
