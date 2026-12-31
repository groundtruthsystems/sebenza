# Refuse requests from other web sites on every Sebenza route (T-010)

**Problem.** Sebenza's project routes don't check who is calling. Two attacks follow, both found by
reading the code (not yet tried in a browser):

1. **DNS rebinding.** A malicious page makes its own domain name point at `127.0.0.1`. The browser then
   treats Sebenza as part of that page, which can call every route marked "none" below and read the
   replies. It can send prompts, read conversations, and define an agent with its own command and launch it.
2. **A plain cross-site request.** Any page can fire the POST routes that take no body, marked † below.
   It can't read the reply. Routes that need a JSON body, and PUT and DELETE, are protected from this
   one by the browser's preflight request.

**Release blocker** for any release that includes `code_agent_support_20261230`.

## Affected routes

51 routes have no check, and 2 WebSockets have a partial one. `W` = `/{prefix}/api/worktrees/{name}`,
`A` = `/{prefix}/api/agents/worktrees/{name}`. This is from `crates/sebenza-server/src/route_table.rs`.

| Routes | Changes state | Exposes conversations | Check today |
|---|---|---|---|
| WebSocket `/{prefix}/ws/{worktree}` (terminal) | Yes, types into the terminal | Yes, the screen | `Host`, and `Origin` if sent |
| WebSocket `/{prefix}/ws/agents/worktrees/{name}` (chat stream) | No | Yes | `Host`, and `Origin` if sent |
| POST `W/send` (types a prompt into any agent's terminal) | Yes | No | none |
| POST `A/messages` (sends a chat prompt) | Yes | No, only session and turn ids | none |
| POST `A/interrupt` † | Yes | No | none |
| POST `A/attach` †, GET `A/history` | No | Yes | none |
| POST `W/tabs` †, `W/shell` †, `W/tabs/{tabId}/select` †, `W/agent-terminal/refresh` †; POST `W/agent-tabs`; DELETE `W/tabs/{tabId}`; PUT `W/reviewer` | Yes | No | none |
| POST `/{prefix}/api/worktrees`, `W/open`, `W/launch`; DELETE `W`; PUT `W/label`, `W/archive` | Yes | No | none |
| POST `W/merge` †, `W/close` †, `W/sync-prs` † | Yes | No | none |
| PUT `W/track-file` | Yes, writes files | No | none |
| GET `W/diff`, `W/tracks`, `W/track-file` | No | No, but code and documents | none |
| GET `/{prefix}/api/worktrees`, `/{prefix}/api/project` | No | Session ids and status | none |
| POST `/{prefix}/api/agents`, `/{prefix}/api/agents/validate`; PUT, DELETE `/{prefix}/api/agents/{id}` | Yes (not `validate`); sets the command an agent runs | No | none |
| GET `/{prefix}/api/agents`, `/config`, `/branches`, `/base-branches`, `/project/auto-name`, `/ci-logs/{runId}`, `/review/tracks/{id}`, `/review/tracks/{id}/findings` | No | No, but logs and findings | none |
| POST `/{prefix}/api/pull-main`, `/{prefix}/api/notifications/{id}/dismiss` †; PUT `/{prefix}/api/github/auto-remove-on-merge` | Yes | No | none |
| POST `/api/projects`, `/api/projects/migrate`; DELETE `/api/projects/{prefix}` | Yes | No | none |
| GET `/api/projects`, `/api/projects/init`, `/api/instances`, `/api/active-worktrees`, `/api/registry`, `/api/registry/file` | No | Session ids and status; documents | none |

There are no server-sent-event routes today; both project streams are WebSockets. The inbox, diagram,
review-run, track, operator, factory and `/api/runtime/*` routes already need a token or check `Host`.
They get the shared check too, and keep their own.

## Proposed fix: one check around the whole router

Apply it once in `build_router`, so it covers every route, the WebSockets, the web page itself and any
route added later. Reuse `host_is_allowed` and `origin_is_acceptable` in `policies.rs`. Any exemption is
a named entry in the route table with a reason.

1. **`Host`:** always required. Allow loopback names and `SEBENZA_ALLOWED_HOSTS`; otherwise 403.
2. **`Origin` present:** must match this server exactly; otherwise 403. `null` is refused.
3. **`Origin` missing, reads (GET, HEAD):** allowed, because browsers leave it out of same-site reads.
   Refuse if `Sec-Fetch-Site` says `cross-site` or `same-site`, except when opening the web page itself.
4. **`Origin` missing, changes and WebSockets:** not a normal browser, so require the existing control
   token or an operator token; otherwise 401.
5. No CORS headers are added.

**Is a login needed?** Not to stop other web sites: rules 1 to 3 do that. Rule 4 also stops local programs
that don't have the token, unless they fake an `Origin`. Local programs running as you can read the
token anyway, so that part stays open under T-024. For remote access, `Host` and `Origin` don't identify
the person, so a login is needed. **Decision for you:** require it whenever Sebenza listens beyond
loopback (recommended), or leave remote access to a trusted network as today.

## What keeps working

- **Dashboard:** no change; it's served from the same address. The development server on port 5112
  needs a check that its proxy keeps `Host` and `Origin` matching.
- **CLI:** sends no `Origin`. It must send the control token on every change and on its WebSocket in
  `oneshot`; today it sends the token only on some calls. Ship the CLI and server together, and have the
  401 say to upgrade the CLI.
- **Agent hooks (`sebenza-agentctl`):** already send the control token to a loopback address. Container
  callbacks use that same address today; if that becomes `host.docker.internal`, it must be allowed.
- **Remote access:** set `SEBENZA_ALLOWED_HOSTS` to the name you open. The terminal already needs this;
  the rest of the dashboard will too. Behind an HTTPS proxy, the original `Host` must be kept. Document
  both in the README, which doesn't mention the setting yet.

## Acceptance criteria and tests

1. For **every** entry in the route table, a request with a foreign `Origin` gets 403 and its handler
   doesn't run. The test loops over the table instead of a hand-written list.
2. The same loop with a foreign `Host` and matching `Origin` (DNS rebinding) gets 403, as does
   `Origin: null`.
3. Both WebSockets refuse a foreign `Origin` or `Host`, and a missing `Origin` without a token.
4. A new route is covered by default: a test-only route added to the table with no extra settings refuses
   a foreign request, and the list of exemptions is compared with a fixed expected list.
5. A change with no `Origin` gets 401 without a token and works with one. Reads with no `Origin` work.
6. Dashboard, CLI (including `oneshot`), agent hooks and an allowed remote host all still work.
7. A real browser test: a page on another origin can't merge, close, interrupt or send a prompt.
8. `SECURITY.md` T-010 is updated with what was fixed and what remains.
