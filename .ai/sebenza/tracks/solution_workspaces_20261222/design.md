# Design — Solution workspaces

Track `solution_workspaces_20261222`. Architecture: see the `## Architecture` index below.

## Overview

A solution is *accepted* once its design has been approved; approval is recorded once and survives later revision. An accepted solution gets a **workspace**: an entry in the nav rail under Worktrees that opens `/inbox/solutions/<id>`, a cross-project page grouping the solution's pages and every worktree its handovers produced, each opening in the full embedded terminal view. An operator closes a solution manually as complete; it leaves the rail, its record is frozen, and it stays readable and reopenable from an archived list.

## Glossary

| Term | Meaning |
|---|---|
| Inbox item | A markdown file with frontmatter plus an append-only `events.jsonl`, in `~/.ai/sebenza/inbox`; notes and solutions are both items. |
| Solution | An inbox item of kind `solution`: requirements and design documents across projects, phases `requirements → designing → reviewing → (revising) → agreed/escalated → approved → handover`. |
| Coordinator | The chat agent on a solution item that proposes notes and resolutions. |
| Job | A daemon-run agent step on a solution (design, review, handover conversion), one at a time per item (`SolutionJobStore`); shown on the Design page. |
| Handover | One project's approved instruction from a solution; statuses drafted, deferred, approved, converted, rejected. |
| Conversion | The record (`conversions[]` in frontmatter) of a worktree created from an item: project path, branch, worktree path, outcome `created`/`failed`. The worktree carries `inbox-origin.json` naming its item. |
| Track | A unit of planned work inside a worktree (`.ai/sebenza/tracks.json`), shown by `TracksBoard`. |
| Operator token / control token | The operator's sign-in credential (browser sign-in or `sebenza-cli login`) vs the token agents hold; `CredentialClass` names which was used. |
| Tab | A terminal tab inside a worktree (tmux window), not a browser tab. |
| Closed / archived | A solution the operator closed; distinct from worktree archiving, which is unchanged. |

## Actors

- **Operator**: person; reviews solutions, works in their worktrees, closes and reopens them.
- **Sebenza daemon**: system; folds solution events, lists solutions, resolves their worktrees across projects.
- **Worktree agent**: system; works in a solution worktree and produces the status shown for it.

## Use Cases

| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Operator | Design of a solution approved | 1. Daemon lists it as active 2. Rail shows an entry (title on hover/focus) in a solutions group under Worktrees, on inbox and project pages 3. Badge shows open requests | user decision "accepted = design approved" |
| UC-01a | Operator | Solution never design-approved | 1'. Not listed; stays in the inbox only | user decision |
| UC-01c | Operator | Tries to drop an accepted solution (UI or CLI) | 1'. Refused (409 `use_close`); pointed to Close as complete | user decision "leaves only when closed" |
| UC-01b | Operator | Accepted solution revised again (`revising` → `reviewing` → `agreed`/`escalated`) | 1'. Stays in the rail throughout; phase shown in the header | _(assumption)_ |
| UC-02 | Operator | Clicks the rail entry | 1. Open `/inbox/solutions/<id>` 2. Header: title, phase, projects 3. Pick a page: Design (documents, handovers, jobs), Coordinator, Requests, Graph 4. Page renders with the existing component | operator request |
| UC-03 | Operator | Picks a worktree in the workspace | 1. Workspace resolves its project prefix 2. Full terminal view embeds (native `WorktreePane`; Open Session if no tmux session) 3. Track toggle as in the dashboard | user decision "embed full terminal" |
| UC-03a | Operator | Worktree `creating`, `failed` or `missing` (states: application-architecture.md) | 2'. Status placeholder instead of a terminal | _(assumption)_ |
| UC-03b | Operator | Handover not rejected and without a created worktree | 1'. Pending entry with its status; opens the handover review | operator request |
| UC-03c | Operator | Worktree's project unregistered | 1'. Entry marked unavailable, no terminal | _(assumption)_ |
| UC-04 | Operator | Clicks "Close as complete" (signed in) | 1. Dialog lists warnings (closure-check codes) and that agents lose their request channel 2. Optional note 3. Confirm 4. Solution archived, leaves the rail and inbox badge; worktrees untouched | user decision "manual close, removed and archived" |
| UC-04a | Operator | Not signed in as operator | 1'. Sign-in prompt before any warnings; nothing changes until signed in | _(assumption)_ |
| UC-04b | Operator | A job is running | 1'. Warnings include `busy`; confirm is refused (409 `busy`); retry when it finishes | application-architecture.md |
| UC-04c | Operator | Closure note trips the content scan | 3'. Warning shown before saving; confirm or edit | security-architecture.md |
| UC-05 | Operator | Opens "Archived" at the foot of the rail's solutions group | 1. List closed solutions with close date 2. Open one read-only: pages without edit actions; worktree entries listed without terminals, agent streams or Open Session. "Archived" shows even with no active solutions | user decision |
| UC-06 | Operator | Clicks "Reopen" in an archived solution's header | 1. Solution active again 2. Back in the rail | operator request |

Approximates a UML use-case diagram.

