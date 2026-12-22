# Spec — Solution workspaces

Refines [design.md](./design.md), its architecture documents and [test-plan.md](./test-plan.md).

## Overview

An approved solution spans several projects with no single place to see it. Every accepted solution gets a nav-rail entry and a cross-project workspace (`/inbox/solutions/<id>`) with its pages and embedded worktree terminals. The operator closes it manually: it leaves the rail, freezes, and stays readable and reopenable. Prerequisite: `security_hardening_20261222` merged first.

## Functional Requirements

**Listing and rail**
- FR-01: A solution is accepted when `design_approval` is present; active when accepted and not closed.
- FR-02: `GET /api/inbox/solutions?state=active|closed` lists title, phase, project names and request count; no paths, note bodies or closure note.
- FR-03: The nav rail shows active solutions in a group under Worktrees on inbox and project pages, titled on hover and focus, with request badges.
- FR-04: The rail group always offers "Archived", which lists closed solutions with their close dates.
- FR-05: Dropping an accepted solution is refused with 409 `use_close`, in API, UI and CLI.
- FR-06: Inbox summary and list request counts exclude closed items; closed items stay listed, marked Closed, with `closedAt`.

**Workspace**
- FR-07: `/inbox/solutions/<id>` shows header (title, phase, projects, closure) and pages Design, Coordinator, Requests and Graph, selected by `?page=`.
- FR-08: `GET /api/inbox/{id}/solution/workspace` returns one entry per (project, branch) with state `live|creating|failed|missing|unavailable|pending`, precedence per application-architecture.md.
- FR-09: A `live` entry requires a `created` conversion whose registered worktree matches path and branch, and an origin file absent or naming this item.
- FR-10: Picking a `live` entry embeds `WorktreePane` (tabs, terminal, tracks, mobile chat, Open Session), bound to that project through `createProjectClient(prefix)`.
- FR-11: Non-live entries show a placeholder; `pending` entries open their handover review.
- FR-12: Only one terminal is mounted per browser tab; polls run only for the selected project, pause when hidden or idle, and never overlap.
- FR-13: Full-screen views opened in the workspace return to the same workspace page.

**Close and reopen**
- FR-14: Operator-gated closure-check returns codes `busy`, `agent_running`, `dirty`, `unpushed`, `open_pr`, `pending_handover`, `open_request`, `unknown`, reconciling projects in parallel within 5s.
- FR-15: The close dialog lists warnings and the agents' lost request channel; warnings never block.
- FR-16: Close appends one `SolutionClosed` (time, credential class, optional note); repeats succeed without a second event; worktrees are untouched.
- FR-17: Close returns 404 for unknown items, 409 `not_accepted` for unaccepted, 409 `busy` while any solution job runs, 422 `scan_warning` until the note's warnings are confirmed.
- FR-18: Handover approval holds the item's job slot as a `convert` job (with `target`) from its freeze check until the conversion outcome is recorded.
- FR-19: While closed, every inbox store write is refused with 409 `solution_closed` except the allow-list in data-architecture.md.
- FR-20: While closed, agent requests and comments are refused before any pane paste and not replayed; queued notices wait for reopen; triage skips the item.
- FR-21: The closure note is redactable by the operator; any redaction on a closed item needs the operator token.
- FR-22: Archived solutions open read-only: no edit actions, Open Session, terminals or agent streams.
- FR-23: Operator-gated reopen restores the solution to the rail with phase and history intact.
- FR-24: `sebenza-cli inbox solution list [--state]`, `show <id>`, `close [--note] [--confirm-warnings]` (printing closure-check codes) and `reopen` use the same routes.

## Non-Functional Requirements

- NFR-01: The active list answers in p95 under 200ms at 200 items, without git or tmux calls.
- NFR-02: Extracting `WorktreePane` and the note-state hook changes no dashboard or inbox behaviour.
- NFR-03: No new process, port, dependency or store; new contract routes and 409/422 codes are declared in ts-rest.
- NFR-04: Audit `solution.closed` and `solution.reopened` without note text; freeze refusals go to `tracing` only.
- NFR-05: New code coverage is above 80%; `cargo fmt --check` and `cargo clippy` are clean.

## Acceptance Criteria

- AC-01 (FR-01..FR-04): Accepted solutions, through every later phase, appear in the rail and list; never-approved ones do not; Archived lists closed ones — TS-05..TS-09, TS-53, TS-62.
- AC-02 (FR-05): Dropping an accepted solution is refused everywhere — TS-68.
- AC-03 (FR-06): Closed items leave request counts and badges — TS-39.
- AC-04 (FR-07, FR-13): Workspace pages render, survive reload and full screen — TS-11..TS-14, TS-16.
- AC-05 (FR-08, FR-09, FR-11): Entry states resolve correctly, including after restart — TS-18, TS-19, TS-27..TS-32, TS-65.
- AC-06 (FR-10, FR-12): The pane works for the right project only, with bounded sockets and polling — TS-20..TS-23, TS-25.
- AC-07 (NFR-02): Characterisation tests pass before and after extraction — TS-15, TS-17.
- AC-08 (FR-14, FR-15): Closure-check codes and dialog behave as specified — TS-33..TS-35, TS-41.
- AC-09 (FR-16, FR-17): Close appends exactly one event and returns the right statuses — TS-36..TS-38, TS-40, TS-42, TS-44, TS-45, TS-52.
- AC-10 (FR-18): Close and conversion never interleave; convert jobs show and recover — TS-43, TS-67, TS-69, TS-70.
- AC-11 (FR-19, FR-20): The freeze holds at store and ingress, with its exemptions — TS-46..TS-49, TS-58, TS-66.
- AC-12 (FR-21, FR-22): Redaction and read-only archive behave as specified — TS-24, TS-50, TS-54..TS-56.
- AC-13 (FR-23): Reopen restores the solution — TS-58, TS-59.
- AC-14 (FR-24): CLI parity — TS-60.
- AC-15 (security, NFR-03, NFR-04): Prerequisite gates, read checks, sanitising and audit hold — TS-01..TS-04, TS-26, TS-51, TS-57.
- AC-16 (NFR-01, NFR-05): Performance, platform, release note and quality gates — TS-10, TS-61, TS-63, TS-64, exit criteria.

## Out of Scope

- Archiving, merging or removing worktrees at close (operator decision).
- Everything in the prerequisite security track.
- An "abandoned" outcome; close is "complete" plus an optional note _(assumption)_.
- Attaching hand-made worktrees to a solution _(assumption)_.
- Keeping PR links or merge ids in the archive _(assumption)_.
- Several terminals side by side.

## Open Questions

- None blocking; the _(assumption)_ lines come from the design's open questions.
