# Spec: Inbox shows active work only

Refines the approved [design](./design.md); scenarios are in the [test plan](./test-plan.md).

## Overview

The inbox lists closed solutions and dropped items beside active work. The daemon will leave them out unless asked, and one "Show completed" toggle (`--all` in the CLI) brings them back. Stored data does not change.

## Functional Requirements

- **FR-01** `InboxService::list` takes a required scope: Active, Working or All. (AC-19, AC-21, AC-28)
- **FR-02** Unparseable items of closed solutions follow the scope rule, and their rows carry `closedAt`. (AC-28)
- **FR-03** The open-request count and both system-agent lists use Working. (AC-30, AC-31)
- **FR-04** `GET /api/inbox` returns All if `includeCompleted` or `includeDropped` is true, otherwise Active. (AC-19, AC-21)
- **FR-05** `GET /api/inbox/{id}` includes `closedAt` for a closed solution. (AC-25)
- **FR-06** The page has one toggle, "Show completed", off by default; completed rows are dimmed and labelled. (AC-20, AC-22)
- **FR-07** Read-only follows the open item or a refused save, not the list, and clears when the item is reopened. (AC-24, AC-25)
- **FR-08** The page refreshes the list and open item when it becomes visible or is restored. (AC-23, AC-24)
- **FR-09** An empty search says how many completed items match, from a second list call. (AC-26, AC-27)
- **FR-10** `inbox ls` hides completed items; `--all` sends both flags, labels them, and help says so. (AC-29)

## Non-Functional Requirements

- **NFR-01** Stored items, events and the Archived solutions list do not change.
- **NFR-02** A released CLI that sends only `includeDropped` keeps working for one release.
- **NFR-03** The search text is not logged.

## Acceptance Criteria

| ID | Criterion | Verified by |
|---|---|---|
| AC-19 | By default, neither closed solutions nor dropped items are listed. | TS-03, TS-05 |
| AC-20 | One toggle, "Show completed", is off by default; "Show dropped" is gone. | TS-10, TS-19 |
| AC-21 | Toggle on lists completed with active items. | TS-03, TS-05, TS-10 |
| AC-22 | Completed rows are dimmed and labelled "Closed" or "Dropped". | TS-10 |
| AC-23 | Closing or dropping removes the item from the default list without a page reload. | TS-05, TS-11, TS-12, TS-18 |
| AC-24 | Reopening returns a solution to the default list. | TS-05, TS-12, TS-18, TS-20 |
| AC-25 | A closed solution opened by link with the toggle off shows as closed and read-only. | TS-05, TS-13 |
| AC-26 | Search covers completed items only with the toggle on. | TS-07, TS-10 |
| AC-27 | When only hidden completed items match, the list says so and points to "Show completed". | TS-07, TS-14, TS-19 |
| AC-28 | Draft, Promoted and unparseable items are always listed, unless a closed solution. | TS-03 |
| AC-29 | `inbox ls` hides closed and dropped items, `--all` includes both, and help says so. | TS-06, TS-16, TS-17, TS-18 |
| AC-30 | The navigation's open-request count is unchanged. | TS-02 |
| AC-31 | System-agent recovery and digest cover the same items as before. | TS-01 |

## Out of Scope

- A push channel for closures made elsewhere.
- Filtering in the CLI against an older daemon.
