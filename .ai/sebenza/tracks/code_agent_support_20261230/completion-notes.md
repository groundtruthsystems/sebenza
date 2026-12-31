# Completion notes: built-in code agent support

## Release blockers

- [ ] **T-010 (Critical, Open) must be fixed before any release that includes this track.** The
  operator accepted it on 2026-12-31 for implementing this track only (request
  `01MB55FZ7B0B1YZB6RB1BHCC6W`), not for release. The fix is a separate item, drafted in
  [t010-fix-draft.md](./t010-fix-draft.md), and is not part of this track. Do not mark T-010 as
  mitigated when this track closes.

## Limits set with that acceptance

- No check for all project routes here, and no change to Claude, Codex or Grok routes for it.
- Only the OpenCode routes the design needs, registered in `route_table.rs` with the other project
  routes. The design needs no new route path. No cross-origin (CORS) setting is loosened.
- No route returns the OpenCode service password or passes arbitrary requests to the service.
- If OpenCode chat turns out to allow something the existing routes do not, stop that part and tell
  the operator.
