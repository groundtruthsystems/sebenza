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

## Manual steps still unproven (request `01MB6E2RX51DNAMM51MZHESJZN`, 2026-12-31)

- The operator reported that nothing could be tested. The steps named port 5131 while the test server
  ran on 5112, no worktree was prepared, and web chat can only be turned on in the browser console.
- Checked again on 5112 without model calls: creating an OpenCode worktree in the dashboard, its terminal,
  idle status, and the empty chat panel with its session name all work.
- Not proven: a chat reply, interrupt, fork, running and permission status, and auto-naming.
