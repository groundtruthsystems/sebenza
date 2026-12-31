# Technology Stack

## Backend — Rust

Rust 1.89+ (2024 edition), Cargo workspace, four crates:

| Crate | Path | Role |
|---|---|---|
| `common` | `crates/common` | Shared library. **Ports-and-adapters**: `domain/` (config, model, events, policies), `adapters/` (git, tmux, fs, docker, `claude_cli`, `codex_session_log`, `agent_runtime`, hooks, registries), `services/` (orchestration logic). |
| `sebenza-server` | `crates/sebenza-server` | axum 0.8 HTTP/WebSocket daemon. Default `127.0.0.1:5111` — loopback by default because most routes are unauthenticated; `--host` / `$SEBENZA_HOST` opts into other interfaces. Binary `sebenza-server`. |
| `sebenza-cli` | `crates/sebenza-cli` | clap 4 all-HTTP client. Binary `sebenza-cli`. |
| `libxml2-sys` | `crates/libxml2-sys` | Static FFI bindings to the vendored libxml2 (XML Schema validation for diagram notes). |

**Key crates.** tokio (full), axum (ws), tower-http, `rust-embed` (embeds the SPA into the server
binary), reqwest (rustls), `portable-pty`, serde / serde_json / serde_yaml, indexmap
(order-preserving YAML), chrono, anyhow + thiserror, tracing + tracing-subscriber.

**Identifiers.** UUIDv4 and ULID are generated in `common::util::id` from `/dev/urandom`
(same posture as `random_uuid` — no `uuid` / `ulid` crate). Inbox draft ids are ULIDs
so directory listing is time-sortable. Dated 2026-09-21 for the inbox store.

## Frontend

React 19, Zustand 5, Vite 6, Tailwind 4, TypeScript 5.

`@xterm/xterm` (+ fit, web-links addons) for terminals, `mermaid` for diagrams, `marked` for
markdown, `diff2html` for diffs.

**BPMN diagram notes (2026-12-11, track `bpmn_diagram_notes_20261210`).** `bpmn-js` 18.33.1
and `bpmn-auto-layout` 1.3.0, pinned exactly (no `^` or `~`), draw and edit `diagram` notes.
Both load only through `import()` chunks (viewer and editor), so they stay out of the core
bundle. The bpmn.io watermark is never hidden or restyled. Workflow engines and simulators are
out of scope: `manifestStatic.test.ts` allow-lists the BPMN packages in `package-lock.json` and
refuses any engine package. CI runs `cargo audit` and fails on any RustSec vulnerability.

## Contract

`ts-rest` + Zod 3, shared contract in `frontend/src/lib/api-contract` — the typed seam between
frontend and backend. **Any new backend route must be added to the contract**, with a matching
wrapper in `frontend/src/lib/api.ts`.

## Testing

- Rust: `cargo test` — inline `#[cfg(test)] mod tests` colocated in the module under test.
- Frontend: `npm test` (vitest) + Testing Library — `*.test.ts` / `*.test.tsx` colocated.

**Vendored libxml2 (2026-12-11, track `bpmn_diagram_notes_20261210`).** A fourth crate,
`libxml2-sys` (`crates/libxml2-sys`), builds libxml2 2.15.4 from `vendor/libxml2` with the
`cmake` crate and links it statically. zlib, iconv, lzma, ICU, HTTP, catalogs, XInclude, HTML
and modules are off. It exists because no mature pure-Rust XML Schema validator exists, and
the `libxml` crate links only a system libxml2 and does not expose `XML_PARSE_NONET`. Parsing
must use `HARDENED_PARSE_OPTIONS`; a system libxml2 is never linked. Building it needs a C
compiler and `cmake`, which CI already installs for `aws-lc-sys`. The CI job `libxml2-link`
checks the static link on all three release targets. See `vendor/libxml2/VENDORED.md`.

