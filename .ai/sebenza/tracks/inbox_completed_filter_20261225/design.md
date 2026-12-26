# Design: Inbox shows active work only

Source: the operator-approved solution (`.ai/sebenza/solution/`, a worktree-local copy that is not
committed): requirements FR-13 to FR-19 and the design's "Inbox" section. `AC-nn` below are its
acceptance criteria.

## Overview

The inbox lists finished work beside active work. This change hides **completed** items: closed
solutions and dropped items. Closed is not a stored status; it is read from the item's event log and
sent as `closedAt`, which list rows already carry and a single item now gains. The daemon filters, so the web page and `sebenza-cli` agree. One toggle, "Show
completed", replaces "Show dropped". The open-request count and the system agent keep the items they
use today. Stored items, events and the Archived solutions list do not change.

**Terms.** An inbox item is Draft, Promoted (work was started from it in a project worktree) or Dropped.
A *solution* is an item with its own workspace page, where agents design it with the operator; only a solution can be closed or reopened, whatever its status. An *unparseable*
item is one whose Markdown file cannot be parsed; it is listed as raw text. A *request* is a question
or proposal raised on an item; the navigation shows how many are open.

## Actors

- **Operator** (person): reads and filters the inbox in the browser.
- **CLI user** (person or worktree agent): runs `sebenza-cli inbox ls`.
- **System agent** (system): lists the inbox to find requests it has not yet assessed (*untriaged*) at
  startup, and to build the summary of items it assesses them against (the *digest*).

## Acceptance Criteria

Copied from the approved requirements, which are not committed.

| ID | Criterion |
|---|---|
| AC-19 | By default, neither closed solutions nor dropped items are listed. |
| AC-20 | One toggle, "Show completed", is off by default; "Show dropped" is gone. |
| AC-21 | Toggle on lists completed with active items. |
| AC-22 | Completed rows are dimmed and labelled "Closed" or "Dropped". |
| AC-23 | Closing or dropping removes the item from the default list without a page reload. |
| AC-24 | Reopening returns a solution to the default list. |
| AC-25 | A closed solution opened by link with the toggle off shows as closed and read-only. |
| AC-26 | Search covers completed items only with the toggle on. |
| AC-27 | When only hidden completed items match, the list says so and points to "Show completed". |
| AC-28 | Draft, Promoted and unparseable items are always listed, unless a closed solution. |
| AC-29 | `inbox ls` hides closed and dropped items, `--all` includes both, and help says so. |
| AC-30 | The navigation's open-request count is unchanged. |
| AC-31 | System-agent recovery and digest cover the same items as before. |

## Use Cases

| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Operator | Opens the inbox | 1. Page asks for the default list 2. Daemon leaves out closed solutions and dropped items 3. All other items show, unparseable ones included | AC-19, AC-28 |
| UC-01a | Operator | An item's event log cannot be read | 2'. The item counts as open and is listed | solution design "Inbox" |
| UC-02 | Operator | Turns on "Show completed" | 1. Page asks for all items 2. Completed rows show dimmed, labelled "Closed" or "Dropped" | AC-20, AC-21, AC-22 |
| UC-03 | Operator | Drops an item in the inbox, or closes a solution on its workspace page | 1. Change is saved 2. The inbox fetches its list again by itself 3. The item is gone | AC-23 |
| UC-03a | Operator | Reopens a closed solution | 2'. The item is listed again 3'. If it is still open in the page, it becomes editable and text typed meanwhile is saved | AC-24 |
| UC-04 | Operator | Opens a link to a closed solution, toggle off | 1. Page loads the item 2. The item's own `closedAt` marks it closed 3. It is read-only | AC-25 |
| UC-05 | Operator | Searches | 1. Daemon searches the items the toggle allows 2. Matches show | AC-26 |
| UC-05a | Operator | Only hidden completed items match | 2'. Page asks for the same list with completed items and counts them 3'. It says so and points to "Show completed" | AC-27 |
| UC-06 | CLI user | Runs `inbox ls`, or `inbox ls --all` | 1. Daemon applies the same filter 2. `--all` adds completed items, labelled 3. Help text says so | AC-29 |
| UC-06a | CLI user | Runs an older CLI with `--all` | 1'. `includeDropped=true` is read as "include completed" | solution design "Inbox" |
| UC-07 | System agent | Starts, or triages a request | 1. Lists the same items as before this change: closed included, dropped not 2. Recovery, digest and the open-request count are unchanged | AC-30, AC-31 |

Mermaid has no use-case diagram, so this flowchart approximates one.

```mermaid
flowchart LR
  op([Operator])
  cli([CLI user])
  sys([System agent - system])
  op --> UC01[UC-01 See active items]
  op --> UC02[UC-02 Show completed items]
  op --> UC03[UC-03 Close, drop or reopen]
  op --> UC04[UC-04 Open a closed solution by link]
  op --> UC05[UC-05 Search]
  cli --> UC06[UC-06 List from the CLI]
  sys --> UC07[UC-07 List the same items as before]
```

## Activity

Not produced: the only branch is which items a list includes, shown under Component.

## Class

Not produced: no stored entity changes.

## Component

Scopes: *Active* leaves out closed and dropped items, *Working* only dropped ones, *All* nothing.

```mermaid
flowchart LR
  page["Inbox page"] -->|"GET /api/inbox"| routes["Inbox routes"]
  page -->|"GET /api/inbox/:id, with closedAt"| routes
  cli["sebenza-cli inbox ls"] -->|"GET /api/inbox"| routes
  routes -->|"scope Active or All"| list["InboxService::list"]
  count["Open-request count"] -->|"scope Working"| list
  agent["System agent"] -->|"scope Working"| list
  list --> store[("Items and event logs, unchanged")]
```

## Architecture

| Domain | Document | Scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | Minimal: reason recorded |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | Minimal: reason recorded |
| Security | [security-architecture.md](./security-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | Minimal: reason recorded |

## Impact Analysis

- `common/src/services/inbox_service.rs`: the list takes a scope.
- `sebenza-server/src/inbox_routes.rs`: query fields, `closedAt` on the item.
- `sebenza-server/src/services/system_agent/mod.rs`: both list calls name the Working scope.
- `frontend/src/lib/InboxView.tsx`, `RequestFullscreen.tsx`, `useInboxItem.ts`, `api.ts`, `api-contract/`: toggle, labels, empty-list text, refetch when visible; read-only and full screen use the item's `closedAt`.
- `sebenza-cli/src/inbox.rs`, `http.rs`: `--all`, labels, help and empty-list text.
- `sebenza-server/src/closure_e2e_tests.rs`: expects a closed row in the default list today.
- `README.md`: the inbox list and CLI text.

## Open Questions for Refinement

- None. The operator approved dropping the `completed-matches` route on 2026-12-25.
