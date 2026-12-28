# Code review record: first attempt (not an accepted review)

The codex reviewer finished this review, but its sandbox blocked the daemon, so no verdict was
submitted and the round failed as a timeout. The original file, `/tmp/verdict.q04Nx2`, was lost when the machine
restarted. This copy was taken from the session that had read it.

- Verdict: changes. Report: "The daemon and CLI implement the specified scopes and compatibility flags. The page still needs to display closure on direct links and keep delayed saves from overriding current filters."

| Finding | Task | Reviewer's text | Fix |
|---|---|---|---|
| F-1 Direct links can hide the closed state | phase-3-task-2 | RequestFullscreen.tsx:110,184-204 uses closedAt only to suppress library updates. A full-screen link shows no Closed indication. InboxView.tsx:1006 also suppresses the notice for a malformed closed item. Show a visible closed/read-only notice in both cases and extend TS-13 beyond the ordinary detail URL to cover them. | dd7db01 |
| F-2 A delayed autosave can restore completed rows after the toggle is turned off | phase-3-task-1 | InboxView.tsx:218-238,259 passes a filter-specific refresh to useDraftEditor. A save started with Show completed on can finish after the toggle is off and the Active list has loaded. Its old callback starts an All request with the newest sequence number, replacing the visible results. Search changes have the same issue. Have delayed callbacks refresh using current filters or reject requests from obsolete filter generations. Add a deferred-save test that switches filters before resolving the save. | dd7db01 |

## Earlier design review of this track (not an accepted review)

Its verdict was not submitted either (`/tmp/verdict.VYYIvg`, lost in the same way).

| Finding | Reviewer's text | Outcome |
|---|---|---|
| F-1 Active hides malformed items with a close event | application-architecture.md Narrative and test-plan.md TS-03 explicitly exclude an unparseable item with a closed event from Active. Constraint 14 and the approved solution-design.md Inbox section require unparseable items in every scope so operators can find and repair them. Give parse failure precedence in list membership, exclude these visible rows from hidden-match counts, and update TS-03 and TS-07 to verify both behaviours. Closure can still govern read-only access. | The operator decided on 2026-12-28: keep the design; AC-28 is the rule. Such an item is hidden only while it is known to be closed. Tests: d2b0ea8 |
| F-2 The approved q search parameter is missing | application-architecture.md Interfaces and Decisions specify only search for both endpoints. A caller using the approved /api/inbox?q=x would receive an unfiltered list and /api/inbox/completed-matches?q=x would return zero. Support q on both routes, retaining search for existing clients, and cover equivalent queries in TS-07 and the wire contract in TS-19. | Not changed. The approved track design (hash 0658cc96...) keeps `search` and drops the `completed-matches` route |

## Changes since the first code review

| Commit | Change |
|---|---|
| dd7db01 | Fixes code findings F-1 and F-2 |
| d2b0ea8 | Tests for unparseable items whose closure is known or unknown |
| 82f9659 | An item that does not parse is listed if any line after the last readable "closed" event cannot be read. Requested by the operator on 2026-12-28. Items that parse, the rules that refuse saves and the design are unchanged |

## Code review round 1 of 3 (accepted by the daemon, at 08fb1a0)

Verdict: changes. The earlier findings F-1 and F-2 are resolved, and 82f9659 passed.

| Finding | Task | Fix |
|---|---|---|
| F-3 Full-screen closure notice stays stale after returning to the tab | phase-3-task-2 | e8f3a55 |
| F-4 An older item response can undo a newer closure refresh | phase-3-task-2 | e8f3a55 |

## Code review round 2 of 3 (accepted by the daemon, at f6dae88)

Verdict: changes. F-3 and F-4 are resolved.

| Finding | Task | Fix |
|---|---|---|
| F-5 Failed replacement read can leave one item's editor saving to another item | phase-3-task-2 | 6001732. It also covers saves, draft help and note changes that end after another item was picked |

## Code review round 3 of 3 (accepted by the daemon, at fb99477)

Verdict: changes. F-5 is resolved. The round limit is reached, so the fix for F-6 has not been independently reviewed.

| Finding | Task | Fix |
|---|---|---|
| F-6 A late note conflict can replace the newly selected draft | phase-3-task-2 | 749f9dd. It also covers a drop that ends after another item was picked |

## Check of every late or failed response on the inbox page, before round 4

The operator allowed one review beyond the limit and asked for this check. Fixed in d725834, each with a test that failed first:

| Path | What went wrong once another item was open |
|---|---|
| Answering a request, or a finished triage | The earlier item was loaded over the open one |
| Drop refused | The open item was told to use Close instead |
| Delete, its dialog left with Esc | The open item was cleared from the page; a refusal was not shown |
| Delete with text still waiting to be saved | The text was sent for the deleted item |
| Draft help for one note, after leaving and returning | The proposal could be applied to the whole item |

Found in code this track did not change, reported to the operator and not fixed: creating an item (dialog left with Esc) and converting one open that item over the open one; a refused priority change shows its message on the open item; text typed less than 0.8 s before picking another item is not saved; help asked for one note can be applied to another when the panel is moved to it meanwhile.