**Diagram validation (2026-12-11, track `bpmn_diagram_notes_20261210`).** `common` depends on
`libxml2-sys` and on `roxmltree` 0.21 (pure Rust, read-only XML tree). `common::bpmn` uses
`roxmltree` for the hardened pre-pass (DOCTYPE, entity and XInclude refusal, depth and element
caps) and the plane-DI rules, then libxml2 for XSD validation against the OMG BPMN 2.0 schemas
vendored in `crates/common/resources/bpmn/` (sources and SHA-256s in its `README.md`).

**Rust minimum (2026-12-23, track `uml_diagram_library_20261222`).** Raised from 1.85 to 1.89 and
declared as `rust-version`. `std::fs::File::lock` was already used by `tracks_projection.rs`, so
the old figure was out of date; the diagram library's cross-process lock uses it too.

**Shared diagrams (2026-12-23, track `shared_diagram_space_20261223`).** No new crates or
packages. `common::adapters::json_dir_store` holds the one-JSON-file-per-entry storage (lock,
bounded reads, atomic writes) that the component library and the shared diagrams both use.

**Google Cloud Storage client (2026-12-28, track `remote_diagram_storage_20261228`).** Only
`sebenza-server` depends on Google's `google-cloud-storage` 1.6, for the opt-in remote diagram
space. Its companion crates `google-cloud-gax` (retry policies and errors), `google-cloud-auth`
(Application Default Credentials) and `google-cloud-wkt` (field masks) are direct dependencies because
the storage crate does not re-export those types; all three were already in its tree. It was chosen
because every read and write takes generation and metageneration preconditions and retries can be
turned off per request, which the lock design depends on. All four are pinned exactly: 1.6.0 does not
compile with newer companion crates, and `gcs_store.rs` tests the single-send behaviour of exactly
these versions. An upgrade moves all four together. It adds 68 crates to the lockfile.
`common` keeps a synchronous port, so it and `sebenza-cli` stay free of the client.

## External dependencies

- **Required:** `git`, `tmux`.
- **Optional:** `gh` (PR/CI monitoring), `lxc` / `lxc-create` (Linux sandboxed worktree runtime) or Apple `container` (macOS 26 Apple Silicon), and the
  built-in agent CLIs below.

### Built-in agent CLIs and minimum supported versions

| Agent | Minimum verified | Notes |
|---|---|---|
| `claude` | — | Session logs under `~/.claude/projects/<encoded-cwd>/` |
| `grok` | **1.0.5**; **1.0.122** for the read-only sandbox reviewers use | xAI "Grok Build" (`curl -fsSL https://x.ai/cli/install.sh \| bash`). Installs to `~/.grok/bin`, which is **not** on a default `PATH`. History from `~/.grok/sessions/<url-encoded-cwd>/<id>/updates.jsonl`. Needs `GROK_CLAUDE_HOOKS_ENABLED=0` and folder trust — see below |
| `codex` | — | Needs `--enable hooks`; assigns its own session id |
| `opencode` | **2.7.0**; older versions are refused | Installs to `~/.opencode/bin`, which is **not** on a default `PATH`. Status, history, chat, interrupt and fork go through OpenCode's local service (see "Gate V0"); history is `opencode session export <id>`. Session store is SQLite; Sebenza never reads it directly |

**Inbox system agent (dated 2026-10-01).** The per-item inbox system agent reuses the
installed `claude` CLI headlessly — `claude -p --output-format stream-json`, resumed per item
with `--resume`, `--permission-mode plan`, `--allowedTools Read,Grep,Glob` — in an empty
per-item scratch directory with an allowlisted environment. Only `claude` is supported in that
role. It is off unless `~/.ai/sebenza.yaml` has a `systemAgent:` block. No new crates; tests run
a shell stub (`crates/sebenza-server/src/services/system_agent/testdata/stub-agent.sh`), never
the real CLI.

