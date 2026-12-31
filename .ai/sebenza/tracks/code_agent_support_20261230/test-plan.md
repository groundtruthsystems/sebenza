# Test Plan: built-in code agent support

[Back to design](./design.md)

## Strategy

Each behaviour is tested at the cheapest level that can catch its failure: tables of inputs for decisions, and a stub OpenCode service (loopback HTTP and event stream) with stub CLIs and temporary repositories for routes and processes. Component tests cover controls. Stubs replay the gate V0 fixtures. Manual UAT covers what only the real OpenCode can show.

Gate V0, the manual run of the real CLIs, is complete. Its results are in `tech-stack.md`; it is not repeated here. Automated tests never call a real `opencode` or `agy`.

Claude, Codex and Grok are proven by their existing tests with unchanged expectations.

Not tested: load, macOS with a real OpenCode, providers other than Grok, a process manager stopping a service Sebenza started, host and container sharing one session store, web-origin attacks (TM-01), and attacks by programs already running as the user.

## Test Levels

| Level | Scope | Tooling | Where it runs |
|---|---|---|---|
| Unit | Version and tool detection | `cargo test`, inline modules | Local, CI |
| Contract | Registry against `agent-capabilities.ts`, fixture parsing, protected-agent suites | `cargo test`, vitest | Local, CI |
| Integration | Routes, service client, processes, metadata | `cargo test`, stub service, stub CLIs, temporary repositories | Local, CI |
| Component | Controls, status, session label | vitest, Testing Library | Local, CI |
| Manual UAT | Real OpenCode 2.7 behaviour | Workflow verification protocol | Operator |
| Review | Documents and fixtures | Checklist, secret scan | Before close |

## Scenarios

Priority: P1 blocks release; P2 must pass or be accepted by the operator. Risk numbers follow each architecture document's list; lifecycle numbers follow the rows of the "Service lifecycle" table.

