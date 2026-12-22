# Data Architecture — Solution workspaces

Part of [design.md](./design.md).

## Narrative

No new store and no migration. A solution stays one inbox item; the workspace is a read model the daemon derives on request.

Ownership:

- **Lifecycle:** the item's `events.jsonl`. Closure adds `SolutionClosed` and `SolutionReopened`; the latest wins. `DraftStatus` and `SolutionPhase` do not change, so reopen needs no restore logic.
- **Membership:** `conversions[]` in the item's frontmatter (`projectPath`, `branch`, `worktreePath`, `outcome`). Handovers without a `created` conversion appear as pending.
- **Live worktree state and archive flag:** each project. Closure never reads or changes them.
- **Project prefix:** resolved from the registry at read time, never persisted.

`SolutionSummary` and the graph's worktree nodes are projections, never written.

`conversions[]` already survives worktree removal and project unregistration, so archived items read membership from it too; `SolutionClosed` records only time, credential class and an optional note. The archive keeps the Sebenza record (documents, notes, requests, transcripts, handovers), not terminal scrollback, agent session logs or code.

Older binaries skip unknown event lines and would show a closed solution as active.

## Diagram

```mermaid
flowchart LR
  subgraph item["Inbox item - Sebenza owns, ~/.ai/sebenza/inbox"]
    md["id.md<br/>title, notes, conversions[]"]
    ev["events.jsonl<br/>phase, handovers, requests<br/>+ SolutionClosed / Reopened (new)"]
    docs["solution docs and transcripts"]
  end
  subgraph proj["Each project - owns its worktrees"]
    wt["live worktree + inbox-origin.json"]
    arch["WorktreeArchiveState"]
  end
  reg["Project registry"]
  fold["Daemon projections, not stored<br/>SolutionSummary, graph worktree nodes"]
  md -- membership --> fold
  ev -- phase, closure --> fold
  reg -- path to prefix --> fold
  wt -- state, verify origin --> fold
  fold --> ui["Rail and workspace"]
  docs --> ui
  ui -- close / reopen --> ev
```

## Decisions

| Decision | Detail |
|---|---|
| Closure event | Closure is event-sourced: timestamp, `CredentialClass` and optional note; no snapshot, frontmatter flag or new store. `SolutionClosed` joins the redactable kinds in `redact()` and `apply_redactions`, and `closure` exposes its `event_id`; notes from earlier cycles are redactable through their event ids in the item's activity log. |
| Freeze | The freeze lives in `InboxStore`: every append entry point (`append_event`, `_once`, `_once_durable`, `_checked`) runs one shared closed check under the log lock, and item-locked document/frontmatter writes check too; lock order item, then log, and close appends holding both. Chat and coordinator files sit outside the store and are covered by the service refusal. Default-deny; allowed while closed: reopen, system outcome records (job finished and its transcript entry, delivery outcome of work already under way, conversion back-link and status, project-review round records), operator-only redaction, operator-confirmed delete. New chat and coordinator turns are refused at the service; an answer already in flight is recorded. |
| Close vs conversion | Close and an in-flight handover conversion are mutually exclusive through the existing `SolutionJobStore` slot (409 `busy`), so a conversion outcome that has already happened is always recorded. |
| Membership | Membership comes from `created` conversions plus non-rejected handovers, deduplicated by (project, branch) with `created` winning; `SolutionSummary.projects` are project names (basename if unregistered). The workspace projection does this, not the existing graph. |
| Retention | Unparseable items stay in the inbox list's existing degraded view, not the solution lists. Retention is indefinite until explicit operator deletion. |

## Risks

- Delete and orphan sweep miss `<id>.chat.<slug>.jsonl` handover chats: fixed in the prerequisite security track.
- A branch removed and re-created by hand, with no origin file, would show as the solution's worktree.
- Indefinite archives keep any pasted PHI or secrets, including superseded note versions in `events.jsonl`; redaction does not reach documents or transcripts.
- `closed_by` names a credential class, not a person, and files are editable on disk: not attributable or tamper-evident for regulated audit.
- The item and log locks are per process: two daemons sharing one inbox can race a close (accepted, as the mixed-version limit).

## Classification

| Data element | Class | Notes |
|---|---|---|
| Notes (incl. superseded versions in `events.jsonl`), requirements, design and handover documents | Confidential; may contain PHI/PII | Free text; none required by the feature; now kept for the archive's lifetime. |
| Coordinator and handover chat transcripts, request and comment bodies | Confidential; may contain PHI/PII or secrets | Chat files outside current delete coverage. |
| Closure note (new) | Confidential; may contain PHI/PII | Free text; scanned before append; redactable. |
| `closed_at`, credential class (new) | Internal audit | Not a personal identity. |
| Conversions (project path, branch) | Internal | Paths can reveal a username; names a customer. |
| Conversion prompts | Confidential; may contain PHI/PII or secrets | Free text in frontmatter. |
| Embedded terminal stream | Confidential | Shown live, never persisted by this feature. |
| `SolutionSummary` (title, phase, counts) | Internal | Title is free text and could carry PII. |
| Solution job records and logs (`<id>/jobs/`) | Confidential; may contain PHI/PII | Kept with the archive. |