**Inbox notes and item graph (dated 2026-11-06).** Multiple notes live in the single draft file
as `<!-- sebenza:note id= type= title= -->` markers (draft schema v3); note and list hashes use
the existing SHA-1 helper for concurrency only, because no new crates were added. The item graph
is built on demand from each converted worktree's `tracks.json` / `plan.json` (no new store),
confined to daemon-registered worktrees, and rendered client-side as Mermaid (`strict` +
DOMPurify). Cross-repo shapes are pinned by golden fixtures in `crates/common/testdata/contracts/`.

**Software factory (dated 2026-11-12).** Role agents (coordinator, analyst, architect,
reviewers) run headless and read-only through one role runner on `claude`, `codex` or `grok`.
Each runs in an empty scratch directory (the coordinator's and analyst's hold hard-linked,
read-only snapshots of the registered projects at `projects/<slug>/`, cached by HEAD and status)
or a read-only review snapshot, returns a validated JSON
envelope, and is gated by a per-CLI conformance table. All three are verified; `grok` since
2026-12-31, on 1.0.122 and Linux, where its `--sandbox read-only` makes the kernel refuse writes
outside its own and the temp folders (`conformance_grok_is_read_only`). Approvals bind SHA-256 hashes, which added the `sha2` crate (the SHA-1 helper is still
used for concurrency hashes only). Solution state is an event-sourced fold over the item's event
log, and operator routes need an in-memory operator token rather than the control token. The
Claude Code skills plugin lives in `skills/` (Python stdlib scripts, tested with `unittest`),
published through `.claude-plugin/marketplace.json`.

**Request lifecycle and handover chat (dated 2026-11-15).** No new crates. Request
dismiss/archive/notice state are new kinds in the item's append-only `events.jsonl`, written
with one `write` plus `sync_data` under the per-log lock; a dispatcher task delivers dismissal
notices with backoff (`notify:` block). Handover chat reuses the installed `claude` headlessly
with zero tools: `--tools ""` (claude ≥ 2.1, verified on 2.1.325), every built-in in
`--disallowedTools`, `--strict-mcp-config` with no MCP config, `--settings
{"disableAllHooks":true}`, `--permission-mode dontAsk`, the system-agent env allowlist, an
empty scratch cwd and a timeout. A capability probe (init `tools: []`, no `tool_use`) is the
only thing that enables chat; it re-runs when `claude --version` changes. `chat:` holds only
limits; there is no `enabled` key.

**Standards review at track completion (dated 2026-11-19).** No new crates or npm packages.
Track completion is a `track-completed` event in a per-project append-only review log under
`~/.ai/sebenza/reviews/` (one `write` plus `sync_data` under a per-log lock; a torn final line
is discarded on open), and `tracks.json` is a projection of it written under a file lock with
a content-hash CAS. Standards are read from git objects at the merge-base, never the working
tree; git children run with timeouts and no daemon lock is held across a git call. Method
length is measured by in-tree scanners for Rust, TS/JS and Python, and other languages fall
back to the independent second run. The review agent's egress goes through the daemon's
allowlisting proxy, and only CLIs marked in `conformance::REVIEW_EGRESS` are dispatched;
enabling another needs the manual checklist in `review-egress-checklist.md`.

`sebenza-cli init` reports each tool's detected version, so a session-format or hook change
that breaks history can be diagnosed against the version actually installed rather than
guessed at. opencode moves fast — 1.18.7 → 1.18.9 was observed within a day — so the
adapter tolerates unknown fields and degrades rather than failing.

### Verified grok integration constraints

Established by direct observation against Grok Build 1.0.5. grok's surface is close enough
to Claude Code's that the differences are easy to assume away, and each of these was found
by testing rather than reading:

- **grok reads Sebenza's *Claude* hooks by default.** `[compat.claude] hooks` is on, and it
  scans `<worktree>/.claude/settings.json` **and `settings.local.json`** — exactly where
  Sebenza writes its claude hooks. Confirmed with `grok inspect`, which listed all five as
  `project [claude]`. Every grok pane command therefore sets
  **`GROK_CLAUDE_HOOKS_ENABLED=0`**; with it, those five report `[disabled]` and the
  Harness Compatibility table reads `claude → hooks OFF (env)`, while all seven of
  Sebenza's own `.grok/hooks/sebenza.json` hooks stay active.
