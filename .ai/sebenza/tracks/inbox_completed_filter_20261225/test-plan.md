# Test Plan: Inbox shows active work only

[Back to the design](./design.md)

## Strategy

Prove the scope rule once at service level, the wire contract through the in-process daemon, page
behaviour with vitest and CLI behaviour with `cargo test`. No new tooling.

AC-30 and AC-31 use a before/after comparison. TS-01 and TS-02 are written and pass on the unchanged
code, with literal expected values from one mixed fixture, and must still pass unchanged afterwards.
Closed items already count no open requests, so TS-02 cannot tell the Active and Working scopes apart;
TS-01 can.

Not tested: load (the second call runs only on an empty search), automated real-browser runs, and older
released binaries (their query strings are replayed instead).

## Test Levels

| Level | Scope | Tooling | Where it runs |
|---|---|---|---|
| Unit (Rust) | List scopes, open-request count, system agent, CLI parsing and output | `cargo test`, inline `mod tests` | Local, CI |
| Integration (HTTP) | Routes, query flags, `closedAt`, guards | `cargo test`, `closure_e2e_tests.rs` daemon | Local, CI |
| Unit (frontend) | `api.ts` requests and parsing | vitest, mocked `fetch` | Local, CI |
| Component | `InboxView` with mocked `./api` | vitest, Testing Library | Local, CI |
| Static | API contract and types | `npm run check`, `cargo clippy` | Local, CI |
| Manual | Browser navigation, second tab, CLI against a daemon | Browser, `sebenza-cli` | Local daemon |

## Scenarios

| ID | Covers | Level | Priority | Given / When / Then | Evidence |
|---|---|---|---|---|---|
| TS-01 | UC-07; AC-31; TH-3 | Unit | High | Given the mixed fixture; when the startup search for untriaged requests (recovery) and the digest run; then the requests found and digest titles equal the pre-change literals | Passes before and after, expected values unchanged |
| TS-02 | UC-07; AC-30; TH-3 | Unit | High | Given the mixed fixture with open requests; when `summary()` (the open-request count) runs; then the count equals the pre-change literal | Passes before and after, expected value unchanged |
| TS-03 | UC-01; AC-19, AC-21, AC-28; TH-3, TH-4, R-6 | Unit | High | Given draft, Promoted, unparseable, unparseable-but-closed, closed and dropped items; when listed per scope; then each returns the exact ids | Active: first three. Working: adds both closed. All: all six. Both closed rows carry `closedAt` |
| TS-04 | UC-01a; R-5; TH-2 | Unit | High | Given an unreadable event log; when listed, read and saved; then listed, no `closedAt`, save errors | Id in Active; body bytes unchanged |
| TS-05 | UC-02, UC-03, UC-03a, UC-04; AC-19, AC-21, AC-23, AC-24, AC-25; R-1 | Integration | High | Given a solution; when closed, reopened, then an item dropped; then the default list and item `closedAt` follow each step | JSON rows and item; the existing default-list expectation is updated |
| TS-06 | UC-06, UC-06a; AC-29 | Integration | High | Given completed items; when listed with no flag, either flag, both, or `includeDropped=false`; then Active, All, All, Active | Status 200 and exact ids per query |
| TS-07 | UC-05, UC-05a; AC-26, AC-27 | Integration | High | Given title, body and unparseable matches; when searched in the Active and All scopes; then rows follow the scope | Literal ids per scope; All adds exactly one closed and one dropped |
| TS-08 | TH-1 | Integration | Medium | Given a foreign Host; when every inbox GET is called; then 403 without a CORS header | Existing Host test |
| TS-09 | TH-2, TH-4 | Integration | Medium | Given a closed solution; when writes are attempted, or close lacks the operator token; then each is refused | Existing test that every write route refuses a closed solution; token case added if missing |
| TS-10 | UC-02; AC-20, AC-21, AC-22, AC-26; R-6; TH-4 | Component | High | Given the page; when "Show completed" is turned on; then completed rows appear dimmed, labelled Closed or Dropped, also while searching | Off by default; no "Show dropped"; search and toggle both sent |
| TS-11 | UC-03; AC-23; R-4 | Component | High | Given an open item; when Drop succeeds; then its row goes without a reload and the detail pane stays open | Refetch call, row absent, editor still shown |
| TS-12 | UC-03, UC-03a; AC-23, AC-24; TH-2 | Component | High | Given an open item; when `closedAt` changes and the page becomes visible or is restored; then list and read-only state update | Both directions, for `visibilitychange` and `pageshow`; existing refused-save test stays green |
| TS-13 | UC-04; AC-25; TH-2 | Component | High | Given the toggle off; when a closed solution opens by URL, normal or full screen; then it shows Closed and read-only | List excludes it; no edit controls |
| TS-14 | UC-05a; AC-27 | Component | High | Given each empty-list case, including a failed second list call; when rendered; then its exact text shows | The application document's texts; no second call when the toggle is on or rows were found |
| TS-15 | R-2 | Component | Medium | Given slow first and second list replies; when the search or toggle changes first; then late replies are ignored | Promises resolved out of order; newer rows remain |
| TS-16 | UC-06; AC-29 | Unit | High | Given `inbox ls` with and without `--all`; when the URL and help are built; then `--all` sends both flags | Asserted URL and help text |
| TS-17 | UC-06; AC-29; R-3 | Unit | Medium | Given rows with `closedAt` or Dropped, including an older daemon's reply; when printed; then labelled, none filtered | Returned lines; both empty texts as literals, the `--all` one unchanged |
| TS-18 | UC-03, UC-03a, UC-06; AC-23, AC-24, AC-29 | Manual | Medium | Given a local daemon; when closing or reopening, then returning by link, Back or second tab; then the list is current | Operator-confirmed steps in the git note |
| TS-19 | UC-02, UC-05a; AC-20, AC-27 | Unit | High | Given the real `api.ts` with a mocked fetch; when listing with and without completed items, and reading an item; then the exact URLs are sent and `closedAt` is parsed | Asserted URLs and values |
| TS-20 | UC-03a; AC-24; TH-2 | Component | High | Given typed text whose save was refused as closed, by typing, merge or draft help; when the item is reopened and the page becomes visible; then it is editable again | Read-only after each refusal. Body unchanged: the typed text is saved. Body changed: the conflict view shows, the text is kept, nothing is overwritten |

