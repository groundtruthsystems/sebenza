# Sebenza

**Manage Git worktrees with AI coding agents — from your browser.**

Sebenza is a self-hosted dashboard for running many coding tasks in parallel. Each
task lives in its own **Git worktree** with a dedicated AI agent (Claude, Grok, Codex,
OpenCode, or your own CLI) running in a **tmux-backed terminal** you can drive from the browser.
It watches your pull requests and CI, visualises task progress, and lets you spin
worktrees up, merge them, and tear them down without leaving the dashboard.

One server serves every project you register, on a single port, under per-project
URL prefixes — and everything the dashboard does is also available from the
`sebenza-cli` command line.

---

## Features

- **Worktree lifecycle** — create, open, close, label, archive, merge, and remove
  Git worktrees, each on its own branch, from the UI or CLI.
- **AI agents in the browser** — launch `claude`, `grok`, `codex`, `opencode`, or a custom agent in a
  worktree; interact through an embedded terminal or the in-app **web chat**.
- **Inbox** — take notes before you know which repo they belong to. Drafts are plain
  markdown with mermaid, edited in the dashboard with a live preview, and converted
  into worktrees when you are ready — one draft can fan out to several worktrees
  across different projects, each with its own branch, agent, and prompt. Items carry a
  priority, grouped comments, and requests from the worktrees they produced; an optional
  per-item **system agent** triages those requests and proposes answers for you to confirm.
- **Tracks board** — a per-worktree Kanban view of a project's Sebenza tracks
  (`.ai/sebenza/tracks.json`, written by the `sebenza` Claude Code plugin):
  phases as cards grouped by track, drill-down into tasks/subtasks, and `spec.md` /
  `design.md` rendered with mermaid diagrams.
- **Registry portfolio** — `/registry` aggregates tracks across *every* project in
  the plugin's user-scoped registry (`~/.ai/sebenza/registry.json`), with a
  cross-project status rollup and every blocker in one list.
- **PR & CI monitoring** — surfaces GitHub PR state, review comments, and CI status
  per worktree (via the `gh` CLI); optionally auto-removes a worktree when its PR
  merges.
- **Oneshot mode** — run an agent worktree start-to-finish from the CLI, streaming
  the conversation to stdout and auto-closing when it's done.
- **"Open in…" launchers** — open a worktree in your editor of choice (e.g. Zed,
  IntelliJ) with one click.
- **Multi-project, one port** — register any number of repos; each is served under
  its own `/<prefix>` on the shared dashboard.
- **Runs as a service** — install a systemd (Linux) or launchd (macOS) unit so the
  dashboard starts on boot.

## Architecture

A Cargo workspace (Rust) plus a React frontend:

| Component | Path | What it is |
|---|---|---|
| **`common`** | `crates/common` | Shared library: config, domain model, adapters (git, tmux, fs, lxc, apple container…), services. |
| **`sebenza-server`** | `crates/sebenza-server` | The axum HTTP/WebSocket daemon. Binary: **`sebenza-server`**. |
| **`sebenza-cli`** | `crates/sebenza-cli` | All-HTTP command-line client. Binary: **`sebenza-cli`**. |
| **frontend** | `frontend` | React 19 + Zustand + Vite + Tailwind SPA; talks to the server over `/api` + `/ws`. |

Terminals are real tmux windows bridged to the browser over a PTY WebSocket, so a
session survives even if you close the tab or the CLI process.

---

## Getting started

### 1. Prerequisites