- **Hook payloads are camelCase, and the tool output field is `toolResult`.** grok sends
  `sessionId`/`toolName`/`toolInput`/`toolResult` where Claude sends
  `session_id`/`tool_name`/`tool_input`/`tool_response`. Untranslated, `maybe_send_pr_opened`
  never fires and nothing reports an error — hence the `grok-*` agentctl subcommands
  normalise first.
- **The chat stream is the exception: it *is* snake_case.** `streaming-messages-json` lines
  carry `session_id`, matching the Messages wire format, so `parse_claude_stream_line`
  handles grok unchanged. Pinned by a committed fixture of a real captured run.
- **Project hooks are silently skipped in an untrusted folder.** With trust revoked
  `grok inspect` reports `Hooks (0)` and no diagnostic, so status reporting simply stops.
  **Trust resolves through the git common dir**: trusting the main repo also trusts every
  `git worktree` of it, even one living outside that directory. Sebenza does not pass
  `--trust` (that would let an unvetted repo run its own `.grok/hooks/` and load
  `.grok/plugins/`); it warns instead.
- **An extra observe-only `Stop` fires at session end**, so genuine turn ends must be
  filtered on `reason == "end_turn"` — while still admitting the `StopCancelled` reasons.
- **`StopCancelled` has no Claude/Codex analogue and is required.** It fires *instead of*
  `Stop` on an interrupt, a declined permission, `--max-turns`, or a no-progress bail-out;
  without it an interrupted worktree shows "running" forever.
- **Subagent events carry `subagentType`.** A background subagent outlives the parent turn,
  so unfiltered its events hold the worktree at "running" after the main agent went idle.
- **`Notification` must match `permission_prompt`, not `idle_prompt`.** grok fires
  `idle_prompt` on *any* turn end, including interrupted and errored ones.
- **Hooks default to a 5-second timeout**, short enough to cut off the control POST, so
  every generated hook sets `timeout` explicitly.
- **`grok -p` takes the prompt as the flag's value, not on stdin** (unlike `claude -p`).
- **`--rules` appends to the system prompt; `--system-prompt-override` replaces it** and
  would strip grok's own tool instructions.
- **`updates.jsonl` is the history source, not `chat_history.jsonl`.** Only the former has
  per-message timestamps and a `params.sessionId` on every line to verify the transcript
  with. `turn_completed` arrives with method `_x.ai/session/update`, so the method must not
  be filtered on; each `*_chunk` is a whole message, not a fragment; and `tool_call_update`
  has an enrichment flavour and a `status`-bearing result flavour, only the latter of which
  is a message.
- **`grok sessions list` has no `--json`**, so it cannot be used for correlation. Sebenza
  pins the id with `-s` at launch instead and cross-checks the `SessionStart` hook.
- **Do not use `-w/--worktree`** — that is grok's own worktree feature and would fight
  Sebenza for control of the checkout.

### Verified opencode integration constraints

Established by direct observation on 1.18.7/1.18.9, which Sebenza no longer supports; "Gate V0"
below is the current record for 2.7.0 and wins where they differ. Each one
contradicted a reasonable assumption, so they are recorded here rather than left to be
rediscovered:

- **`project_id` is per-REPOSITORY, not per-worktree.** Every worktree of a repo shares one
  opencode project; `project.worktree` records only the first-seen directory. Correlate on
  `session.directory` (via `export` → `info.directory`), **never** on `project_id`.
- **`opencode session list` is project-scoped and has no directory column**, so it cannot
  identify which session belongs to a worktree. Sebenza instead records the id the agent
  reports at creation (`session.created` → `conversation_started`).
