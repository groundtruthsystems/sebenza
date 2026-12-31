# Completion notes: built-in code agent support

## Release blockers

- [ ] **T-010 (Critical, Open) must be fixed before any release that includes this track.** The
  operator accepted it on 2026-12-31 for implementing this track only (request
  `01MB55FZ7B0B1YZB6RB1BHCC6W`), not for release. The fix is a separate item, drafted in
  [t010-fix-draft.md](./t010-fix-draft.md), and is not part of this track. Do not mark T-010 as
  mitigated when this track closes.

## Limits set with that acceptance

- No check for all project routes here, and no change to Claude, Codex or Grok routes for it.
- Only the OpenCode routes the design needs, registered in `route_table.rs` with the other project
  routes. The design needs no new route path. No cross-origin (CORS) setting is loosened.
- No route returns the OpenCode service password or passes arbitrary requests to the service.
- If OpenCode chat turns out to allow something the existing routes do not, stop that part and tell
  the operator.

## Plan limits widened before approval (2026-12-31)

- Commit `626bebc` (phase-1-task-1) changed `.ai/sebenza/SECURITY.md` and `.ai/sebenza/tech-stack.md`
  before the plan allowed them. The operator accepted this (request `01MB6AAQB353D5E9J9HJZXGPPX`); the
  commit stays as it is, and the plan now lists both files for that task.
- Conditions on shared files:
  - `inbox_runner.rs`: only the per-worktree guard. Claude, Codex and Grok creation behaves as before.
  - `sandbox.rs`: only OpenCode's terminal-only container launch. No change to mounts, network access,
    credentials or permissions for any agent.
  - `conversation_router.rs`: only the new snapshot field and the OpenCode refresh.
  - Server test setups: only building the server state. No expected result changes.

## Conditions for phases 2 to 7 (request `01MB6A6N1PRTD5H6WSM2Z0FSVP`)

- After each phase: full automated checks, a comment with results and manual steps, separate commits.
- Stop at once if: a fix would change the design, spec or a contract; a file outside the limits or an
  existing Claude, Codex or Grok expectation must change; the service password could leak; the T-010 limit
  is reached; OpenCode is no longer 2.7.0 or behaves differently from V0; or a manual result is uncertain.
- Before the final phase: stop with one ordered list of all manual steps, including TS-35 and TS-37. The
  track is not complete until the operator confirms those results.

## Built without a recorded plan approval (2026-12-31)

- The operator answered the approval request (`01MB6AKD1Z9CDFK6FXXSP9KW1D`) with "Lets just finish the
  features so we can see how it works". Building went ahead on that answer. No `plan_approved` event was
  recorded, so the standards review has no approved file limits for this track until the operator runs
  `sebenza-cli track approve-plan code_agent_support_20261230`. The other conditions still apply.

## Scope decision: follow-on track (request `01MB6F4FGA0APVGYWWSEJ8S524`, 2026-12-31)

- OpenCode as reviewer and in the solution roles, and agy as a built-in work agent, go in a follow-on
  track with its own scope, design and plan approval. Nothing of it is built here.
- That scope is sent after this track is complete. The full conditions are in the request's answer. No agy
  in a release until T-010 is fixed. The ban on headless agy stays.

- Added by the operator in chat (2026-12-31): Grok and agy should also be offered as reviewers. This
  is something to prove, not a promise. The ban on headless agy stays, and a terminal tab does not solve it. The
  follow-on scope must propose something outside agy that prevents writing, and how to prove it. No probes
  before that scope is confirmed.
- Grok as a reviewer was then built at the operator's request, and at their request also added here to test
  (`e9a9c32`, the same change as `8ef5a70` on branch `grok-reviewer`). It is outside this track's design and plan
  file limits. It is one commit, so it can be reverted on its own.

## Manual steps still unproven (request `01MB6E2RX51DNAMM51MZHESJZN`, 2026-12-31)

- The operator reported that nothing could be tested. The steps named port 5131 while the test server
  ran on 5112, no worktree was prepared, and web chat can only be turned on in the browser console.
- Checked again on 5112 without model calls: creating an OpenCode worktree in the dashboard, its terminal,
  idle status, and the empty chat panel with its session name all work.

## Results of TS-37 and TS-35 (run by the agent, 2026-12-31)

