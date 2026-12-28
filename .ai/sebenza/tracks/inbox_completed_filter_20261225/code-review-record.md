# Code review record: first attempt (not an accepted review)

The codex reviewer finished this review, but its sandbox blocked the daemon, so no verdict was
submitted and the round failed as a timeout. The original file, `/tmp/verdict.q04Nx2`, was lost when the machine
restarted. This copy was taken from the session that had read it.

- Verdict: changes. Report: "The daemon and CLI implement the specified scopes and compatibility flags. The page still needs to display closure on direct links and keep delayed saves from overriding current filters."

| Finding | Task | Reviewer's text | Fix |
|---|---|---|---|
| F-1 Direct links can hide the closed state | phase-3-task-2 | RequestFullscreen.tsx:110,184-204 uses closedAt only to suppress library updates. A full-screen link shows no Closed indication. InboxView.tsx:1006 also suppresses the notice for a malformed closed item. Show a visible closed/read-only notice in both cases and extend TS-13 beyond the ordinary detail URL to cover them. | dd7db01 |
| F-2 A delayed autosave can restore completed rows after the toggle is turned off | phase-3-task-1 | InboxView.tsx:218-238,259 passes a filter-specific refresh to useDraftEditor. A save started with Show completed on can finish after the toggle is off and the Active list has loaded. Its old callback starts an All request with the newest sequence number, replacing the visible results. Search changes have the same issue. Have delayed callbacks refresh using current filters or reject requests from obsolete filter generations. Add a deferred-save test that switches filters before resolving the save. | dd7db01 |