- **Never pass `--sanitize` when reading history.** It redacts message text, tool input,
  tool output *and* metadata, yielding `[redacted:…]` placeholders. It is a
  transcript-*sharing* feature.
- **`permission.ask` does not fire** (1.18.9). Only the observational `permission.asked` /
  `permission.replied` events arrive, on the generic `event` hook. See `TODO.md`.
- **`tool.execute.before` fires *before* the permission decision**, so it means "a tool was
  proposed", not "a tool is running".
- **No system-prompt flag.** A per-launch system prompt cannot be passed to an interactive
  session and is dropped.
- **goose's `message_count` header is only safe as a zero-vs-nonzero check** — 19 of 99 real
  sessions under-count. Exact matching misclassifies ~1 in 5 as broken.

### Gate V0 results (2026-12-30, track `code_agent_support_20261230`)

Observed on Linux with tmux 3.6, in throwaway repositories, with existing logins and no bypass or
trust flag. macOS was not tested. Scrubbed fixtures are in `crates/common/src/adapters/testdata/v0/`.

**OpenCode 2.7.0**, on xAI `grok-4.5` (`opencode run --format json -m xai/grok-4.5 [--session <id>]`,
message on stdin). The operator installed 2.7.0 during V0. On 1.18.18 only one run was made; it
failed on an expired login with one `error` line and exit code 1. About 25 model calls were used, all
on Grok; no other provider was tried.

| Probe | Result |
|---|---|
| Message starting with `--` on stdin | Pass: taken as text |
| Success, tool | Pass: `step_start`, `text`, `tool_use`, `step_finish`; exit 0. A tool part has `id`, not `callID` |
| Denied permission (`"permission":{"bash":"ask"}`) | Pass: the run rejects it itself, even with a terminal open on the session; tool state `error`; exit 0 |
| Error | Pass: `error` line with `error.type` and `error.message`; exit 1 |
| Shell command with no permission configured | Runs without asking; this is OpenCode's default |
| Terminal and `run` on one session | Pass: both use one background service; the open terminal showed the chat turn live, with nothing lost or duplicated |
| Three messages at once from both | Pass: queued into one turn; two were answered together, and the first was superseded before its reply |
| SIGINT to the `run` client | Pass: exit 130, tool stopped, turn marked interrupted |
| SIGKILL to the `run` client | The turn continues in the service and completes |
| `session.interrupt` through the API | Pass: tool stopped, client exits 1 with an `aborted` error, session idle |
| Session id chosen by the caller | Pass for ids starting `ses_`; a UUID is refused |
| `session.create` with a chosen id, then terminal, then chat | Pass: the terminal follows from the first message. Without the create, a terminal on its home screen does not |
| `session.fork` through the API | Pass: new id, earlier messages kept, opens in a terminal |
| `/api/event` stream | Pass: `session.execution.started`, `.succeeded` and `.interrupted`, `permission.asked` and `.replied`, `session.created`, tool and text events, all with session ids |
| `session.execution.failed` event | In the API description, never observed |
| `/api/session/active` | Lists running sessions; a session waiting for permission is still listed as running; empty when idle |
| Rejecting a permission prompt in the terminal | The turn ends as `.interrupted`, not `.succeeded` |
| Terminal with `--session <id> --prompt <text>` on a created session | Pass: the prompt runs in that session |
| Switching session inside the terminal | No event: the service cannot tell which session a terminal shows |
| Plugin in the format Sebenza generates | **Fail:** "Plugin must export a default definition"; the current status plugin does not load |
| Interrupt with two turns running | Pass, for two repositories and for two worktrees of one repository (which share a `projectID`): only the named session stopped, the other finished |
| Interrupt on an idle session | Returns `interrupted: false`, no error |
| Service not running (isolated copy, own port) | `opencode service start`, `opencode api` and `opencode session export` each start it |
| Password after a stop, start or restart | Unchanged in this test; read it each time anyway |
| Where the service runs | In the process group tree (cgroup) of the program that started it, with its own session |
| Service killed with SIGKILL, terminal open | The terminal started a new service within 6 s on the same port; the session was kept. `service.json` still named the dead process until then |
| `opencode service restart`, terminal open | New process; the terminal stayed up |
| Service port held by another process | The service does not start; the error names the process and `opencode service set port` |
| Environment of shell commands | Comes from the client: a variable set for `run`, or for the terminal, reached that client's commands |
| Restart handoff, two writers | Not run: the shared service made them unnecessary |
| Terminal model | The terminal has no `-m` flag in 2.7; it used the last model chosen, `grok-4.7` |

