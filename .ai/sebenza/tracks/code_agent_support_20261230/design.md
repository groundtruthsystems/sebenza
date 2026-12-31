# Design: built-in code agent support

Brief: `.ai/sebenza/solution-handover.md`. Contracts C2 to C5 were revised after gate V0: see
[revised-contracts.md](./revised-contracts.md). "Note" means a numbered item of "Acceptance Criteria" in `.ai/sebenza/inbox-note.md`.

## Overview

Sebenza runs coding-agent CLIs in tmux panes, one git worktree per task. Claude, Codex and Grok are
fully supported. OpenCode has no in-app chat or interrupt, its fork always fails, and OpenCode 2.7
broke its status and history.

This track makes all of these work on OpenCode 2.7.0 and later. In 2.7 every OpenCode terminal and
command on a machine shares one background process, the **OpenCode service**. Sebenza talks to it.

agy (Google's Antigravity CLI) is **not** added as a built-in. In **gate V0**, our test of the real
CLIs, it edited files outside the repository without asking.

## Actors

- **Dashboard user** (person): launches, chats with, interrupts and forks agents, in the UI or `sebenza-cli`.
- **Operator** (person): installs the CLIs and controls permission bypass.
- **OpenCode service** (system): owns sessions, runs turns and reports events.

## Use Cases

A *session* is one OpenCode conversation. A tab's *saved session* is the one Sebenza created or
adopted for it; it is *usable* if its id starts with `ses_`, the service knows it, and its directory is this worktree. The *root tab* is the worktree's first agent tab, shown as "Work". Users add more tabs
by forking, or by starting a fresh agent; Sebenza adds a *reviewer tab* if the worktree has a reviewer agent. Chat, interrupt, history and status always use the **root
tab's** session, as they do for every agent today; only fork can pick another tab. A *runtime* is
where the agent runs: on the host, or in a container. A *profile* is the project's saved launch
settings, including bypass and model. "Operator answer" means the reply that confirmed the revised contracts.

| ID | Actor | Trigger | Main flow | Covers |
|---|---|---|---|---|
| UC-01 | Dashboard user | Opens an OpenCode tab on the host | 1. Check the version 2. Create the session, or reuse the saved one 3. Save its id on the tab 4. Open the terminal on it | C2 |
| UC-01a | Dashboard user | OpenCode is older than 2.7.0, or its version is unreadable | 2'. Refuse, naming the required version; create nothing | Operator answer 1 |
| UC-01b | Dashboard user | Reopens a worktree whose tab has no usable saved session (made by an older Sebenza) | 2'. Root tab adopts this worktree's newest session, close to what `--continue` does today; any other tab gets a new one | C2 |
| UC-01c | Dashboard user | Reopens a worktree while the service or version check fails | 2'. Refuse the reopen if the root tab runs OpenCode; for another OpenCode tab, keep it and its id, and show the reason in its pane | C2 |
| UC-02 | Dashboard user | An OpenCode turn starts, asks permission, or ends | 1. The service reports it 2. Status shows running, awaiting permission, idle or error | Status repair |
| UC-02a | Dashboard user | Service down, or its password missing or refused | 1'. Status shows unknown | Operator answer 3 |
| UC-03 | Dashboard user | Looks at an agent's controls | 1. Server works out capabilities for the agent and runtime 2. UI shows only those | Note 5 |
| UC-04 | Operator | Runs `sebenza-cli init` | 1. Look on `PATH`, then in the known install folder (`~/.local/bin/agy`) 2. Print the versions of agy and OpenCode 3. Flag OpenCode below 2.7.0 | Note 6 |
| UC-04a | Operator | agy is not installed | 1'. Print "missing" | Note 6 |
| UC-05 | Dashboard user | Sends a chat message to an OpenCode worktree | 1. Panel names the session 2. Send 3. Reply streams in 4. An open terminal shows it too | Note 8 |
| UC-05a | Dashboard user | A chat turn is running, or the root tab has no usable saved session | 2'. Refuse with the reason; for the second, say to reopen the worktree | C4 |
| UC-05b | Dashboard user | The turn fails, stalls, or the service or Sebenza stops | 3'. Show the error; then read the real state from the service | C4 |
| UC-06 | Dashboard user | Interrupts an OpenCode chat turn | 1. Ask the service to stop the root tab's session, whether the turn came from chat or the terminal 2. Worktree is idle; other worktrees are untouched | Note 9 |
| UC-07 | Dashboard user | Forks an OpenCode tab | 1. The service copies the tab's saved session 2. A new tab opens on the copy | Note 10 |
| UC-07a | Dashboard user | The tab has no saved session, or it is empty | 1'. 409 with the reason; no tab | Note 11 |
| UC-08 | Dashboard user | Reads an OpenCode conversation | 1. Export the root tab's session 2. Show it (host only) 3. If the service is down, say that opening an OpenCode tab starts it | History repair |
| UC-09 | Dashboard user | Uses Claude, Codex or Grok | 1. Everything behaves as before | Note 12 |
| UC-10 | Operator | Reads the docs | 1. Find the OpenCode version and limits, and why agy is not built in | Note 13 |

The diagram approximates a UML use-case diagram.

```mermaid
flowchart LR
  user([Dashboard user])
  op([Operator])
  oc([OpenCode service - system])
  user --> UC01[UC-01 Open an OpenCode tab]
  user --> UC02[UC-02 See OpenCode status]
  user --> UC03[UC-03 See only supported actions]
  user --> UC05[UC-05 Chat with OpenCode]
  user --> UC06[UC-06 Interrupt an OpenCode turn]
  user --> UC07[UC-07 Fork an OpenCode tab]
  user --> UC08[UC-08 Read a conversation]
  user --> UC09[UC-09 Use Claude, Codex or Grok]
  op --> UC04[UC-04 Check installed tools]
  op --> UC10[UC-10 Read agent limits]
  UC01 --> oc
  UC02 --> oc
  UC05 --> oc
  UC06 --> oc
  UC07 --> oc
  UC08 --> oc
```

OpenCode's capabilities, by runtime. For the other agents nothing changes: chat, interrupt and fork already work on the host only, and the UI now hides them in containers. The flags are the existing ones in `agent_registry.rs`.

| Runtime | Terminal | Resume | Chat | Interrupt | History | Fork | Status |
|---|---|---|---|---|---|---|---|
| Host | yes | yes | yes | yes | yes | yes | yes |
| Container | yes | yes | no | no | no | no | unknown |

`permission_interception` (answering an agent's permission prompt from Sebenza) stays false for every agent.

## Activity

One OpenCode chat turn (UC-05, UC-06).

```mermaid
flowchart TD
  send[User sends a message] --> saved{Root tab has a saved session of this worktree?}
  saved -- no --> refuse[409 with the reason]
  saved -- yes --> busy{Has Sebenza a chat turn open here?}
  busy -- yes --> refuse
  busy -- no --> run[Start opencode run on the session, message on stdin]
  run --> stream[Stream the reply; the service queues it if the terminal is busy]
  stream --> ends{How does it end?}
  ends -- finished --> idle[Service reports idle]
  ends -- user interrupts, or a time limit --> int[Ask the service to interrupt this session id]
  int --> idle
  ends -- run fails or the service stops --> err[Show the error]
  err --> up{Service reachable?}
  up -- no --> unknown[Status unknown until it is back]
  unknown --> read
  up -- yes --> read[Ask the service whether the session is still active]
  read -- still active --> running[Worktree shows running until the service reports idle]
  read -- not active --> done[Idle, or error if the turn failed]
  running --> idle
```

## Class

Not produced: no entity is added. A tab's existing `sessionId` field is reused.

## Component

See [application-architecture.md](./application-architecture.md).

## Architecture

| Domain | Document | Scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | In scope |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | In scope |
| Security | [security-architecture.md](./security-architecture.md) | In scope |

## Impact Analysis

- `common`: agent registry, OpenCode launch commands, tab and fork lifecycle, history export and its parser, metadata writes.
- `sebenza-server`: a small OpenCode service client, chat send and interrupt, `agent_stream.rs`, snapshots.
- `sebenza-cli`: `init`, and an optional source tab on `tab new`, because the CLI must match the UI (workflow rule 8).
- Frontend: capability table, unknown status, session label, fork from the selected tab (OpenCode only).
- Removed: the generated OpenCode plugin, which 2.7 refuses to load.
- Behaviour change: OpenCode 1.x stops working in Sebenza, with a message naming 2.7.0.
- Behaviour change: chat, interrupt, fork and status for OpenCode work on the host only. In containers OpenCode is terminal only: Sebenza has no saved session there, so history says it is unavailable.
- Known limit: after a session switch inside the terminal, Sebenza's chat, fork **and status** still follow the saved session. The chat panel and the fork button name that session.
- Known limit: OpenCode tabs other than the root tab do not affect the worktree's status.

## Acceptance Criteria

"Met" means this design delivers it. IDs are from `.ai/sebenza/solution/requirements.md`.

| Criterion | Outcome | Note |
|---|---|---|
| AC-01, AC-02, AC-03 agy in the picker, terminal, status | **Not met** | agy is left out |
| AC-04 agy capabilities work or are false | **Dropped** | No agy agent to declare them; reasons are documented |
| AC-05 no unsupported actions offered | Met | |
| AC-06 `init` detects agy | Met | |
| AC-07 warning for a custom agent `agy` | **Dropped** | Nothing shadows it, so a custom `agy` keeps working |
| AC-08 OpenCode chat | **Met on the host, not in containers** | A worktree opened by an older Sebenza must be reopened once first |
| AC-09 OpenCode interrupt | **Met on the host, not in containers** | |
| AC-10 fork without a 409 | **Met on the host, not in containers** | A session with no messages yet still returns 409 |
| AC-11 fork with no known session | Met | |
| AC-12 Claude, Codex, Grok unchanged | Met | |
| AC-13 docs list agy | **Changed** | They give the tested version and why it is not built in |
| AC-14 no tab holds a generated id | **Changed** | The root tab keeps its id. Sebenza may choose an id, but the session exists in OpenCode before the id is saved. Old tabs keep an invented id until reopened |
| AC-15 test safeguards | **Changed** | The agy flag check no longer applies; the rest is met |

## Open Questions for Refinement

- All OpenCode results come from one provider, Grok, on Linux. Other providers may stream or fail differently. Proposed: accept, and document it.
- **For the operator:** another web site can already send prompts and may read transcripts through Sebenza's unprotected project routes, for every agent (T-010, open). OpenCode chat adds one more. Proposed: accept here, and fix all routes together in a separate item, because covering only three would not close the hole.
- What happens to a turn that is running when the service dies is untested. The design reads the real state afterwards instead of assuming.
- Subagent sessions are untested. Proposed: ignore events for sessions that no tab has saved.
