# Spec — Inbox-style Requests page

Layout-only change to the solution workspace, planned without an architect stage. No API, data or CLI change.

## Functional Requirements

- FR-01: `/inbox/solutions/<id>?page=requests` shows a list column (tabs, filters, one row per request) and a reading pane to its right. The `/inbox` sidebar keeps its cards.
- FR-02: Clicking a row opens that request in the pane with every existing action. Nothing is selected on arrival.
- FR-03: The selection is `&request=<id>`, so reload, links and Back work. An unknown id shows not found.
- FR-04: Closing full screen returns to the selected request, also after a reload.
- FR-05: An open request stays open, with its new status, when it leaves the current filter.
- FR-06: Unsent text survives switching request or filter.
- FR-07: A closed solution's requests open for reading; decisions are disabled.
- FR-08: Finished triage refreshes the page through the item's job stream; a lost stream is stated. A closed solution opens no stream.
- FR-09: Below 768px the list and the pane replace each other, with "Back to list".
