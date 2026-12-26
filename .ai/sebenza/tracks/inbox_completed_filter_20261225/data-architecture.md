# Data Architecture — Inbox shows active work only

[Back to the design](./design.md)

Minimal. "Completed" is a filter, not a status. No entity, file, event, retention rule or data classification changes; `closedAt` is still derived from the event log each time it is read.
