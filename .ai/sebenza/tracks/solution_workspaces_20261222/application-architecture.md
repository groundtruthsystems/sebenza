# Application Architecture — Solution workspaces

Part of [design.md](./design.md). Terms are defined in its `## Glossary`.

## Narrative

A solution workspace is built from existing parts: no second store and no new terminal backend.

**Daemon.** `SolutionService` adds one read projection and three actions; the worktree contract is the table below.
- *Accepted* = `design_approval` present (set once, never cleared) and `DraftStatus` not `Dropped`. *Active* = accepted and `closure` absent.
- `GET /api/inbox/{id}/solution/workspace` returns the header (title, phase, projects, `closure`) and one entry per (project, branch). It reuses the graph's registered-worktree confinement (`inbox_graph.rs`) and adds the project prefix, without changing the existing graph route.
- Closure is two events, `SolutionClosed` and `SolutionReopened`, folded into `SolutionState.closure`, separate from `SolutionPhase`.

**Browser.** `SolutionWorkspace` is a view under the reserved `/inbox` root.
- Pages, held in `?page=`: Design (`DesignTab`, which already renders documents, handovers and jobs), Coordinator (`CoordinatorTab`), Requests (`InboxActivity`), Graph (`GraphTab`). Note state, worktree list and last-job stream move from `InboxView` into a shared hook.
- `WorktreePane(prefix, branch, client)` is extracted from `App.tsx`: tabs, terminal, tracks, mobile chat, Open Session. It polls its worktree snapshot and fetches config through `client`, shows its own errors, never reads `store.selectedBranch`, and keys state by (prefix, branch). TopBar actions (merge, remove, diff, PR) stay in `App`.
- `createProjectClient('/<prefix>')` bundles the ts-rest client with every wrapper the pane uses (tabs, worktrees, uploads, terminal and conversation WebSocket URLs, track read/save, config). The dashboard passes its own client, so it keeps its behaviour.

| Entry state | Source | Workspace shows |
|---|---|---|
| `live` | `created` conversion; registered worktree matches path **and** branch; `inbox-origin.json` absent or naming this item | `WorktreePane` (Open Session if no tmux session) |
| `creating` | the item's running `convert` job whose new `target {project, branch}` matches | placeholder |
| `failed` | latest conversion `failed`, none `created` | placeholder + error |
| `missing` | `created` but worktree gone or origin names another item | placeholder |
| `unavailable` | project unregistered or unreadable | placeholder |
| `pending` | handover not `rejected`, no `created` conversion | handover status; opens review |

Precedence, computed by the daemon: `live` > `creating` > `failed` > `pending`; `missing`/`unavailable` apply only to `created` entries. `inbox-origin.json` is the file a converted worktree carries naming its item. A project whose in-memory worktree list is still empty is reconciled off the request path and reports `unavailable` (loading) meanwhile, never `missing`.

## Diagram

```mermaid
flowchart LR
  subgraph Browser
    rail["NavRail: active solutions"]
    ws["SolutionWorkspace /inbox/solutions/id"]
    arch["Archived list /inbox/solutions?state=closed"]
    pages["DesignTab (docs, handovers, SolutionActivity) / CoordinatorTab / InboxActivity / GraphTab"]
    pane["WorktreePane (extracted from App)"]
    client["ProjectClient per prefix"]
    app["App dashboard"]
  end
  subgraph Daemon
    sroutes["Inbox solution routes"]
    svc["SolutionService"]
    conf["Graph confinement (existing)"]
    proot["/prefix/api + /prefix/ws"]
  end
  store[("Inbox events.jsonl + documents")]
  rail -- "HTTP GET /api/inbox/solutions" --> sroutes
  arch -- "HTTP GET ?state=closed" --> sroutes
  ws -- "HTTP workspace, closure-check, close, reopen" --> sroutes
  ws -- "React props" --> pages
  ws -- "React props" --> pane
  app -- "React props" --> pane
  pages -- "HTTP /api/inbox/id/*" --> sroutes
  pane -- "function calls" --> client
  client -- "HTTP + WebSocket" --> proot
  sroutes -- "in-process" --> svc
  svc -- "file read/append" --> store
  svc -- "in-process" --> conf
  svc -- "in-process: snapshot" --> proot
```

## Decisions

| Decision | Detail |
|---|---|
| Routes | Routes (ts-rest, `check_read` Host check on reads): `GET /api/inbox/solutions?state=active\|closed`; `GET .../{id}/solution/workspace`; operator-gated `GET .../solution/closure-check`, `POST .../solution/close {note?, confirmWarnings}`, `POST .../solution/reopen`; `sebenza-cli inbox solution list [--state active\|closed]\|show <id>\|close\|reopen`, where `show` prints the workspace header, closure and entries. The workspace route returns what the existing item and graph reads already do (closure note, project paths) under the same `check_read`. Dropping an accepted solution is refused with 409 `use_close` (UI and CLI point to Close as complete). |
| Closure-check | Closure-check returns codes `busy`, `agent_running`, `dirty`, `unpushed`, `open_pr` (last-known PR state, no forced sync), `pending_handover`, `open_request`, `unknown` (project unavailable or timed out), reconciling involved projects in parallel (5s bound). The CLI prints them before closing. |
| Close | Close requires an accepted solution (404 unknown, 409 `not_accepted` otherwise); already closed returns success. `approve_handover` takes the item's `SolutionJobStore` slot as a `convert` job (with `target`) before its freeze check and `HandoverApproved` append, holding it until the conversion outcome is recorded and releasing it through a drop guard on every path. The slot is also held by design and review jobs, coordinator turns and handover drafting. Close takes a non-persisted reservation that `begin` honours; `convert` jobs are persisted, appear in the Design page's job history and pruning, and `recover()` marks an interrupted one with a partial-worktree hint and no phase repair. Either side gets 409 `busy`. Behaviour change: approval is now also refused while any of these runs. The note is scanned before the append (422 `scan_warning` until `confirmWarnings`; CLI `--confirm-warnings`). |
| Inbox counts | `summary()` and the inbox list exclude closed items from request counts; list and item responses carry `closedAt`, and closed items stay in the inbox list, marked Closed. |
| Full screen | `fullscreenRoute.ts` parses path plus query and keeps the current pathname and `page`, so full screen inside the workspace returns to the same page. |

## Risks

- Extracting `WorktreePane` from the 1661-line `App.tsx` and its global store is the largest regression risk; do it first, with no behaviour change.
- A wrapper missed by `createProjectClient` would hit `/inbox/...` or the wrong project; test with two projects sharing a branch name.
- `DesignTab`, `CoordinatorTab`, `NotesPanel`, `InboxActivity`, `SolutionActivity` and the closed-item view in `InboxView` need a `readOnly` mode (no Open Session; `GlobalAgents` hidden); `convert` gets labels in `SolutionActivity` and `step_label`, and its interrupted-job hint mentions a possible partial worktree; redaction stays and sends operator headers when the item is closed.
- Freeze-guard placement: see data-architecture.md.