| TS | Covers | Level | Pri | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| TS-01 | UC-01a, Business 1 | Integration | P1 | Given OpenCode missing, unreadable, 1.18.18, 2.7.0, 2.7.1 or 3.0, when a host tab launches, then only 2.7.0 and later start. | Others get 409 naming 2.7.0; no tab, pane or session |
| TS-02 | UC-04, UC-04a | Unit | P1 | Given agy on `PATH`, only in `~/.local/bin` or absent, and each OpenCode version above, when `init` runs, then each is reported. | Versions or "missing"; 2.7.0 required below it or unreadable |
| TS-03 | UC-03, UC-09, Security 4 | Contract | P1 | Given each agent, runtime and a custom `agy`, when the registry loads, then capabilities match the design table and built-in `agy` is absent. | One golden table for registry and frontend fallback, host, Docker, LXC and Apple; summaries carry `supportedRuntimes` and `runtime`; custom `agy` works without warning; `permission_interception` and OpenCode `pinnable_session_id` false |
| TS-04 | UC-03, Application 4 | Component | P1 | Given each capability set and status `unknown`, when panels render, then only supported controls show and `unknown` is labelled. | DOM queries, desktop and mobile; every Rust status list handles `unknown` |
| TS-05 | UC-05, UC-07 | Component | P1 | Given a non-root OpenCode tab selected, when chat and fork show, then chat names the root session and fork the selected one. | Labels; chat sends no tab id; fork sends the selected one; refusal shown |
| TS-06 | UC-01 | Integration | P1 | Given create, open, refresh, restore, fresh agent tab or reviewer tab, when launched, then a confirmed `ses_` id is saved and opened. | Create before save with profile model; reuse on reopen; `--session`; failed create or interrupted write keeps old `meta.json` |
| TS-07 | UC-01, UC-01b, Application 2, Data 1 | Integration | P1 | Given a new or reopened worktree with older sessions, when tabs resolve, then only reopened roots adopt the newest eligible one. | No adoption at a reused path or fresh tab; subagent, other-tab, pre-worktree, foreign skipped; unusable or deleted ids replaced |
| TS-08 | UC-01c | Integration | P1 | Given a failing service or version check, when a worktree reopens, then a root tab refuses; a non-root tab shows the reason. | 409 or 503; tab and id kept; reason in pane; nothing adopted |
| TS-09 | UC-01 | Integration | P1 | Given a leftover `sebenza.js`, matching the recorded hash or changed, when the tab opens, then only the matching file is removed. | File bytes; no new plugin file; `opencode-*` agentctl commands gone |
| TS-10 | UC-03 | Integration | P1 | Given a container OpenCode worktree, when launched and used, then the terminal continues as before and other actions are unavailable. | `--continue`; refusals; history says unavailable; status `unknown`; stub service receives nothing |
| TS-11 | UC-01a | Integration | P1 | Given a container with OpenCode too old, unreadable or missing, when the pane launches, then it prints the 2.7.0 message. | Pane output; OpenCode terminal not started |
| TS-12 | UC-02 | Integration | P1 | Given each status-rule event, when root, other-tab, unsaved or subagent sessions emit it, then only root events change status. | running, awaiting permission, running, idle (succeeded, interrupted), error; Claude worktree with OpenCode tab unchanged |
| TS-13 | UC-02a, Lifecycle 1 | Integration | P1 | Given no service, or a missing or refused password, when viewed or interrupted, then status is unknown and nothing is started. | No `service start`; interrupt 503, panel keeps the turn with the error |
| TS-14 | UC-01, Lifecycle 2, Lifecycle 8 | Integration | P1 | Given no service, when a tab, chat or fork is requested, then `service start` runs once; if it fails, 503. | Call log; port-held message names `opencode service set port`; password removed; no tab |
| TS-15 | UC-02, UC-02a, Lifecycle 3, Lifecycle 4, Technical 3 | Integration | P1 | Given two worktrees, one awaiting permission, when the service stops and returns on a new port, then both show unknown, then recover. | Delays up to 30 s; `service.json` reread; running, awaiting permission or idle as read |
| TS-16 | UC-05b, Lifecycle 5 | Integration | P1 | Given a running turn, when the service dies, then the turn ends with an error and the message is never resent. | One `run` in stub log; error event; status unknown |
| TS-17 | UC-02a, Lifecycle 6, Lifecycle 7, Business 2 | Integration | P1 | Given an upgraded CLI, when the service stays old or returns older or unreadable, then only the latter refuses actions. | 2.7 service carries on, no restart; else status unknown, refusal naming 2.7.0 |
| TS-18 | UC-05, TM-07 | Integration | P1 | Given a root session, when hostile text is sent with bypass off or on, then `run` gets it on stdin and streams. | `--session` root id; `--auto` only with bypass; stream events |
| TS-19 | TM-06 | Integration | P1 | Given server `SEBENZA_*` values, when `run`, `service start`, `session export` or auto-naming spawns, then each gets exactly its environment. | `run`: basic plus pane variables; others: basic only; no control URL or token; auto-naming timeout sends SIGINT before kill |
| TS-20 | UC-05, UC-05b, UC-08 | Contract | P1 | Given the 2.7.0 run and export fixtures, the 1.18.18 error and malformed lines, when parsed, then expected messages, tool states and errors result. | Golden output per fixture; denied and interrupted included |
| TS-21 | UC-05a | Integration | P1 | Given a chat turn open in Sebenza, no usable root session, empty text or old version, when chat is sent, then 409, 409, 400 or 409. | Reason, "reopen the worktree" for no session; no new `run` |
| TS-22 | UC-05b, TM-09 | Integration | P1 | Given an error, bad exit, 15-minute silence, 2-hour total or output past a test cap, when a turn runs, then it ends with an error. | Buffer never exceeds the cap; cap and limits interrupt that session; idle once inactive |
| TS-23 | TM-09 | Integration | P1 | Given an event stream with an oversized line or no data, when Sebenza reads it, then it disconnects, shows unknown and retries with delay. | Buffer within cap; rising delay; other routes respond |
| TS-24 | UC-05b | Integration | P1 | Given `run` killed or Sebenza restarted, when the session stays active, then status is running or awaiting permission, and interrupt works. | Interrupt reaches that id; inactive session shows idle; no resend |
| TS-25 | UC-06, TM-04 | Integration | P1 | Given turns in two worktrees of one repository, when A's first turn is interrupted, then only A's id is interrupted and B still streams. | One interrupt call; A idle only after service reports; B finishes |
| TS-26 | UC-06, Application 5 | Integration | P1 | Given a terminal-started turn or an idle session, when chat requests interrupt, then the root id is stopped or 409 returns. | Interrupt call with root id; 409 only when the service reports nothing running |
| TS-27 | TM-04, TM-05 | Integration | P1 | Given a saved id with shell characters or another directory, when tab open, chat, fork, interrupt or history runs, then none uses it. | No argument, shell command or action call carries it |
| TS-28 | UC-07 | Integration | P1 | Given a root or chosen tab, even in a Claude worktree, when forked by UI or CLI, then the copy opens with `--session <new id>`. | Root without tab id; `tab <branch> new [tabId]` sends `sourceTabId`; source ids unchanged |
| TS-29 | UC-07a, Application 3 | Integration | P1 | Given no saved session, empty session, foreign tab, service down or failed tab open, when forked, then an error and no tab. | 409, 409, 404, 503, error; `meta.json` and panes unchanged |
| TS-30 | UC-08 | Integration | P1 | Given a non-root tab selected, when history is requested, then `opencode session export` runs for the root id and returns the conversation. | Arguments; response; no database access |
| TS-31 | UC-08, Lifecycle 1 | Integration | P1 | Given no saved session, foreign directory, old version, failed export or service down, when history is requested, then a reason shows and nothing starts. | Reason per case; down says open an OpenCode tab; no other conversation |
| TS-32 | TM-02, TM-03 | Integration | P1 | Given an untrustworthy `service.json`, redirect or proxy, when connecting with another listener on the port, then no password leaves. | Cases: non-loopback, readable by others, wrong owner, dead or foreign process; no authorization header; status unknown |
| TS-33 | TM-02, TM-08 | Integration | P1 | Given marker password and transcript, when success, 401, crash and failed-start paths run, then neither marker leaks. | Password absent from logs, arguments, files, errors (including relayed OpenCode text), browser responses; transcript absent from logs |
| TS-34 | UC-09 | Contract | P1 | Given Claude, Codex and Grok, when existing suites run and a non-root tab is forked, then expectations hold and the root is forked. | CI results; test diff review; no `sourceTabId` sent |
| TS-35 | Business 2 | Manual UAT | P1 | Given OpenCode 2.7 auto-naming, when a worktree is created from a prompt, then the branch is named from plain `opencode run` output. | Branch name; one short call |
| TS-36 | UC-10, Data 3, Business 3, Business 4, Security 1, Security 2, Security 4, Security 5, Security 6, TM-10, Technical 1 | Review | P2 | Given the finished change, when documents and fixtures are reviewed, then limits and dangers are stated and no secret remains. | Checklist and scan output |
| TS-37 | UC-01, UC-02, UC-05, UC-06, UC-07, UC-08, Application 1 | Manual UAT | P1 | Given real OpenCode 2.7 on a host, when each flow in Evidence runs, then its stated result is observed. | Open: terminal on named session. Status: running, awaiting permission (repository set to ask for bash), then idle. Chat: reply in panel and terminal. Interrupt: tool stops, idle. Fork: new tab has earlier messages. History: same messages. In-terminal switch: label unchanged |
| TS-38 | UC-01b, Data 2 | Integration | P1 | Given an old tab with no eligible session, when two reopens, or a reopen and a refresh, race, then one session is created. | The other gets 409; terminal argument, `meta.json` and chat use the same id |
| TS-39 | UC-05, UC-05b | Contract | P1 | Given a foreign `sessionID`, an exit 0 without a final step, or an overlap fixture, when decoded, then none appears as a normal success. | Conflict with the line hidden; error; conversation reloaded and shows every message |
| TS-40 | UC-05, UC-05a | Integration | P1 | Given a terminal turn or a Sebenza chat turn running, when chat sends, then the first is accepted with the shared-reply note, the second gets 409. | One `run` in the first case, none in the second; note text |
| TS-41 | UC-03 | Integration | P1 | Given every agent in Docker, LXC and Apple containers, when creation, chat, interrupt or fork is requested directly, then unsupported requests are refused. | Status per agent and runtime matches the golden table; nothing created |

