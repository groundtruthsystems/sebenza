# Data Architecture: built-in code agent support

[Back to design](./design.md)

## Narrative

OpenCode's service owns the transcripts. Sebenza stores only the id that points at one.

The id lives in the tab's existing `sessionId` field in `meta.json`, in the worktree's private git directory. There is no new file and no new field.

- **New worktree or tab:** Sebenza chooses an id starting `ses_`, creates the session with it, and only then saves it. It never adopts.
- **Fork:** the service issues the new id. The source tab is not changed.
- **Tab from an older Sebenza:** its id may be an invented UUID. An id counts only if it starts with `ses_`, the service knows it, and its directory is this worktree. Otherwise, on reopening, the root tab adopts the newest session of that directory; other tabs get a new one. Adoption skips subagent sessions, sessions saved on another tab, and any older than the worktree.
- **Failure:** if the service or version check fails, the tab and its id are kept. Nothing is adopted or replaced.
- **Archive and restore** leave `meta.json` alone, so ids survive.

Status and running turns stay in memory, because the service can always be asked again.

`meta.json` is written today in place, without a lock. Saving ids adds writes, so it moves to the write-then-rename pattern already used in the same file, with a unique temporary name.

No patient data is involved by design, but transcripts may hold source code, personal data or secrets.

## Diagram

```mermaid
flowchart LR
  SVC["OpenCode service: owns sessions and transcripts"]
  META[("meta.json: tab sessionId")]
  MEM["Status and running turn (memory)"]
  PW["service.json: address and password (OpenCode's file)"]
  UI["Dashboard"]
  SVC -->|"id, after create or fork"| META
  META -->|"which session"| UI
  SVC -->|events| MEM
  MEM --> UI
  SVC -->|"export, not stored"| UI
  PW -->|"read into memory only"| MEM
```

## Decisions

1. The tab's `sessionId` is the only source of truth for which session chat, fork, history and status use. OpenCode's `pinnable_session_id` flag (Sebenza invents the id at launch) becomes false, which stops the invented UUIDs.
2. An id is saved only after the service confirms the session exists, so no tab points at nothing.
3. `write_worktree_meta` reuses the temp-and-rename in `fs.rs`, because a half-written file loses every tab.
4. No bulk migration: old ids are checked when a tab is next opened.

## Risks

1. Adopting the newest session for an old root tab may pick one the user did not expect; `--continue` has the same behaviour today.
2. A launch path outside the per-worktree guard (`BusyGuard`) could save a different id from the one its terminal opened. Every path that resolves a session must hold the guard from resolving until the terminal is launched.
3. Fixtures could carry secrets; they are scrubbed, scanned and reviewed by hand.

## Classification

No item is expected to hold patient data (PHI).

| Item | Store | Owner | Class | Retention |
|---|---|---|---|---|
| Tab session id | `meta.json` | Sebenza | Internal | Until the tab or worktree is removed |
| Service address and password | OpenCode's `service.json`; Sebenza memory | OpenCode | Secret | Until reconnect or exit; never written |
| Status, running turn | Memory | Sebenza | Internal | Until restart |
| Transcripts | OpenCode's store | OpenCode and user | Confidential | OpenCode's policy; Sebenza never deletes them |
| Chat message, stream, export | Memory | User and OpenCode | Confidential | Lifetime of the request; never logged |
| CLI fixtures | Repository | Sebenza | Public after scrubbing | With the code |