The operator allowed the agent to run these with at most 10 short model calls. Real OpenCode 2.7.0, Grok,
Linux, server on 5112, throwaway repository, code commit `d103772`. 9 calls: 6 replies counted with
`opencode session export`, plus 1 naming call and 2 session titles (assumed one call each).

| Step | Result |
|---|---|
| 1 Status | Pass: running, awaiting permission, running, idle |
| 2 History in chat | Pass: the terminal turn shows, with its session named |
| 3 Chat | Pass: one reply, back to idle |
| 4 Interrupt a chat turn | Pass: stopped at 751 of 3000; terminal says interrupted |
| 5 Interrupt a terminal turn | Pass: named as started outside chat; the `sleep` process ended |
| 6 Fork | Pass: "Fork 1" in the UI and "Fork 2" with the CLI; both show the earlier messages |
| 7 `/new` in the terminal | Pass: chat stays on the saved session |
| 8 Auto-naming (TS-35) | Pass: `explain-hash-map-one-sentence`; the task ran |
| 9 Fork with no saved session | Pass: clear error in UI and CLI, no new tab (the id was removed from the test worktree's file by hand) |

- Changed from the written steps: step 8 used a prompt without tools, to stay within the calls.
- The service password is in no file under the test folder, including the server log.
- The operator confirmed steps 1 to 9 for `d103772` (request `01MB6HJBRBSG03FVVJMYYE1XWF`) and allowed 6 more
  calls. All 6 were used:

| Step | Result |
|---|---|
| 10 Interrupt with a second worktree running | Pass: both running at 12:20:11; the interrupted one idle at 12:20:15 and stopped at 231; the other finished its 1500 lines at 12:20:31 |
| 11 The operator's own check, as written | Pass on the second try, on the auto-named worktree: "green" once, then stopped at 301 without an error |

- Step 11, first try: the agent's clicks missed, so its prompts went to `check` and that turn ran to its end.
  Not a product fault: the selected worktree does survive a reload. Chat was turned on by script, not in the
  Console window. `my-check` was not touched.
- Seen in step 10: for about a second after the interrupt, the chat panel said the turn was started outside
  this chat. It corrected itself. Cosmetic; not fixed.
- Step 5's stopped state is now captured: the panel shows "Command interrupted by the user".
- Evidence is in `~/sebenza-evidence/code_agent_support_20261230/` on the operator's machine, not in the
  repository. The images show the machine's user name and paths, but no secrets.
- Not tried: service death; macOS; other providers.
- The `sebenza-cli oneshot` output fix moves to the follow-on track. The README must say, in phase 8, that
  `oneshot` does not print OpenCode's replies.
- Code changed after `d103772` only in `e9a9c32`. It touches Grok's headless launch and who may review, not
  OpenCode's launch, chat, status or fork, so none of these steps needs repeating. All suites pass with it.

## Phase 8 results (2026-12-31)

- The operator asked in chat to finish and close the track, push it and open a pull request. No `plan_approved`
  event is recorded, so the daemon has no approved file limits for this track.
- T-010 limits: no new route, no change to CORS, no route that returns the service password or passes requests
  through. T-010 stays Open and Critical, and `TODO.md` names the blocker.
- TS-36: the documents state versions, limits, dangers and why agy is not built in. A pattern scan of the whole
  branch diff found no key, token or private key; fixtures hold only `/home/user`. No dedicated scanner is installed.
- Coverage of the Rust lines this branch adds: 94.2% (target 80%).
- One unrelated frontend test (`umlLibrary` TS-24) failed once while every suite ran at once. It passed in the
  next full run and three times alone.

## Independent code review

- Round 1 (Codex, `01MB6N05VG5EPX4HKNX4FYAACD`): changes asked, 6 findings, all accepted and fixed in `6ea8765`:
  interrupt gated on its own capability; the checked `opencode` is the one launched; an unreadable answer is
  an error, never "no session" or "idle"; live chat confirms the session belongs to the worktree; the
  version check gets a bare environment; TS-32 no longer assumes who owns process 1.
- This changes OpenCode's launch, status, chat and interrupt code after `d103772`. Checked again on 5112 with the
  real service and no model calls: launch, idle status, history, refused interrupt, no saved session. Steps
  3, 4, 5 and 10 (a chat reply and stopping a running turn) are covered by the automated tests only since then.
- Round 2 (Codex, `01MB6NCTKDCQ0YRSJ5NMPX0W3F`): agreed, no findings.