## Traceability

| Use case | Scenarios | | Criterion | Scenarios |
|---|---|---|---|---|
| UC-01 | TS-03 | | AC-19 | TS-03, TS-05 |
| UC-01a | TS-04 | | AC-20 | TS-10, TS-19 |
| UC-02 | TS-05, TS-10, TS-19 | | AC-21 | TS-03, TS-05, TS-10 |
| UC-03 | TS-05, TS-11, TS-12, TS-18 | | AC-22 | TS-10 |
| UC-03a | TS-05, TS-12, TS-18, TS-20 | | AC-23 | TS-05, TS-11, TS-12, TS-18 |
| UC-04 | TS-05, TS-13 | | AC-24 | TS-05, TS-12, TS-18, TS-20 |
| UC-05 | TS-07 | | AC-25 | TS-05, TS-13 |
| UC-05a | TS-07, TS-14, TS-19 | | AC-26 | TS-07, TS-10 |
| | | | AC-27 | TS-07, TS-14, TS-19 |
| UC-06 | TS-06, TS-16, TS-17, TS-18 | | AC-28 | TS-03 |
| UC-06a | TS-06 | | AC-29 | TS-06, TS-16, TS-17, TS-18 |
| UC-07 | TS-01, TS-02 | | AC-30, AC-31 | TS-02; TS-01 |

| Risk or threat | Source, severity | Scenarios |
|---|---|---|
| R-1 Existing test expects a closed row by default | Application | TS-05 |
| R-2 A slow reply overwrites a newer list or hint | Application | TS-15 |
| R-3 An older daemon cannot hide closed items (accepted) | Application | TS-17 |
| R-4 An item leaving the list stays open in the detail pane | Application | TS-11 |
| R-5 An unreadable log makes an item look editable | Security | TS-04 |
| R-6 A log edit by the same user fakes closure (T-024) | Security | TS-03, TS-10 |
| TH-1 Completed items or `closedAt` read by a local or rebinding page | Security, Low | TS-08 |
| TH-2 Closed solution treated as open and changed | Security, Medium | TS-04, TS-09, TS-12, TS-13, TS-20 |
| TH-3 Filter hides an item that needs the operator | Security, Medium | TS-01, TS-02, TS-03 |
| TH-4 Agent forges a closed event to hide an item (T-024) | Security, Medium | TS-03, TS-09, TS-10 |

R-6 and TH-4 stay open under T-024: the tests prove the item stays visible under "Show completed", not
that forgery is prevented.

## Test Data & Environments

- Mixed fixture: draft, Promoted, unparseable, unparseable-but-closed, closed and dropped items; the last two each hold an untriaged request.
- All data is synthetic; no patient data or real project content.
- Rust tests use temporary directories and the existing test daemon and helpers.
- The system agent uses its stub; no real agent CLI or model call.
- Manual checks use a throwaway item on a local daemon.

## Entry & Exit Criteria

- Entry: TS-01 and TS-02 are committed and passing before any change to list behaviour.
- Entry: every other new test is seen failing first, except those that reuse existing guards.
- Exit: `cargo test` and `CI=true npm test` pass with every scenario except TS-18.
- Exit: the expected values of TS-01 and TS-02 are identical to their first commit.
- Exit: coverage of new code is above 80%.
- Exit: `cargo fmt --check`, `cargo clippy --all-targets` and `npm run check` are clean.
- Exit: TS-18 is confirmed by the operator and recorded in the phase's git note.
- Exit: review confirms the search text is not logged and `README.md` describes the new behaviour.

## Coverage Map

Not drawn: the traceability tables already show it.

## Open Questions

None.
