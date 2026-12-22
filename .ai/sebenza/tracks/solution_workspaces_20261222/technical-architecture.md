# Technical Architecture — Solution workspaces

Part of [design.md](./design.md).

## Narrative

No new process, port, service, dependency or configuration. Solution workspaces ship in the existing `sebenza-server` binary: one daemon (loopback by default), an embedded SPA, one host. The contract gains additive ts-rest routes only, and declares the new 409 codes, since the client throws on undeclared statuses.

**Load.** The rail polls `GET /api/inbox/solutions?state=active` every 15s, folding on request in `spawn_blocking`; no git or tmux calls. Target: p95 under 200ms at 200 items; add caching only if a measurement misses it.

**Workspace polling.** The open workspace polls its workspace route (~5s, no ETag); the pane polls `/{prefix}/api/worktrees` for the selected worktree's project only and fetches `/api/config` once per selection, as the dashboard does. Polls, including the rail's, pause when the browser tab is hidden or after the dashboard's 60s idle timeout, and never overlap. `/api/worktrees` runs git and tmux reconciliation, so a hung project slows only its own pane.

**Terminals.** Mount on selection: one terminal WebSocket per browser tab; switching worktree closes the old one. tmux sessions survive disconnects and daemon restarts but not a reboot; then the pane offers Open Session. The terminal keeps its existing reconnect (one retry, then on focus, visibility or network return).

**Closure-check** reconciles involved projects in parallel with a 5s bound each, reporting `unknown` past it; `open_pr` uses the last-known PR state, with no forced GitHub sync.

**Operability.** Log close, reopen and freeze refusals through `tracing`, without note text. Upgrade or roll back by swapping binaries; see the compatibility risk.

## Diagram

```mermaid
flowchart TB
  subgraph host["Operator's machine"]
    subgraph browser["Browser tab"]
      rail["Nav rail<br/>15s poll"]
      ws["/inbox/solutions/id workspace"]
      term["xterm.js<br/>selected worktree only"]
    end
    cli["sebenza-cli"]
    subgraph daemon["sebenza-server (one process, one port, default 127.0.0.1:5111)"]
      spa["Embedded SPA (rust-embed)"]
      sol["Inbox routes (new): solutions list, workspace,<br/>closure-check, close, reopen"]
      prj["Per-project routes<br/>/prefix/api, /prefix/ws"]
      pty["PTY bridge"]
    end
    subgraph disk["Local filesystem"]
      inbox[("~/.ai/sebenza/inbox<br/>events.jsonl")]
      repos[("Registered repos<br/>and worktrees")]
    end
    tmux["tmux server<br/>agent sessions"]
  end
  spa -- static assets --> browser
  rail -- HTTP --> sol
  ws -- HTTP --> sol
  ws -- HTTP --> prj
  term -- WebSocket --> prj
  cli -- HTTP --> sol
  sol -- read, append --> inbox
  sol -- "in-process: closure-check, 5s bound" --> prj
  prj -- git --> repos
  prj --> pty
  pty -- "grouped attach" --> tmux
```

## Decisions

- One mounted terminal per browser tab: bounds PTYs, tmux clients and buffers (up to 1 MB each) whatever the worktree count.
- Only the selected worktree's project is polled; no per-project `EventSource` fan-out (which would count against HTTP/1.1's six connections per host).
- No fold cache or persisted index until a measurement misses the target.
- Close appends one event and touches no worktree, so a daemon restart mid-close leaves nothing half-done.
- The page sits under the reserved `/inbox` prefix; no new prefix, so no clash with registered projects.

## Risks

- Older binaries read the new events as `Unknown`: closed solutions reappear active and unfrozen after rollback or with mixed versions; two daemons on one inbox can also race a close (per-process locks). Release-note both.
- Closed solutions keep their worktrees running; their agents can no longer reach the operator through the solution.
- Grouped tmux sessions share window size and zoom, so the workspace and a dashboard open on one worktree affect each other.
- A hung git or tmux call in `/{prefix}/api/worktrees` can pile up blocking threads; never overlap polls.
- An open older tab, or a newer CLI against an older daemon, gets missing routes; covered by the release note only. `open_pr` can be stale for projects nobody viewed in the last 60s (background PR sync scope).
