# Security Architecture — Solution workspaces

Part of [design.md](./design.md).

## Narrative

The workspace adds no credential, store or terminal backend. It does put every project's live shell one click from one page, and it creates a long-lived archive.

Authority follows the existing tiers. The new list and workspace reads use `check_read` (Host check, no token). Closure-check, close and reopen call `require_operator` before reading any state, with the actor taken from the credential. Chat reads stay operator-only. The daemon enforces the freeze on every mutation.

Terminals are the exposure. `/{prefix}/ws/{worktree}` and `/{prefix}/ws/agents/...` (`ws_terminal`, `ws_agents_stream` in `server.rs`) check no token, Origin or Host (register T-010). The workspace neither creates nor fixes this. **Prerequisite:** track `security_hardening_20261222` ([tracks.json](../../tracks.json)) lands first: Origin/Host checks on both upgrades (reusing `origin_is_acceptable` and `check_host`), operator token for every inbox delete, Host checks on every inbox GET (enumerated from the router, including `list_comments` and `list_requests`), handover-chat deletion, and sanitising `TrackMarkdown` (operator decision, 2026-12-22). Register IDs such as T-010 refer to [SECURITY.md](../../SECURITY.md).

Notes and documents may hold PHI or secrets and are now kept indefinitely, unencrypted. Destroying a closed solution therefore needs the operator, not the control token agents hold.

## Diagram

```mermaid
flowchart LR
  subgraph Untrusted["Untrusted: other web pages, network"]
    evil["Cross-origin / rebinding page"]
  end
  subgraph Operator["Operator zone: browser"]
    ws["Solution workspace and rail<br/>operator token on gated calls"]
  end
  subgraph Agent["Agent zone: same OS user, control token"]
    ag["Worktree agents"]
  end
  subgraph Daemon["Daemon zone: loopback HTTP"]
    reads["Solution and inbox reads<br/>Host check only"]
    gate["closure-check / close / reopen<br/>require_operator"]
    freeze["require_open freeze guard"]
    term["/prefix/api and /prefix/ws<br/>NO authentication"]
  end
  subgraph Data["Data zone: $HOME, plaintext, may hold PHI"]
    store[("events.jsonl, documents, chats")]
    wt["Worktrees and tmux shells"]
  end
  subgraph External["External"]
    llm["Model provider"]
  end
  ws -->|GET| reads
  ws -->|operator token| gate
  ws -->|HTTP + WS keystrokes| term
  ag -->|control token mutations| freeze
  ag -.->|forged operator session, T-024| gate
  evil -.->|cross-site WebSocket, T-010| term
  reads --> store
  gate --> store
  freeze --> store
  term --> wt
  ag -->|prompts and content| llm
  ag -.->|direct file edit| store
```

## Decisions

- Operator-gate closure-check, close and reopen; on a closed solution, redaction also needs the operator. The list route returns no absolute paths, note bodies or closure note; the workspace route matches the existing item and graph reads (closure note, project paths) under the same `check_read`.
- The freeze is default-deny in `InboxStore` (data-architecture.md); new chat turns are refused. Agent ingress for a closed solution (`/api/runtime/events` requests and comments) is refused with terminal 409 `solution_closed` before any pane paste and is not replayed on reopen; notices queued before close stay queued until reopen; triage/priority jobs skip closed items. The delivery exemption records an outcome already under way and never starts a paste.
- The closure note is content-scanned before the append and redactable.
- Audit `solution.closed` and `solution.reopened` through `record_gated_action`; freeze refusals go to `tracing` only; never log note text.

## Risks

- Terminal and worktree routes stay unauthenticated until the prerequisite track; the archive view attaches no terminals, agent chat stream or track editing, but that is a UI convenience, not a control.
- A same-uid agent can forge the operator session or edit `events.jsonl` directly (T-024).
- Indefinite plaintext retention widens any PHI or secret spill; redaction misses documents and chats.
- `closed_by` names a credential class, not a person: not attributable for regulated audit.
- Correctness depends on `createProjectClient` binding every HTTP, WebSocket and upload call to the right prefix.

