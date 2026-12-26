# Application Architecture — Inbox shows active work only

[Back to the design](./design.md)

## Narrative

The daemon alone decides which items a list holds. `InboxService::list` takes a required scope:
**Active** leaves out closed solutions and dropped items, **Working** leaves out dropped items only
(today's default), and **All** leaves out nothing. Every caller names its scope; the open-request
count and both system-agent calls use Working. An unparseable item follows the same rule: its closure
comes from the event log, so the list now reads that log and sends `closedAt` for it too.

When the toggle is off and a search returns nothing, the page asks for the same list with completed
items included; its length is the number of hidden matches. It decides
read-only from the open item (`closedAt`, or any kind of save refused as closed), never from the list.

Drop happens on the inbox page, which already refreshes. Close and reopen happen on the solution
workspace page; its links to the inbox are full page loads, so the list is fetched again. For a second
tab, or a browser Back that restores the old page, the inbox runs its existing refresh
(`onActivityChanged`, which already fetches the open item and will now also copy its `closedAt`) when
the page becomes visible or is restored. If the item is open again after a refused save, the page
becomes editable and saves the typed text by itself. If the body changed on disk meanwhile, the
existing conflict view asks the operator which version to keep. No push channel is added.

## Interfaces

| Contract | Change |
|---|---|
| `ListQuery { search, scope }` | `scope: Active \| Working \| All` replaces `include_dropped`; no default |
| `GET /api/inbox?search=&includeCompleted=&includeDropped=` | All if either flag is true, otherwise Active. `includeDropped` is a separate optional field kept for one release |
| `GET /api/inbox/{id}` | Adds optional `closedAt`, read from the event log; omitted if open or unreadable |
| `sebenza-cli inbox ls [--all]` | `--all` sends both flags; completed rows are labelled Closed or Dropped |
| New CLI, older daemon | `--all` still includes dropped. Without it, closed items still show, labelled |
| Older CLI, new daemon | `includeDropped=true` gives All; `false` gives Active |

| Empty list | Text |
|---|---|
| Search, hidden matches only | No active matches. N completed items match: turn on "Show completed". |
| Search, no matches | No matches. |
| Search, second list call failed | No active matches. |
| No search, toggle off | No active items. |
| No search, toggle on | No items yet. |
| CLI with `--all` (unchanged) | No drafts. Create one with: sebenza-cli inbox new '<title>' |
| CLI without `--all` | No active items. Use --all to include completed ones. |

## Diagram

```mermaid
sequenceDiagram
    participant P as Inbox page
    participant R as Inbox routes
    participant S as InboxService
    Note over P: toggle off, operator searches
    P->>R: GET /api/inbox?search=x
    R->>S: list(x, Active)
    S-->>P: drafts = []
    P->>R: GET /api/inbox?search=x&includeCompleted=true
    R->>S: list(x, All)
    S-->>P: 2 drafts
    Note over P: used only if search and toggle are unchanged
    P->>P: say 2 completed items match
    Note over P: later, the page becomes visible again
    P->>R: GET /api/inbox and GET /api/inbox/{id}
    R-->>P: fresh list and the open item's closedAt
```

## Decisions

- A required scope replaces the boolean, so a new caller cannot silently pick up the changed default.
- The hidden count reuses the list instead of the approved solution's `completed-matches` route; the operator approved dropping it on 2026-12-25.
- Full-screen mode loads the item itself, so it reads `closedAt` there instead of being told by the list.
- A row is labelled Closed if it has `closedAt`, otherwise Dropped if dropped; both are dimmed. An unparseable row can be known closed, never dropped, because status is inside the file.
- The query parameter stays `search`; the approved design's `q` was written without seeing the code.

## Risks

- **R-1** `closure_e2e_tests.rs` expects a closed row in the default list; that test must ask for completed items.
- **R-2** A slow reply for an old search could overwrite a newer list or hint; replies out of order are ignored.
- **R-3** An older daemon cannot hide closed items from a newer CLI; accepted, with no filtering in the CLI.
- **R-4** An item that leaves the list stays open in the detail pane; this is intended and needs a test.