## Traceability

| Use case | Scenarios |
|---|---|
| UC-01 | TS-06, 07, 09, 14, 37 |
| UC-01a | TS-01, 11 |
| UC-01b | TS-07, 38 |
| UC-01c | TS-08 |
| UC-02 | TS-12, 15, 37 |
| UC-02a | TS-13, 15, 17 |
| UC-03 | TS-03, 04, 10, 41 |
| UC-04 | TS-02 |
| UC-04a | TS-02 |
| UC-05 | TS-05, 18, 20, 37, 39, 40 |
| UC-05a | TS-21, 40 |
| UC-05b | TS-16, 20, 22, 24, 39 |
| UC-06 | TS-25, 26, 37 |
| UC-07 | TS-05, 28, 37 |
| UC-07a | TS-29 |
| UC-08 | TS-20, 30, 31, 37 |
| UC-09 | TS-03, 34 |
| UC-10 | TS-36 |

Outcomes are those in the design's "Acceptance Criteria" table.

| Criterion | Outcome | Scenarios or disposition |
|---|---|---|
| AC-01 | Not met | TS-03 shows agy is not built in |
| AC-02 | Not met | No agy terminal is built; nothing to test |
| AC-03 | Not met | No agy status is built; nothing to test |
| AC-04 | Dropped | No agy capabilities; TS-36 checks the documented reason |
| AC-05 | Met | TS-03, 04, 10, 41 |
| AC-06 | Met | TS-02 |
| AC-07 | Dropped | No warning; TS-03 shows a custom `agy` works |
| AC-08 | Met on the host, not in containers | TS-18, 20, 21, 37; older worktrees reopen once |
| AC-09 | Met on the host, not in containers | TS-24, 25, 26 |
| AC-10 | Met on the host, not in containers | TS-28; an empty session still returns 409 (TS-29) |
| AC-11 | Met | TS-29 |
| AC-12 | Met | TS-34 |
| AC-13 | Changed | TS-36: tested agy version and why it is not built in |
| AC-14 | Changed | TS-06, 07, 28: the root keeps its id; an id is saved only once its session exists |
| AC-15 | Changed | TS-03 (`permission_interception`), TS-36 (no real CLI or database in tests); the agy flag check no longer applies |

