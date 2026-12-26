# Security Architecture — Inbox shows active work only

[Back to the design](./design.md). `T-nnn` are rows of the project's threat register, `.ai/sebenza/SECURITY.md`.

## Narrative

This change filters what is shown; it grants no new read or write. No route is added. Like the other inbox reads,
the list needs no token but has a Host check (T-020, accepted). `closedAt` reveals nothing the list does
not already give. Closed solutions already contribute no open requests and dropped items are already left
out, so the open-request count is unchanged and hides nothing new. Read-only stays with the daemon:
the store refuses writes to a closed solution even when the page believes it is open.

## Diagram

```mermaid
flowchart LR
    subgraph Local["Untrusted: browser pages and local processes"]
        P["Inbox page / CLI"]
    end
    subgraph Daemon["Daemon (localhost)"]
        H["Host check: all /api/inbox routes"]
        R["List, item: reads without a token"]
        W["Writes: token + closed check"]
    end
    subgraph Disk["Items and event logs"]
        S[("Inbox store")]
    end
    P -->|GET| H
    H --> R
    R -->|read only| S
    P -->|write| H
    H --> W
    W -->|refused if closed| S
```

## Decisions

- No route is added, and the search text is not logged.
- The page uses `closedAt` for display only; no write check moves to the page or the CLI.

## Risks

- **R-5** An item whose event log cannot be read is listed as open and looks editable. Saves are still refused, because the store's closed check fails when it cannot read the log. A single corrupted line is skipped, as today; if it was the close event, the item counts as open and accepts saves. This change does not alter that.
- **R-6** A process running as the same user can edit a log to fake closure (T-024); "Show completed" still shows the item.

## Threat Model

| ID | Threat | Category | Asset / boundary | Likelihood | Severity | Control | Residual |
|---|---|---|---|---|---|---|---|
| TH-1 | A local process or DNS-rebinding page reads completed items or `closedAt` | Information disclosure | Item metadata / browser to daemon | Low | Low | Host check; no CORS; both can be derived from the existing list | Accepted: local reads need no token (T-020) |
| TH-2 | The page wrongly treats a closed solution as open and a change is saved | Tampering | Closed solution / page to daemon | Low | Medium | The store's closed check; the page refetches `closedAt` when visible and treats a refused save as closed | Mitigated; direct file edits are not covered (T-024) |
| TH-3 | The filter hides an item that still needs the operator | Denial of service | Inbox list / daemon | Low | Medium | Only closed or dropped items are hidden; items that are unparseable or have an unreadable log stay listed unless known to be closed; the count's scope is unchanged | Mitigated; requests on dropped items stay uncounted, as today |
| TH-4 | An agent running as the same user forges a closed event so an item leaves the default list | Tampering | Event log / same-user files | Low | Medium | Close needs the operator token; hidden rows stay visible and labelled under "Show completed" | Open under T-024 |

## Compliance

No new data, storage, retention or classification, so no new HIPAA obligation. Close, drop and reopen
are recorded as before.
