# Spec: built-in code agent support

[Design](./design.md) · [Test plan](./test-plan.md) · [Completion notes](./completion-notes.md)

## Overview

OpenCode 2.7 moved every session into one background service. This broke Sebenza's OpenCode status and
history, and its chat, interrupt and fork never worked. This track makes all five work on the host with
OpenCode 2.7.0 or later. agy is detected by `init` but is not a built-in agent. Claude, Codex and Grok
keep their behaviour.

## Functional Requirements

**Versions and detection**
- FR-01 A host OpenCode launch on a version below 2.7.0, or unreadable, returns 409 naming 2.7.0 and creates nothing.
- FR-02 A container OpenCode launch on such a version prints the same message instead of starting.
- FR-03 `init` reports agy (from `PATH` or `~/.local/bin/agy`) and OpenCode versions, or "missing", and flags OpenCode below 2.7.0.

**Capabilities**
- FR-04 `effective_capabilities(agent, runtime)` is the only source for server checks, snapshots and the UI.
- FR-05 Outside the host, chat, interrupt and fork are false for every agent; OpenCode also has no history there.
- FR-06 The UI shows only supported actions, and the server refuses the rest.

**Sessions**
- FR-07 Every host OpenCode launch resolves a session that exists, saves its id, then opens it, all inside `BusyGuard`.
- FR-08 On reopening, a root tab without a usable session adopts the newest eligible one; every other tab gets a new one.
- FR-09 If the service or version check fails, saved tabs and ids are kept and the reason is shown.
- FR-10 A leftover generated plugin is removed only if it matches its recorded hash.

**Status and history**
- FR-11 The root session's service events set the worktree status, per the design's "Status rule".
- FR-12 Status is `unknown` when the service is down, its password is missing or refused, or its version is unsupported.
- FR-13 History comes from `opencode session export` of the root session and never starts the service.

**Chat and interrupt**
- FR-14 Chat sends the message on stdin to the root tab's session and streams the reply.
- FR-15 Chat returns 409 while a Sebenza turn is open or without a usable session.
- FR-16 A failed, silent (15 minutes), long (2 hours) or oversized turn ends with an error; messages are never resent.
- FR-17 Interrupt stops only the root tab's session through the service, whoever started the turn.
- FR-18 The chat panel and the fork button name the session they use.

**Fork**
- FR-19 Fork copies the chosen OpenCode tab's saved session and opens a new tab on the copy, in UI and CLI.
- FR-20 A refused fork gives a clear error and creates no tab.

**Documentation**
- FR-21 The README, example config and `tech-stack.md` state versions, limits, dangers and why agy is not built in.

## Non-Functional Requirements

- NFR-01 The service password stays in memory, goes only to `127.0.0.1`, and never reaches logs, disk, arguments or the browser.
- NFR-02 No route returns the password or passes arbitrary requests through to the service.
- NFR-03 Any OpenCode route goes in `route_table.rs` with the project routes; no cross-origin setting is loosened.
- NFR-04 Spawned OpenCode processes never receive the control address or token; `--auto` is passed only with bypass.
- NFR-05 Claude, Codex and Grok keep their behaviour; the UI only hides what containers already refuse.
- NFR-06 Automated tests use stubs and fixtures, never a real CLI or OpenCode's database.
- NFR-07 Coverage of new code is above 80%.
- NFR-08 A release that includes this track is blocked until T-010 is fixed separately.

## Acceptance Criteria

AC-05 to AC-15 keep the numbers of the original requirements (the note "Acceptance Criteria"), as changed
by the approved design. AC-16 to AC-19 are new. Not carried over, because agy is not built in: AC-01 to
AC-03 (not met), AC-04 and AC-07 (dropped).

- AC-05 (FR-04 to FR-06) No unsupported action is offered or accepted. TS-03, TS-04, TS-10, TS-41
- AC-06 (FR-03) `init` reports agy and OpenCode. TS-02
- AC-08 (FR-14 to FR-16, FR-18) Chat works on the host. TS-05, TS-14, TS-16, TS-18, TS-20 to TS-22, TS-24, TS-37, TS-39, TS-40
- AC-09 (FR-17) Interrupt returns only that worktree to idle. TS-13, TS-24 to TS-26, TS-37
- AC-10 (FR-19) Fork opens a tab with the earlier conversation. TS-05, TS-28, TS-37
- AC-11 (FR-20) A refused fork creates no tab. TS-29
- AC-12 (NFR-05) Existing agent tests pass with unchanged expectations. TS-34
- AC-13 (FR-21, NFR-08) Documents and the release blocker are reviewed. TS-36
- AC-14 (FR-07 to FR-10) A tab opened by this version points only at a session that exists. TS-06 to TS-09, TS-27, TS-28, TS-38
- AC-15 (NFR-06) `permission_interception` is false, and tests use no real CLI or database. TS-03, TS-36
- AC-16 (FR-01, FR-02) Unsupported OpenCode versions are refused. TS-01, TS-11, TS-17
- AC-17 (FR-11 to FR-13) Status and history work and recover. TS-12, TS-13, TS-15, TS-23, TS-30, TS-31, TS-37
- AC-18 (NFR-01 to NFR-04) Secrets and access stay contained. TS-18, TS-19, TS-27, TS-32, TS-33
- AC-19 (NFR-04) Auto-naming still works on 2.7. TS-19, TS-35

## Out of Scope

- agy as an agent, or any headless use of agy.
- The T-010 fix; drafted in [t010-fix-draft.md](./t010-fix-draft.md).
- Reaching an OpenCode service inside a container.
- Answering permission prompts from Sebenza.

## Open Questions

- The real `session.execution.failed` event is unseen. _(assumption)_ It carries the session id like the others; an unreadable one leads to reading the state again.
- macOS and providers other than Grok stay unproven, and are documented as such. _(assumption)_
