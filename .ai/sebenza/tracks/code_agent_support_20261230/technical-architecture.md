# Technical Architecture: built-in code agent support

[Back to design](./design.md)

## Narrative

Nothing new is deployed. `sebenza-server` on Linux or macOS drives tmux, which holds the terminals. OpenCode 2.7 adds its own background service: one process per user, listening on `127.0.0.1`, shared by every OpenCode terminal and command.

Sebenza reads the address and password from OpenCode's `service.json` each time it connects, because both can change. It keeps one event connection open while any host worktree uses OpenCode, however many worktrees there are.

A chat turn is an `opencode run` child process. The turn itself runs in the service, so it still finishes if the child is killed (observed).

Automated tests use a stub service and stub CLIs.

## Diagram

```mermaid
flowchart LR
  ui["Dashboard and sebenza-cli"]
  subgraph host ["Operator's machine: Linux or macOS"]
    srv["sebenza-server"]
    file[("service.json, mode 600")]
    svc["OpenCode service, 127.0.0.1"]
    run["opencode run (one per chat turn)"]
    subgraph tmux ["tmux"]
      t1["Terminal, worktree A"]
      t2["Terminal, worktree B"]
    end
  end
  model["Model provider"]
  ui --> srv
  srv -->|"address, password"| file
  srv <-->|"sessions, interrupt, events"| svc
  srv --> run --> svc
  t1 --> svc
  t2 --> svc
  svc --> model
```

## Service lifecycle

| Situation | What Sebenza does | Evidence |
|---|---|---|
| Not running; user views, reads history or interrupts | Does not start it. Status unknown, history says why, interrupt returns 503 | `session export` would start it, so Sebenza checks first |
| Not running; user opens a tab, chats or forks | Runs `opencode service start` once, then continues; 503 if it fails | Observed |
| Stops or crashes | Shows unknown and retries with increasing delay, up to 30 s | An open terminal restarted it within 6 s; session kept |
| Restarts | Rereads `service.json`, reconnects, then reads which sessions are active | Observed: new process, terminal stayed up |
| Dies during a chat turn | Ends the turn with an error once the child exits or the session is no longer active; never resends the message | Not tested |
| CLI upgraded, service still old | Nothing changes until the service restarts; Sebenza does not restart it | Not tested |
| Service comes back on another version | Reads the running version from `service.json` on every connection. 2.7.0 or later: carries on. Older or unreadable: status unknown, actions refused | Not tested |
| Port held by another program | Says so, and names `opencode service set port` | Observed |

**Isolation.** An interrupt names one session id. Sebenza takes it from the tab, and first checks that the session's directory is this worktree. In V0 (Linux, Grok), with turns running in two worktrees of one repository, interrupting one left the other to finish.

## Decisions

1. The CLI version comes from `opencode --version` where the agent runs, checked at launch and in `init`. The existing `tool_version` and `parse_version` helpers move to `common` for this.
2. Sebenza never stops or restarts the service, because the user's own terminals depend on it.
3. A turn is stopped after 15 minutes of silence or 2 hours in total, through the service's interrupt.
4. `sebenza-server` gains the workspace's existing `reqwest` dependency; no new crate is added.
5. Auto-naming (branch names from a prompt) keeps using `opencode run`. It has no version check: if it fails, naming falls back as it does today. On its timeout Sebenza now interrupts the child first (SIGINT, observed to stop the turn), because killing it no longer does.
6. A profile's model is set when the session is created, because the 2.7 terminal has no model flag.

## Risks

1. If Sebenza runs under systemd and was the one to start the service, stopping Sebenza stops the service, for the user's other terminals too. An open terminal starts it again. The tmux server Sebenza starts has the same limit today; the docs suggest running `opencode service start` first.
2. macOS is covered by stubs only; the location of `service.json` there is unverified.
3. One service failure affects every OpenCode worktree at once.
4. Host and container OpenCode can open the same session store, as they can today.