| Threat | Scenarios |
|---|---|
| TM-01 (Critical) | Not tested: not mitigated in this track; needs operator acceptance, T-010 stays Open |
| TM-02 (High) | TS-32, 33 |
| TM-03 (High) | TS-32 |
| TM-04 (High) | TS-25, 27 |
| TM-05 (High) | TS-27 |
| TM-06 (High) | TS-19 |
| TM-07 (High) | TS-18 |
| TM-08 (High) | TS-33 |
| TM-09 (Medium) | TS-22, 23 |
| TM-10 (High) | TS-36: documented; not mitigated |

| Service lifecycle row | Scenarios |
|---|---|
| 1 Not running: view, history, interrupt | TS-13, 31 |
| 2 Not running: open, chat, fork | TS-14 |
| 3 Stops or crashes | TS-15 |
| 4 Restarts | TS-15 |
| 5 Dies during a chat turn | TS-16 |
| 6 CLI upgraded, service old | TS-17 |
| 7 Returns on another version | TS-17 |
| 8 Port held by another program | TS-14 |

| Risk | Scenarios or disposition |
|---|---|
| Business 1 (1.x users) | TS-01 |
| Business 2 (OpenCode changes) | TS-17, 35 |
| Business 3 (one provider) | TS-36: documented; accepted |
| Business 4 (agy unfulfilled) | TS-36: documented; accepted |
| Application 1 (experimental API) | TS-37; stubs cannot detect a change |
| Application 2 (deleted session) | TS-07 |
| Application 3 (unused fork copy) | TS-29 for no tab; unused copy accepted |
| Application 4 (new status value) | TS-04 |
| Application 5 (interrupt stops terminal turn) | TS-26 |
| Data 1 (unexpected adoption) | TS-07 |
| Data 2 (launch outside the guard) | TS-38 |
| Data 3 (fixture secrets) | TS-36 |
| Security 1 (readable password) | TS-36: documented; accepted |
| Security 2 (commands run unasked) | TS-36: documented; OpenCode default |
| Security 3 (repository plugins) | Not tested: existing warn-only scan, unchanged |
| Security 4 (custom agy) | TS-03, 36 |
| Security 5 (plugins across repositories) | TS-36: documented; behaviour not tested |
| Security 6 (prompt visible in arguments) | TS-36: documented; as today |
| Technical 1 (service stops with Sebenza) | TS-36: documented; not tested under systemd |
| Technical 2 (macOS) | Not tested on real macOS; Open Question 2 |
| Technical 3 (one failure hits all) | TS-15 |
| Technical 4 (shared session store) | Not tested: as today |