```mermaid
flowchart LR
  op([Operator])
  dae([Sebenza daemon - system])
  agt([Worktree agent - system])
  dae --> UC01[UC-01 Accepted solution appears in rail]
  op --> UC01
  op --> UC02[UC-02 Open solution workspace]
  op --> UC03[UC-03 Work in a solution worktree]
  agt --> UC03
  op --> UC04[UC-04 Close as complete]
  op --> UC05[UC-05 Browse archived solutions]
  op --> UC06[UC-06 Reopen a solution]
  UC01 -.-> UC01a[UC-01a Never approved: not listed]
  UC01 -.-> UC01c[UC-01c Drop refused: use close]
  UC01 -.-> UC01b[UC-01b Revising: stays listed]
  UC03 -.-> UC03a[UC-03a Not ready: placeholder]
  UC03 -.-> UC03b[UC-03b Pending handover]
  UC03 -.-> UC03c[UC-03c Project missing]
  UC04 -.-> UC04a[UC-04a Sign-in needed]
  UC04 -.-> UC04b[UC-04b Job running: busy]
  UC04 -.-> UC04c[UC-04c Note scan warning]
```

## Activity

Closing a solution (UC-04). Worktrees are never touched; they are archived from their dashboard as today.

```mermaid
flowchart TD
  a[Operator clicks Close as complete] --> s{signed in as operator?}
  s -- no --> si[Sign-in prompt] --> s
  s -- yes --> w[Daemon reconciles projects, returns warnings incl. busy]
  w --> d[Dialog: warnings + optional note]
  d --> c{confirm?}
  c -- no --> x[Nothing changes]
  c -- yes --> b{job running?}
  b -- yes --> busy[Refused: busy] --> d
  b -- no --> sc{note trips scan?}
  sc -- yes --> d
  sc -- no --> e[Append SolutionClosed event]
  e --> done[Leaves rail; listed as archived; mutations frozen]
```

## Class

```mermaid
classDiagram
  class SolutionState {
    phase: SolutionPhase
    handovers: HandoverView[]
    closure: SolutionClosure?  %% new
  }
  class SolutionClosure {
    closed_at: String
    closed_by: CredentialClass
    note: String?
    event_id: String
  }
  class HandoverView {
    project: String
    branch: String
    status: HandoverStatus
  }
  class SolutionSummary {
    id, title, phase
    projects: String[]
    open_requests: u32
    closed_at: String?
  }
  class WorkspaceEntry {
    %% new projection
    project_path, prefix?, branch
    state: live|creating|failed|missing|unavailable|pending
    handover_status?
  }
  SolutionState "1" --> "0..1" SolutionClosure
  SolutionState "1" --> "*" HandoverView
  SolutionSummary ..> SolutionState : derived
  WorkspaceEntry ..> HandoverView : handovers + conversions[]
```

## Component

```mermaid
flowchart LR
  subgraph Browser
    rail[NavRail + solutions group]
    ws[SolutionWorkspace /inbox/solutions/id]
    pages[DesignTab incl. jobs / CoordinatorTab / InboxActivity / GraphTab]
    term[WorktreePane + ProjectClient per prefix]
  end
  subgraph Daemon
    sol[inbox solution routes + SolutionService]
    inbox[(inbox store: events.jsonl)]
    proj["/prefix/api/worktrees + ws terminal"]
  end
  rail -- HTTP GET /api/inbox/solutions --> sol
  ws --> pages
  ws --> term
  ws -- HTTP workspace, closure-check, close, reopen --> sol
  sol -- closure-check: snapshot --> proj
  sol --> inbox
  term -- HTTP + WS --> proj
```

## Architecture

| Domain | Document | In scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | In scope |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | In scope |
| Security | [security-architecture.md](./security-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | In scope |

## Impact Analysis

- `crates/common/src/domain/inbox_events.rs`, `solution.rs`: `SolutionClosed`/`SolutionReopened` events; `SolutionState.closure` fold; accepted/active predicates.
- `crates/common/src/adapters/inbox_store.rs`: one default-deny freeze check on every append and item-locked write; `SolutionClosed` redactable.
- `crates/sebenza-server/src/services/solution_jobs.rs`: conversion takes the item's job slot (`convert`), shared with close.
- `crates/sebenza-server/src/services/solution.rs`, `solution_routes.rs`, `inbox_routes.rs`: list, workspace projection, closure-check, close, reopen; ingress refusal; operator-only redaction when closed.
- `crates/common/src/services/inbox_service.rs`: `summary()` and list exclude closed items from request counts.
- `frontend/src/App.tsx` → `WorktreePane`; `api.ts` → `createProjectClient(prefix)`; operator headers for redaction on closed items.
- `SolutionWorkspace` and archived list under `/inbox`; `fullscreenRoute.ts` path-aware; `readOnly` modes (application-architecture.md); shared hook from `InboxView.tsx`.
- `NavRail.tsx`: solutions group under Worktrees on inbox and project pages.
- `sebenza-cli inbox solution list [--state]|show|close|reopen`; `inbox drop` refuses accepted solutions; ts-rest contract; release note.
- Depends on track `security_hardening_20261222` ([tracks.json](../../tracks.json)) landing first; the plan's first task confirms it is merged.

## Open Questions for Refinement

- Is an "abandoned"/"cancelled" outcome needed, or is "complete" plus a closure note enough?
- Should hand-made worktrees (not from a handover) be attachable to a solution?
- Should the archive keep PR links or merge commit ids to evidence delivery? _(assumed no)_
