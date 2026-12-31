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
  changes the earlier answer, which kept agy out of the factory roles. Whether it also lifts the ban on
  headless agy is still to be answered. Nothing is changed for it in this track.

## Manual steps still unproven (request `01MB6E2RX51DNAMM51MZHESJZN`, 2026-12-31)

- The operator reported that nothing could be tested. The steps named port 5131 while the test server
  ran on 5112, no worktree was prepared, and web chat can only be turned on in the browser console.
- Checked again on 5112 without model calls: creating an OpenCode worktree in the dashboard, its terminal,
  idle status, and the empty chat panel with its session name all work.

## Results of TS-37 and TS-35 (run by the agent, 2026-12-31, awaiting the operator's confirmation)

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
- Left, because it needs more than the one remaining call: an interrupt while a second OpenCode worktree
  runs (at least 2 calls), and trying the operator's short check with its 2 prompts. Its steps were tried
  up to sending.
- Not tried: service death; macOS; other providers.
- The `sebenza-cli oneshot` output fix is not in this track's plan; proposed for the follow-on track.