## Test Data & Environments

- Synthetic only: made-up prompts, code and passwords; no patient or personal data, real projects or credentials, even expired ones.
- Stubs replay `crates/common/src/adapters/testdata/v0/`; permission and success events are real; only `session.execution.failed`, subagent events and service death are hand-written.
- The stub service can refuse, redirect, stall, flood, die and return on another port with another password.
- Stub CLIs record arguments, stdin, environment and directory, and report a chosen version.
- Each test gets temporary repositories, worktrees, `HOME` and `service.json`; none reads the operator's.
- Silence, total and retry limits and output caps are settable in tests, so no test waits minutes.
- Old metadata with UUID ids, a leftover plugin file and its recorded hash are hand-written.
- UAT uses a throwaway repository, an existing login, no bypass, and few model calls.

## Entry & Exit Criteria

- [ ] Entry: the operator has approved the design, and has answered separately on TM-01, before C2 to C5 are built.
- [ ] Exit: `cargo test --workspace`, `CI=true npm test`, `npm run check`, `cargo fmt --check`, `cargo clippy --all-targets` and the Python skills tests pass.
- [ ] Exit: coverage of new code is above 80%, Rust and frontend, with the figures recorded.
- [ ] Exit: Claude, Codex and Grok expectations are unchanged.
- [ ] Exit: every P1 scenario passes; each unmet P2 is accepted by the operator.
- [ ] Exit: AC-01 to AC-15 are each reported with the outcome above, and any failure named.
- [ ] Exit: fixture review and secret scan are clean.
- [ ] Exit: the operator confirms UAT, recorded as the Workflow requires.

## Coverage Map

Not produced: the traceability tables show every mapping more clearly than a diagram would.

## Open Questions

1. No fixture holds the plain `opencode run` output that auto-naming reads, so only TS-35 proves it. Is one manual call enough?
2. Real OpenCode on macOS, including where `service.json` lives, stays unproven. Does the operator accept that?
3. Failed turns, subagent events and service death rest on assumed stub behaviour. Should UAT also observe any?
4. Rust coverage needs `cargo-llvm-cov`, which is optional. If absent, how is the 80% bar shown?