The service listens on `127.0.0.1`; its port is configurable, so read it each time. API calls without its password get 401. The
address and password are in `~/.local/state/opencode/service.json` (mode 600). The file also holds the process
id and the running version (`2.7.0`). `opencode export`,
the terminal's `--fork` flag and `OPENCODE_TUI_CONFIG` no longer exist; `opencode session export`
replaces the first. Command output is kept in `~/.local/share/opencode/shell/`. Not tested:
subagent sessions, whether titles use another model, an upgrade while a session is open, and what
happens to a turn that is running when the service dies.

**agy 1.6.7** (Antigravity CLI), minimum verified version, on `gemini-helium-low`.

| Probe | Result |
|---|---|
| Resume (`--conversation <id>`), stdin prompt, stream | Pass: `init`, `step_update`, `result`; text arrives in pieces |
| Bad model | Pass: `result` with status `ERROR`; exit 1 |
| SIGINT, SIGTERM | Pass: exit 1 in about 0.3 s, `finished_reason: interrupted`, tool stopped. **No `Stop` hook fired** |
| Hooks at start and end | Pass, headless and in the terminal: `PreInvocation`, then `Stop` with `fullyIdle: true` |
| Hooks in an untrusted folder | Headless runs executed the repository's hooks with no trust prompt |
| Terminal trust prompt | Shown before anything runs; "Yes" adds the exact folder to `trustedWorkspaces` in `~/.gemini/antigravity-cli/settings.json` |
| Command approval, headless | **Fail:** commands ran without approval; one wrote outside the repository |
| Command approval, terminal | **Fail:** a command ran without approval; the status line shows `auto` |
| Terminal with `--mode accept-edits`: commands | Pass: a command inside the repository and one aimed outside it each asked first; both were denied and nothing ran |
| Terminal with `--mode accept-edits`: edit outside the repository | **Fail:** agy changed a file in a separate folder without asking |
| Ctrl+C in the terminal, subagents | Not tested; the failure above already decided the outcome |

**agy is therefore not a built-in agent.** `init` still detects it. Each trust prompt accepted during
V0 left an entry for its throwaway folder in `trustedWorkspaces`; no supported removal was found.

agy's changelog calls `auto` "the actual default mode". The operator's settings hold only an allow
list, which did not cover the commands, and no approval mode, so agy's default is the cause.

agy updates itself in the background: running 1.5.27 replaced it with 1.6.7 during V0. Setting
`AGY_CLI_DISABLE_AUTO_UPDATE` to exactly `true` stops this; 1.5.27 ignored the value `1`.

`goose` is detected by `init` but is **not** a built-in agent; it remains usable as a custom
(terminal-only) agent. See `TODO.md`.

## Build order constraint

Build the frontend **before** the backend:

```bash
cd frontend && npm install && npm run build && cd ..
cargo build --release
```

A release build bakes `frontend/dist` into `sebenza-server`. Rebuild the backend after changing the
frontend to re-embed it.

## Known gap

There is no `code_styleguides/rust.md`, despite Rust being the bulk of the codebase. The available
style-guide assets did not include one, and it was deliberately not fabricated. Author it explicitly
when convenient — the conventions to capture are visible in the code: module-level `//!` doc
comments, the domain/adapters/services layering, colocated tests, and the `thiserror` (library
errors) vs `anyhow` (application errors) split.
