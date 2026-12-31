# Application Architecture: built-in code agent support

[Back to design](./design.md)

## Narrative

One part is new: the **OpenCode service client**. `common` defines a small interface for it, because the tab lifecycle lives there; `sebenza-server` implements it over HTTP and passes it in. One client serves all projects and maps root tabs' session ids to worktrees.

- **Agent registry:** `effective_capabilities(agent, runtime)` is the one answer for server checks, snapshots and UI. Outside the host, chat, interrupt and fork are false for **every** agent, as the server already enforces.
- **Tab lifecycle:** one new step, **resolve session**, runs before every OpenCode launch on the host: create, open, refresh, restore, fresh agent tab and reviewer tab. It returns a session that exists, saves its id, and the terminal opens with `--session`. It runs inside the existing per-worktree guard (`BusyGuard`), so a second change at the same time gets 409.
- **Stream manager:** gains an OpenCode decoder for `opencode run`. Its interrupt goes to the service, not to the process.
- **Status:** if the root tab runs OpenCode, the client alone sets that worktree's status (see below). Other worktrees are untouched.
- **History:** uses `opencode session export` on the root tab's saved id, and a parser for the 2.7 format. The in-memory `reported_session_id` is no longer used for OpenCode.

The generated OpenCode plugin is deleted, with the `opencode-*` commands in `sebenza-agentctl.py` that only it calls. A `.opencode/plugins/sebenza.js` left in an existing worktree is removed at the next open if it matches the hash that Sebenza already records in `artifact-hashes.json` when writing it.

## Diagram

```mermaid
flowchart LR
  ui["Frontend and sebenza-cli (CHANGED)"]
  api["Server routes (CHANGED)"]
  reg["Agent registry (CHANGED: by runtime)"]
  cl["OpenCode service client (new)"]
  stream["AgentStreamManager (CHANGED: OpenCode decoder)"]
  life["LifecycleService (CHANGED: OpenCode sessions, fork)"]
  hist["OpenCode history (CHANGED: 2.7 format)"]
  rt["ProjectRuntime (CHANGED: unknown status)"]
  svc["OpenCode service"]
  tui["OpenCode terminal"]
  ui --> api
  api --> reg
  api --> life
  api --> stream
  api --> hist
  life -->|"create, fork"| cl
  stream -->|"interrupt"| cl
  cl -->|"status events"| rt
  cl <-->|"HTTP and events, loopback"| svc
  stream -->|"opencode run"| svc
  hist -->|"session export"| svc
  life --> tui
  tui --> svc
```

## Status rule

| Source | Worktree status |
|---|---|
| `session.execution.started`, `permission.replied` | running |
| `permission.asked` | awaiting permission |
| `session.execution.succeeded`, `.interrupted` | idle |
| `session.execution.failed` | error, until the next turn starts |
| Connection lost, or version unsupported | unknown |
| Connected again, or a chat child exits | read active sessions and open permission requests, then set; "not active" gives idle, but never clears an error |

`unknown` is a new status value; today unrecognised values become "stopped" or "idle".

## Chat turn decoding

`opencode run` prints one JSON line per event.

| Input | Chat panel |
|---|---|
| `sessionID` differs from the root tab's | Line is not shown; the turn ends as a conflict |
| `text`, `reasoning` | Assistant message, thinking message |
| `tool_use` (`part.id`, `part.state`) | Tool message, completed or failed |
| `error` (`type`, `message`) | The turn failed, or was interrupted if `type` is `aborted` |
| `step_start`, `step_finish`, unknown type | No message |
| Malformed line | Counted and skipped |
| Exit 0, no error, last step finished with reason `stop` | Success |
| Any other exit | Error with a short stderr tail |

After every turn the panel reloads the conversation from history, because OpenCode may answer several queued messages together (contract C4).

## Interfaces

Errors keep the existing status and message body.

| Interface | Request | Response and errors |
|---|---|---|
| `POST .../tabs` | optional `{sourceTabId}`, OpenCode tabs only; no body forks the root, as today | 201 `{tab}`, with the source tab's agent; 404 foreign tab; 409 cannot fork, no saved session, or empty; 503 service unavailable |
| Chat send, OpenCode | `{text}`, unchanged | 400 empty; 409 if this Sebenza process already has a chat turn open for the worktree, no saved session, or version too old; 503 service unavailable |
| Chat interrupt | unchanged | 409 if the service says nothing is running; 503 service unavailable: the chat panel keeps the turn as running with the error, while the worktree status is unknown |
| Launch, OpenCode | unchanged | 409 naming 2.7.0 if the version is too old or unreadable; 503 service unavailable |
| Worktree snapshot | adds `capabilities` and status `unknown` | additive; tabs already carry their session id |
| Agent summaries, profile summaries | add `supportedRuntimes`; add `runtime` | additive; the picker and worktree creation apply the same rule, and creation answers 409 if they do not fit |
| `sebenza-cli tab <branch> new [tabId]` | reuses the positional tab id of `switch` and `close` | sends `sourceTabId` |

## Decisions

1. Chat runs through `opencode run`, as Codex and Grok do through their CLIs, so the existing stream manager is reused.
2. Session create, fork, interrupt and status use the service's HTTP API, because the CLI offers no equivalent for a terminal tab or for live status.
3. In containers the terminal keeps launching with `--continue` and no session work, because the host cannot reach a container's service. The launch command checks the version there and prints the message instead of starting.
4. The status and whether an interrupt is possible come from the service, not from the child process, so they stay right after Sebenza restarts.
5. Fork is allowed by the source tab's agent, so an OpenCode tab in a Claude worktree can be forked.

## Risks

1. The service API is labelled "experimental" by OpenCode and may change in any release.
2. Saved sessions can be deleted in OpenCode; the next open then treats the id as unusable (see the data document).
3. If a tab cannot be opened after a fork, the copied session stays in OpenCode, unused.
4. The new status value must be handled in every place that lists statuses, in Rust and in the UI.
5. An interrupt from chat also stops a turn the user started in the terminal, because they share the session.