- **git** and **tmux** — required for worktrees and terminal sessions.
- Optional: **`gh`** (PR/CI monitoring), **`lxc-create`** (Linux sandbox) or **`container`** (macOS 26 Apple Silicon sandbox), and
  the built-in agent CLIs — **`claude`**, **`grok`** (1.0.5+), **`codex`**, **`opencode`** (2.7.0+; older versions are
  refused, see [OpenCode](#opencode)).
  `sebenza-cli init` lists which it found and at what version.

Building from source additionally needs **Rust 1.89+** (2024 edition) and
**Node.js 20+** with npm — see [Build from source](#build-from-source).

### 2. Install

The install script grabs the latest [GitHub Release](https://github.com/groundtruthsystems/sebenza/releases)
build for your platform, verifies its checksum, and drops `sebenza-server` and
`sebenza-cli` into `~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/groundtruthsystems/sebenza/main/scripts/install.sh | bash
```

The dashboard UI is embedded in `sebenza-server`, so those two binaries are the
whole install — there is nothing else to put on disk.

Prebuilt binaries cover **Linux** (x86-64, arm64) and **macOS** (Apple Silicon).
On an Intel Mac, build from source.

If `~/.local/bin` isn't on your `PATH`, the script tells you what to add to your
shell profile. To customise the install, run the script directly:

```bash
curl -fsSL https://raw.githubusercontent.com/groundtruthsystems/sebenza/main/scripts/install.sh -o install.sh
bash install.sh --dir /usr/local/bin      # where to install (default ~/.local/bin)
bash install.sh --version v0.1.0          # pin a release (default: latest)
bash install.sh --uninstall               # remove the binaries again
```

Each flag has a matching environment variable — `SEBENZA_INSTALL_DIR`,
`SEBENZA_VERSION`, `SEBENZA_REPO` — and `GITHUB_TOKEN` is used for the release
lookup when set. Re-running the script upgrades an existing install in place.

#### Sebenza skills for Claude Code

The Sebenza workflow skills (`sebenza-architect`, `-plan`, `-implement`,
`-review`, `-revert`, `-setup`, `-status`), their specialist architect agents and
inbox hooks live in this repository under [`skills/`](skills/). The repository
root is a Claude Code marketplace named `sebenza`, with one plugin, also named
`sebenza`:

```bash
claude plugin marketplace add groundtruthsystems/sebenza   # or a path to a local clone
claude plugin install sebenza@sebenza
```

On Claude Code 2.1.275 or later this is one step:
`/plugin install sebenza --marketplace groundtruthsystems/sebenza`.
`install.sh --with-plugin` does the same after installing the binaries. The
plugin used to be `sebenza@gts-agent-skills`; see
[`skills/MIGRATION.md`](skills/MIGRATION.md) for where it came from.

### 3. Configure a project

Every repo Sebenza serves needs a `.ai/sebenza.yaml`. From inside your project:

```bash
cd ~/code/my-project
sebenza-cli init          # dependency checks + scaffolds .ai/sebenza.yaml
```

`init` writes a starter config (and, if a built-in agent CLI is available, adapts it to
your project). You can also copy and edit [`.ai/sebenza.example.yaml`](.ai/sebenza.example.yaml)
by hand.

### 4. Run the dashboard

From your project directory:

```bash
sebenza-cli serve          # starts sebenza-server with the embedded dashboard
```

Then open **http://localhost:5111** — the dashboard opens on your project. Add
`--app` to launch it in a minimal browser window. The UI is embedded in the
binary, so this works from any directory with nothing else on disk.

> **Dev override:** to serve a freshly-built SPA from disk without recompiling the
> server, set `SEBENZA_FRONTEND_DIST=/path/to/sebenza/frontend/dist` — when set, the
> server serves that directory instead of the embedded bundle.

### 5. Create a worktree and start working

In the dashboard: pick a base branch, name a branch, choose an agent, and hit
create. Or from the CLI:

```bash
sebenza-cli add my-feature --agent claude   # create + open a worktree
sebenza-cli list                            # see worktrees and their status
sebenza-cli send my-feature "add a health check endpoint"
sebenza-cli merge my-feature                # merge into main and remove
```

### OpenCode

OpenCode needs version **2.7.0 or later**; an older version is refused with a message naming the
version it needs. All its sessions run in one background service on your machine, and Sebenza reads
status and history, chats, interrupts and forks through that service.

- **Chat** appears in the narrow (mobile) layout. On a wide screen, turn it on in the browser console
  with `localStorage.setItem("wt-use-web-chat-ui", "true")` and reload; there is no setting for it yet.
  Chat and fork use the session named in the panel. If you switch session inside the terminal,
  Sebenza cannot see it.
- **OpenCode runs shell commands without asking** unless your OpenCode configuration says otherwise,
  in the terminal and in chat. In chat, a command set to `ask` is rejected: approve it in the terminal.
- **In an lxc or Apple sandbox** OpenCode is terminal-only: no chat, interrupt, history or fork.
- **`oneshot` does not print OpenCode's replies.** The run works; read the replies in the dashboard.
- **Status "unknown"** means Sebenza cannot reach the service. Opening an OpenCode tab starts it.
- **Under systemd**, a service that Sebenza started stops with Sebenza, for your other terminals too.
  Run `opencode service start` yourself first.
- Any program running as your user can read the service's password and control every OpenCode session.
  A repository's OpenCode plugins load into the same service, so only open repositories you trust.
- Auto-naming passes your prompt as a command argument, which your other programs can see.
- Tested on Linux with xAI models only. macOS and other providers have not been tried.

### Antigravity (agy)

`sebenza-cli init` detects `agy`, but it is **not** a built-in agent. In tests with 1.6.7 it ran commands
without approval when headless and edited files outside the repository without asking, even in
`accept-edits` mode. You can add it as a custom agent, at your own risk.

### Register more projects

```bash
sebenza-cli project add ~/code/another-repo
sebenza-cli project ls
```

They all appear on the same dashboard, each under `/<prefix>`.

---

## Build from source

Needed for Intel macOS, and for hacking on Sebenza. Requires **Rust 1.89+** (2024
edition) and **Node.js 20+** with npm.

```bash
git clone https://github.com/groundtruthsystems/sebenza.git && cd sebenza

# 1. Build the frontend first (produces ./frontend/dist/)
cd frontend && npm install && npm run build && cd ..

# 2. Build the backend — this EMBEDS ./frontend/dist into the sebenza-server
#    binary, so the dashboard UI ships inside the executable.
cargo build --release
```

> Build the frontend before the backend: a release build bakes `frontend/dist`
> into `sebenza-server`, so the server serves the UI from any directory with no
> extra files. (Rebuild the backend after changing the frontend to re-embed it.)

For convenience, put the two binaries on your `PATH`:

```bash
export PATH="$PWD/target/release:$PATH"   # sebenza-cli, sebenza-server
```

## CLI overview

`sebenza-cli --help` lists everything. Common commands:

| Command | Description |
|---|---|
| `serve` | Start the dashboard server (`--app` opens app mode). |
| `init` | Interactive project setup. |
| `add` / `remove` | Create / remove a worktree. |
| `open` / `close` | Open / close a worktree's session (without removing it). |
| `list` | List worktrees and status. |
| `send` | Send a prompt to a running worktree agent. |
| `merge` | Merge a worktree into the main branch and remove it. |
| `label` / `archive` / `unarchive` | Organise worktrees. |
| `tab` | List/create/switch/close agent tabs in a worktree. |
| `prune` / `restore` | Remove closed worktrees / re-open previously-open sessions. |
| `oneshot` | Run a worktree start-to-finish, streaming to stdout (OpenCode's replies are not printed). |
| `login` | Sign in as the operator; confirm the printed code in the dashboard (`--status`, `--logout`). |
| `inbox` | `ls` / `show` / `new [--kind solution]` / `edit` / `link` / `drop` / `rm` drafts; `solution`, `coordinator` and `factory` for the [software factory](#software-factory); `convert`, `convert-instructions` and `job`; `priority`; `comment` / `comments`; `requests`, `confirm` / `reject` / `redeliver` / `retry-triage`; `draft-help`, `agent-job`; `redact`. See [Inbox](#inbox). |
| `project` | `ls` / `add` / `rm` / `migrate` the served projects. |
| `service` | Install/uninstall the systemd/launchd service. |
| `completion` | Print a bash/zsh completion script. |

Without `--port`, CLI commands target the live server for the current project
(discovered automatically); pass `--port N` to target a specific instance.

## Configuration & data

| What | Location |
|---|---|
| Project config | `<repo>/.ai/sebenza.yaml` (+ `.ai/sebenza.local.yaml` for local overrides) |
| Machine-wide launchers and the inbox system agent | `~/.ai/sebenza.yaml` (`launchers:`, `systemAgent:` — see [The system agent](#the-system-agent)) |
| Server state (project registry, instances) | `~/.ai/sebenza/` |
| Inbox drafts | `~/.ai/sebenza/inbox/<ulid>.md` — global, outside every repo; beside each, `<ulid>.events.jsonl` (comments, requests, decisions) and `<ulid>.session.json` (system agent session) |
| Control token | `~/.config/sebenza/control-token` |
| Environment | `PORT` (server port, default `5111`); `SEBENZA_HOST` (bind host, default `127.0.0.1`); `SEBENZA_FRONTEND_DIST` (optional — serve the SPA from disk instead of the embedded bundle) |

## Inbox

An idea rarely arrives knowing which repository it belongs to. The inbox is where it
waits: a global store of markdown drafts at `~/.ai/sebenza/inbox/`, reachable at
`/inbox` or from the icon rail, and usable before any project is registered.

Each draft is one self-contained `.md` file — YAML frontmatter, then the body — named
by an opaque id rather than its title, so renaming never moves the file. They are
ordinary files: edit them in the dashboard or in your own editor, and the dashboard
notices an external change rather than overwriting it.

The list shows active items. Closed solutions and dropped items are left out until you turn
on **Show completed**, or pass `--all` to `sebenza-cli inbox ls`; they are then marked
Closed or Dropped. Nothing is deleted: a link to a completed item still opens it, and a search
with no active match says how many completed items match.

> **Do not put PHI in the inbox.** Drafts, comments and requests are stored in plaintext
> and, when the system agent is enabled, sent to its model provider. The editor and the
> comment box say so permanently; the scan described under [Warnings](#warnings) is a
> heuristic backstop, not a control.

### Priority

Every item has a priority, `P0` (most urgent) to `P3`, defaulting to `P2`. Lists sort by
priority, then newest first. The system agent may set it while triaging a request; a
priority *you* set is an **override** the agent never changes until you clear it, which
hands control back. Every change is recorded as an event.

```bash
sebenza-cli inbox priority <draft-id> P0      # set the override
sebenza-cli inbox priority <draft-id> clear   # hand it back to the agent
```

### Comments

Comments are grouped: one **overall** thread for the item, plus one thread per worktree
it was converted into. You, the system agent and the worktree agents all comment;
each comment is an immutable event in the item's `<ulid>.events.jsonl` sidecar and
renders as inert, sanitised markdown.

```bash
sebenza-cli inbox comment <draft-id> 'overall note'
sebenza-cli inbox comment <draft-id> --worktree ~/code/acme:fix-scorer 'note for one worktree'
sebenza-cli inbox comments <draft-id>
```

### Requests from worktrees

A worktree agent that needs a decision can ask for one. Inside a converted worktree,
`sebenza-agentctl` (the helper Sebenza already provides to every worktree agent) files
against the item the worktree came from, read from `.ai/sebenza/inbox-origin.json`:

```bash
sebenza-agentctl request --title 'Which loader?' --body 'Should the tests use the fixture loader?'
sebenza-agentctl request --body -          # read the body from stdin
sebenza-agentctl comment --body 'progress: parser done'
```

A request lands in that worktree's group; one claiming a worktree the item was never
converted into is refused. Size, rate and open-request limits apply.

A request moves through **open → proposed → confirmed → resolved** (or
**delivery_failed**). With the system agent enabled, each new request is **triaged**: the
agent sets the item's priority (unless you have overridden it) and either proposes a
resolution, leaves advice as a comment, or does nothing. Advice is never delivered. A
triage that fails or times out leaves the request open and flagged, for you to retry.

Nothing reaches a worktree until you decide:

- **Confirm** the proposal as shown, or **edit** it first, or — with no proposal — write
  the resolution yourself. Confirm quotes the content hash of the text you were shown,
  so a proposal that changed underneath you is a `409`, not a silent swap.
- On confirm, the text is stripped of terminal escapes, control characters and tmux
  syntax, fenced as data, and pasted into the **origin worktree's agent pane only**.
- **Reject** with a reason reopens the request.
- If the pane is gone, the request is `delivery_failed`; **redeliver** retries it.
- **Retry triage** re-runs the agent on a flagged request.

```bash
sebenza-cli inbox requests <draft-id>
sebenza-cli inbox confirm <draft-id> <request-id>                 # the proposal as shown
sebenza-cli inbox confirm <draft-id> <request-id> --body 'use v2'  # edited or your own
sebenza-cli inbox reject <draft-id> <request-id> 'wrong loader'
sebenza-cli inbox redeliver <draft-id> <request-id>
sebenza-cli inbox retry-triage <draft-id> <request-id>
```

Every proposal, priority change, confirm, reject and delivery is audited (metadata only).

### The system agent

Each item can have its own **system agent**: a headless `claude -p` session, resumed with
`--resume` for every job on that item, that triages requests, helps draft, and writes
conversion instructions. It is **claude only** — the one CLI that can be held to read-only
tools headlessly — and runs in `plan` permission mode with `Read`/`Grep`/`Glob` only, in an
empty per-item scratch directory, with an environment allowlist that excludes
`SEBENZA_CONTROL_TOKEN`. It never runs yolo, and it can only answer: every change it
causes is made by the server, and nothing it writes is delivered without your confirm.

It is **off unless configured**: with no `systemAgent` block in `~/.ai/sebenza.yaml`
there is no agent, and the inbox works exactly as before (draft help and convert
instructions report it unavailable and fall back). Adding the block turns it on:

```yaml
# ~/.ai/sebenza.yaml (machine-wide; the inbox is global)
systemAgent:
  enabled: true          # kill switch; a present block defaults to true
  agent: claude          # the only accepted value; grok/codex/opencode are a startup error
  model: claude-haiku-4-5  # passed as --model; omit for the CLI default
  maxConcurrent: 2       # agent processes at once, across all items (1-16)
  timeoutSecs: 120       # per job; past it the whole process group is killed (1-3600)
  turnCap: 40            # turns on one session before it is re-seeded from the item (1-1000)
  # binary: /path/to/claude   # override the CLI (default: `claude` on PATH); tests use a stub
```

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `true` when the block is present; off when the block is absent | `false` spawns no jobs. |
| `agent` | `claude` | Only `claude` is accepted. |
| `model` | unset (CLI default) | Model for every job. |
| `maxConcurrent` | `2` | Global concurrency. Jobs on one item run one at a time; interactive jobs go before triage. |
| `timeoutSecs` | `120` | Per-job wall-clock limit. |
| `turnCap` | `40` | Session length before re-seeding from the item and its last 20 comments. |
| `binary` | `claude` on `PATH` | Path to the agent binary. |

An invalid block — `agent: grok`, an unknown key, a number out of range — stops the
server at startup rather than running with a different agent than you asked for. After a
restart, open requests whose triage never finished are triaged again, once each (a
flagged one waits for your retry). Follow a job with
`sebenza-cli inbox agent-job <draft-id> <job-id>` (the dashboard streams it live).

### Draft help

**Ask agent** in the editor (or `sebenza-cli inbox draft-help`) asks the system agent to
rework the body, optionally following an instruction. It returns a *proposed* body and
never writes the draft: applying it goes through the normal hash-gated save, so if you
kept typing meanwhile you get a merge view rather than an overwrite.

```bash
sebenza-cli inbox draft-help <draft-id> --instruction 'make it a spec' --watch
sebenza-cli inbox draft-help <draft-id> --apply   # save it, unless the body changed meanwhile
```

### Diagrams in the dashboard

**New diagram** on an inbox item offers UML activity (with swimlanes) and UML deployment
diagrams, the other Mermaid kinds, and BPMN. All but BPMN are saved as `uml` notes: Mermaid
text that agents read as it is. Text the canvas cannot keep opens as source and is saved
exactly as typed.

On activity and deployment diagrams, the **Library** panel holds components shared by every
solution. Select an element and choose **Save to library** to add one; click or drag a result
to place a linked copy. A component is placed as the nearest type the diagram has: a swimlane
becomes a node on a deployment diagram. When a component changes, its copies are marked
*update*. Open the diagram to see what differs, then accept the new values or keep the copy.
No diagram changes until you accept and save it. Closed solutions show no marks.

### Diagram notes from the command line

A note can be a BPMN diagram (`diagram`) or a UML diagram as Mermaid text (`uml`), up to
128 KiB each. A new note is BPMN unless `--type uml` is given; replacing one keeps its type:

```bash
sebenza-cli inbox diagram put <draft-id> flow.mmd --type uml --title 'Call handling'
sebenza-cli inbox diagram get <draft-id> <note-id> > flow.mmd
sebenza-cli inbox diagram put <draft-id> flow.mmd --note <note-id>
```

### Shared diagrams

A diagram does not need an inbox item. **Diagrams** in the nav rail (`/inbox/diagrams`) keeps
UML and BPMN diagrams on their own, each with a title, description and tags. Search or filter
the list, preview a diagram, and create, edit, duplicate or delete one there.

To use one, choose **Import diagram** beside **New diagram** on any item or solution. To go the
other way, choose **Save to shared** on a diagram note. Both make a copy: later changes to
either one, or deleting it, leave the other alone.

```bash
sebenza-cli diagrams list                           # add --json for scripts
sebenza-cli diagrams get <id> --json > flow.json
sebenza-cli diagrams put flow.json                  # a new diagram
sebenza-cli diagrams put flow.json --id <id>        # over the revision flow.json was read at
sebenza-cli diagrams import <id> <item-id> --title 'Call handling'
sebenza-cli diagrams delete <id> --expected-revision <revision>
```

- Reading needs no login. Saving and deleting are operator-only: run `sebenza-cli login` first.
  Importing is an ordinary note write, so agents may do it.
- A diagram may be 128 KiB and there may be 500. An import must also fit the item's own budget.
- Text that looks like a secret or PHI is refused until you confirm it (`--confirm-sensitive`).
  Shared diagrams are visible from every project and are not encrypted, so keep both out.
- The daemon keeps one JSON file per diagram in `~/.ai/sebenza/diagrams/`. Nothing else holds a
  copy, so include that folder in your backups. A file that cannot be used is listed with the
  reason and left as it is.

### Set up a Google Cloud bucket for shared diagrams

A team can also share diagrams across machines through a private Google Cloud Storage (GCS)
bucket, where one person at a time edits each diagram. It is off until you name a bucket.
Sebenza never creates a bucket or changes its settings, so an administrator does steps 1 and 2.
Everyone on the team does steps 3 to 5 on their own machine. All steps need the
[gcloud CLI](https://cloud.google.com/sdk/docs/install).

> Remote diagrams have not been tried against a real bucket yet. Start with a bucket made for
> testing, and run the [two-machine check](docs/remote-diagrams.md#two-machine-check) before your
> team relies on it. **Keep patient data (PHI) and secrets out of the bucket.**

**1. Create a private bucket**, used for nothing else. Sebenza refuses a bucket that does not
enforce public access prevention itself. Soft delete lets you restore a deleted diagram.

```bash
gcloud storage buckets create gs://YOUR_BUCKET --project=YOUR_PROJECT --location=YOUR_LOCATION \
  --public-access-prevention --uniform-bucket-level-access --soft-delete-duration=30d
```

**2. Give each person access.** Create a role with only the permissions Sebenza needs, then grant
it on the bucket. For someone who should only read, make a second role without the `create`,
`update` and `delete` permissions.

```bash
gcloud iam roles create sebenzaDiagramEditor --project=YOUR_PROJECT \
  --title="Sebenza diagram editor" \
  --permissions=storage.buckets.get,storage.objects.get,storage.objects.list,storage.objects.create,storage.objects.update,storage.objects.delete

gcloud storage buckets add-iam-policy-binding gs://YOUR_BUCKET \
  --member=user:PERSON@example.com \
  --role=projects/YOUR_PROJECT/roles/sebenzaDiagramEditor
```

**3. Sign in to Google** with an identity that can reach this bucket and nothing else, because any
program running as you can use the same sign-in. Sebenza never stores it.

```bash
gcloud auth application-default login
```

**4. Name the bucket** in `~/.ai/sebenza.yaml`, with the same `bucket` and `prefix` for the whole
team:

```yaml
remoteDiagrams:
  bucket: YOUR_BUCKET          # the name only, without gs://
  prefix: team-a               # optional folder in the bucket
  displayName: Ada             # optional; shown to others while you hold a lock
```

**5. Restart Sebenza and check it.** Then choose **Remote** on the Diagrams page, or add `--remote`
on the command line.

```bash
sebenza-cli diagrams status
sebenza-cli diagrams list --remote
```

[Remote diagrams](docs/remote-diagrams.md) covers the administrator's checklist, locks, error
messages and what to do when someone leaves.

### Diagram helper

**Helper** on the Diagrams page opens a chat about the shared diagrams. Ask a question, or ask
for a change to the chosen diagram, to others you pick, or for a new one, and attach library
components for it to use. The helper cannot save anything: each change comes back as a proposal
with a preview and a list of what it adds, changes and removes. Tick the changes you accept and
choose **Apply**, or **Ignore** it.

```bash
sebenza-cli diagrams chat say 'Rename the first step to Triage' --diagram <id>
sebenza-cli diagrams chat log                       # add --json for scripts
```

- It runs on Linux only: its confinement is not proven on other systems yet, so there it refuses
  each message. The rest of the Diagrams page works everywhere.
- It needs the `claude` CLI, version 2.1.358 or later, whatever agent your other roles use. The
  helper can read only copies made for that message, in a private folder that is deleted
  afterwards.
- Chatting is operator-only: run `sebenza-cli login` first. Proposals are applied, and permission
  to send sensitive text is given, only on the web page.
- **What leaves your machine:** your messages, the conversation so far, and the shared diagrams
  and components go to the provider shown in the panel, which keeps them on its own terms. **Do
  not enter patient information.** Text that looks like a secret or PHI is held back until you
  allow that one item, but the check misses names and ordinary clinical prose. What was sent
  cannot be recalled.
- **What is kept:** the newest 200 messages stay, unencrypted, in `~/.ai/sebenza/diagram-chat/`
  until you choose **Clear**; they do not expire. A proposal you do not decide on expires after
  7 days. If the daemon is killed during a message, the copies stay in the temporary folder
  (`TMPDIR`, else `/tmp`) until the next message or start.
- `TMPDIR` must not be inside a folder closed to agents, such as `~/.ai`, or the helper does not
  run.

Settings are optional, in `~/.ai/sebenza.yaml`:

```yaml
factory:
  diagrams:
    helper:
      model: claude-opus-5-6   # default: the Coordinator's model if it runs claude
      timeout_secs: 180        # per attempt (1-600)
```

Remove the `diagrams` block before you go back to an older Sebenza, which refuses to read it.

### Diagram library

Swimlanes, nodes, devices and other UML elements you reuse can be saved once as **library
components** and placed on any activity or deployment diagram, in every solution. The daemon
keeps one JSON file per component in `~/.ai/sebenza/diagram-library/`.

```bash
sebenza-cli diagram-library list                    # add --json for scripts
sebenza-cli diagram-library get <id> --json > lane.json
sebenza-cli diagram-library put lane.json           # a new component
sebenza-cli diagram-library put lane.json --id <id> # over the revision lane.json was read at
sebenza-cli diagram-library delete <id> --expected-revision <revision>
```

A component file needs a `umlType` and a `name`; the rest is optional:

```json
{ "umlType": "swimlane", "name": "Sangoma", "stereotype": "voice",
  "description": "The demo PBX", "tags": ["pbx"], "properties": { "site": "Demo" } }
```

- `umlType` is one of `swimlane`, `action`, `object`, `send`, `receive`, `node`, `device`,
  `environment`, `artifact`, `component`, `database` or `interface`, and cannot change later.
  Names are unique per type, ignoring case and spacing.
- Reading needs no login. `put` and `delete` are operator-only: run `sebenza-cli login` first.
- An edit or delete names the revision it was based on and is refused if the component changed
  since. Deleting a component does not touch copies already placed in diagrams.
- Text that looks like a secret or PHI is refused unless you repeat the command with
  `--confirm-sensitive`. Components are visible from every solution, so keep both out.

### Converting a draft

**Convert** turns one draft into worktrees. Add a row per worktree, each with its own
project, branch, source branch and prompt (up to ten per conversion). The source
branch is what the new worktree forks from; leave it blank for the project's default,
and the field suggests that project's branches as you type. Every created worktree gets the
target's prompt *and* a copy of the whole draft at `.ai/sebenza/inbox-note.md`, so the
agent can re-read the notes and diagrams after its first turn.

From the CLI, a target is `project:branch:prompt`:

```bash
sebenza-cli inbox new "Rework the claims scorer"
sebenza-cli inbox convert <draft-id> \
  ~/code/acme:fix-scorer:'rewrite the scorer' \
  ~/code/beta:add-metrics:'add the metrics endpoint' --watch
```

Each worktree forks from its project's default branch unless told otherwise.
`--base` sets the source for every target; `branch@source` overrides it for one,
which is what you want when targets span projects whose defaults differ:

```bash
sebenza-cli inbox convert <draft-id> --base develop \
  ~/code/acme:fix-scorer:'rewrite it' \
  ~/code/beta:hotfix@main:'patch it'
```

Targets are validated as a set before anything runs, so a bad branch name or an
unregistered project fails the whole request rather than leaving half a fan-out
behind. Once it starts, targets are independent: one failure does not touch the
others, and each outcome — success or not — is recorded in the draft as it happens.

The draft survives conversion, marked promoted, carrying back-links to everything it
produced. Converting again pre-fills from the previous wave.

### Convert instructions and architect-first launch

With the system agent enabled, every target gets a **system instruction** — what that
worktree's portion of the item is, informed by the item and its comments. Click **Draft
instructions** in the convert dialog to review and edit them first; otherwise **Create**
drafts them itself before launching. Every worktree's launch prompt points its agent at
the full item (`.ai/sebenza/inbox-note.md`) — never your prompt alone. A target in a
project with a Sebenza workspace (`.ai/sebenza/index.md`) launches **architect-first**:
its agent is told to run the `sebenza-architect` skill on its portion, with the item,
your prompt and the system instruction. The fallbacks:

- no Sebenza workspace, or architect-first turned off: a direct instruction with the
  item note, your prompt and the system instruction;
- the agent disabled, failed or timed out: the same launch without a system instruction.

`conversions[]` records each target's system instruction and whether it launched
architect-first.

```bash
sebenza-cli inbox convert-instructions <draft-id> ~/code/acme:fix-scorer:'rewrite it'
sebenza-cli inbox convert <draft-id> ~/code/acme:fix-scorer:'rewrite it' --instructions
sebenza-cli inbox convert <draft-id> ~/code/acme:fix-scorer:'rewrite it' \
  --system fix-scorer='only the scoring core' --no-architect
```

### What conversion writes, and what it does not

The draft copy and its origin marker are added to the worktree's
`$GIT_DIR/info/exclude`, not to `.gitignore` — `.gitignore` is tracked, so editing it
would dirty every worktree it touched. Your notes therefore never show up in
`git status` and cannot be committed by accident.

### Warnings

Before a fan-out, Sebenza flags two things and then gets out of the way — both are
advisory, neither blocks:

- **Credential-shaped text** in the draft, its comments, requests and proposals. It is
  about to be copied into a real checkout and sent to whichever model provider the agent
  uses. The scan is narrow on purpose and will miss things; the inbox is not a secrets
  vault.
- **An unsandboxed target.** A draft is likelier than a typed prompt to contain text
  pasted from elsewhere, and an unsandboxed agent acts on it with shell access.
  Install `lxc` (Linux) or Apple `container` (macOS) and set a sandboxed profile to
  avoid this.

The same scan — secrets plus likely PHI (SSN, medical record number, date of birth) —
runs on every comment, request and proposal. It is **warn-only**: a hit is stored
unchanged with a warning badge, never blocked or rewritten. To remove something, redact
it yourself; redaction appends a tombstone, and the text is masked wherever it is shown
and in every later system-agent prompt (comments, requests, proposals and advice can all
be redacted):

```bash
sebenza-cli inbox redact <draft-id> <event-id>
```

### Security note: confirmation is a convention

Worktree agents reach the server with the same control token the dashboard and CLI
use, because every worktree pane holds it to run `sebenza-agentctl`. So the rule that
*a human confirms every resolution* is today a **convention**, not an enforced
boundary: a worktree agent that chose to could call the confirm, priority or comment
routes itself. Such calls are accepted, audited as the operator, and tagged with the
self-declared `X-Sebenza-Caller` marker, which is not authentication. This is an
accepted risk (threat **T-01**); scoped per-worktree tokens are a planned follow-up.

## Software factory

A **solution item** (`+ Solution` in the inbox, or `sebenza-cli inbox new <title> --kind solution`)
takes a brief through design and review before any worktree exists. It opens on three tabs:

- **Coordinator** — chat with a coordinator agent (Claude, Codex or Grok) that proposes
  notes, constraints and acceptance criteria. Nothing changes until you apply a proposal;
  applied notes carry a `coordinator` badge until you edit them.
- **Design** — *Start design* runs a system analyst, then a solutions architect and an
  independent solution reviewer. Those two keep going for at most **3 rounds**, shown as
  "Round n of 3", and stop as soon as they agree. You do not advance each round. When the
  run stops you read the whole design and either **approve** it or **start a new round**
  (another automatic run of at most 3). A fourth round inside one run is refused. If round 3
  ends without agreement, each open problem becomes its own inbox request. You resolve it
  through the coordinator or by editing the design and pressing *Resolve*. Codex is
  auto-accepted for these rounds, so a review does not stop to ask you to allow it. You then
  review each affected project's handover instruction, and **approve** (one worktree, with
  the approved text as `.ai/sebenza/solution-handover.md` and the approved requirements and
  design documents in `.ai/sebenza/solution/`) or **defer** each project. A handover aims for
  400 words and points to those documents; the card shows its length and warns when it is
  longer, but nothing is cut. Any
  later edit voids an approval.
- **Graph** — the item's worktrees, tracks and tasks, as before.

The reviewer must be independent of the designer: a different agent, or the same agent with
a different, explicitly set model that is at least as capable. Lightweight models (Haiku-class)
never review. Claude, Codex and Grok can all review; Grok runs in its own read-only sandbox,
tested with version 1.0.122 on Linux. Set the agents per item on the Design tab, globally in the
`factory:` block of `~/.ai/sebenza.yaml`, or with `sebenza-cli inbox factory set|item`.
Notes, documents and code go to the provider of the agent you pick.

Role agents run headless and read-only, in an empty scratch directory, and only propose;
the daemon validates their JSON replies, redacts secrets and rejects likely PHI. The
coordinator and the system analyst also get a read-only copy of every registered project at
`projects/<slug>/` in that directory, so they can ground requirements in the existing code.
The copy holds tracked and new unignored files, without `.git`, `.env*`, keys, agent config,
`CLAUDE.md` or `AGENTS.md`. It is cached under the role scratch root and rebuilt only when a
project changes. Its code goes to the provider of the agent you pick.

### Operator actions and their known limitation

Every action that runs an agent, edits a document or approves something is **operator-only**.
It needs the operator token, which the dashboard gets from the daemon (same-origin) and
`sebenza-cli login` gets after you confirm its code in the dashboard. The shared control
token that worktree agents hold is refused with `operator_required`. Each gated action posts
an audit comment on the item naming the action, the credential and the hash it approved.

> **Known limitation.** Outside an lxc or Apple sandbox, a worktree agent runs as your user and
> can forge the browser headers the token is issued against, or read the CLI's cached token. So on
> unsandboxed worktrees the operator gates **deter and leave an audit trail; they do not enforce**.
> Run worktrees sandboxed when that matters. Per-worktree agent tokens are a planned follow-up.

### Solution workspaces and the archive

Once a solution's design is approved it appears in the nav rail under **Worktrees**, as a button
with its initials and a badge when its worktree agents are waiting on you. It opens a workspace at
`/inbox/solutions/<id>`, on its **Dashboard**: the solution in the centre with the number of requests
waiting on you, and a panel per worktree, green while its agent works, orange when it needs you, blue
when its planned tasks are done and gray when inactive or closed. A panel opens its worktree; a
connection opens that worktree's handover beside it. The menu also has the Coordinator, Design,
Requests and Graph pages, and every worktree its handovers produced, grouped by project. A live worktree embeds the full terminal view
(tabs, tracks, Open Session) bound to its own project; one still being created, failed, missing or
in a project the daemon cannot read shows why instead, and a drafted handover links to its review.

*Close as complete* (operator-only) first lists what is still outstanding — uncommitted or
unpushed work, open pull requests, waiting requests, handovers without a worktree, a running job —
and never blocks on it. A closed solution leaves the rail, is listed under **Archived solutions**,
and opens read-only: the daemon refuses every change to it (409 `solution_closed`) except reopening,
redaction by the operator and outcomes of work already under way. Its worktrees are not touched and
keep running, but their agents can no longer reach you through it. *Reopen* returns it to its
previous phase. An accepted solution cannot be dropped; close it instead (409 `use_close`). The CLI
has the same: `sebenza-cli inbox solution list [--state active|closed] | show <id> | close <id>
[--note <text>] [--confirm-warnings] | reopen <id>`.

Release limits:

- **Rollback and mixed versions.** Older daemons do not know the close and reopen events: after a
  rollback, closed solutions show as active and accept changes again. Close them again after
  upgrading.
- **Two daemons on one inbox** are unsupported: item locks are per process, so they can race a close.
- **Older tabs and CLIs.** A dashboard tab opened before the upgrade, or a newer CLI against an older
  daemon, gets 404 for the new routes; reload the tab or upgrade the daemon.
- **Archives are kept indefinitely**, with their notes, documents and transcripts in plain files under
  `~/.ai/sebenza/inbox/`. Redaction reaches notes and closure notes, not documents or transcripts.
  Keep that directory on an encrypted disk, and never paste PHI or secrets into a solution.

### Network exposure

The server binds **`127.0.0.1` by default**, so the dashboard is reachable only from the machine
running it. Most routes are unauthenticated — worktree creation, the terminal PTY, and agent control
included — so exposing the port to a network gives anyone who can reach it the same power you have.

To serve other machines deliberately, opt in:

```bash
sebenza-server serve --host 0.0.0.0        # or: SEBENZA_HOST=0.0.0.0 sebenza-cli serve
```

The server logs a warning whenever it binds a non-loopback address.

> **Changed behaviour:** earlier versions always bound `0.0.0.0`. If you reach the dashboard from
> another machine, set `SEBENZA_HOST=0.0.0.0` (or pass `--host`) after upgrading.

## Development

```bash
# Backend: run the server for the current project with logs
cargo run -p sebenza-server --bin sebenza-server -- serve --port 5111

# Frontend: Vite dev server with hot reload (proxies /api + /ws to the backend)
cd frontend && npm run dev        # http://localhost:5112

# Tests
cargo test                        # Rust workspace
cd frontend && npm test           # frontend (vitest)
python3 -m unittest discover -s skills/scripts   # skills plugin (stdlib only)
```

See [`CLAUDE.md`](CLAUDE.md) for AI-assistant / contribution guidance.

## License

[Apache-2.0](LICENSE)