## Threat Model

IDs are local to this track; register `T-###` IDs are assigned at close-out.

| ID | STRIDE | Threat | Asset / Boundary | Severity | Likelihood | Status | Mitigation |
|----|--------|--------|------------------|----------|------------|--------|------------|
| S-01 | Elevation of privilege | Cross-origin or DNS-rebinding page opens a worktree terminal or agent WebSocket and runs commands (extends T-010) | Browser/network to `/{prefix}/ws` | Critical | Medium | Open | Prerequisite security track: Origin and Host check on upgrade; then control-plane authentication |
| S-02 | Elevation of privilege | Agent forges an operator session to close or reopen (as T-024) | Agent to closure routes | High | Medium | Open | `require_operator` and audit deter only; enforcement pending under T-024 |
| S-03 | Tampering | Control-token holder deletes or redacts a closed solution, destroying its archive | Agent to inbox delete and redact | High | Medium | Open | Prerequisite track: operator token for every inbox delete; this track: operator-only redaction on closed items |
| S-04 | Tampering | A mutation path or agent ingress misses the freeze, or a conversion races a close | Inbox/solution mutations and `/api/runtime/events` to store | High | Medium | Open | Default-deny check in `InboxStore` under both locks; close vs conversion exclusive (409 `busy`); ingress refused before side effects |
| S-05 | Tampering | Keystrokes, uploads or actions reach a same-named branch in the wrong project | Workspace to per-project routes | High | Medium | Open | `createProjectClient` per prefix, pane keyed by prefix and branch, two-project test |
| S-06 | Information disclosure | PHI or secrets accumulate in the archive and survive deletion | Inbox store in `$HOME` | High | Medium | Open | Closure note scanned before append and redactable; chat deletion in prerequisite track; disk-encryption guidance |
| S-07 | Information disclosure | Local process or rebinding page reads solution list or workspace across projects | Localhost to inbox GETs | Medium | Medium | Open | `check_read` on new routes; existing inbox reads in prerequisite track; no CORS |
| S-08 | Information disclosure | Archive view attaches a terminal and input reaches a still-live worktree | Archive view to `/{prefix}/ws` | Medium | Medium | Open | Archive view never attaches terminals or agent streams |
| S-09 | Information disclosure | Tampered `projectPath`, branch or `inbox-origin.json` shows an unrelated worktree | Frontmatter to project resolver | Medium | Low | Open | Resolve only registered projects' listed worktrees; origin mismatch disqualifies |
| S-10 | Elevation of privilege | Script in a title, closure note, archived document or agent-written track file runs in the SPA and takes the operator token | Stored content to SPA | High | Medium | Open | Sanitised renderer for inbox content (T-004); `TrackMarkdown` sanitised in the prerequisite track; text-only nodes |
| S-11 | Repudiation | Who closed or reopened a solution, or what it held, is disputed | Event log to audit | Medium | Low | Open | Attributed events and audit lines; no per-user identity |

## Compliance

Sebenza is a local, single-operator developer tool; nothing here needs PHI and it is not a HIPAA system of record. If an organisation lets PHI in:

| HIPAA safeguard | Status |
|---|---|
| Minimum necessary (164.502(b)) | Lists and audit lines carry no note bodies; use synthetic data |
| Access control, authentication (164.312(a), (d)) | Not met: no per-user identity, unauthenticated terminals |
| Audit controls (164.312(b)) | Partial: lifecycle changes logged; reads and terminal activity not |
| Integrity (164.312(c)) | Not met: files editable, not tamper-evident |
| Transmission (164.312(e)) | Plaintext HTTP, loopback only |
| Encryption at rest | Host disk encryption only |
| Disposal (164.310(d)(2)) | Inbox store only, once the prerequisite track deletes chat files; worktree copies, agent logs and provider data are not covered |
| Business associates | PHI reaching a model provider needs a BAA |
