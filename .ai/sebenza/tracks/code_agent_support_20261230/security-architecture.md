# Security Architecture: built-in code agent support

[Back to design](./design.md)

## Narrative

Sebenza is a single-user local dashboard; its worktree routes have no login.

The new asset is the **service password**. It gives full control of every OpenCode session of this user, including running commands. Sebenza reads it only from OpenCode's `service.json`, holds it in server memory, and sends it only to the service on `127.0.0.1`. It is never logged, stored, put in command arguments or sent to the browser.

The service is shared, so Sebenza must not act on another project's session. Before chat, fork, interrupt or history it checks that the session's directory is this worktree.

In 2.7, shell commands take their environment from whichever client sent the message. The `opencode run` child therefore gets a basic environment (`PATH`, `HOME`, locale, XDG folders) plus the pane's variables. Those name the worktree but never hold the control address or token, which live in a separate file. `service start`, `session export` and auto-naming get the basic environment only.

`--auto`, which approves without asking, is passed only when the profile enables bypass. Without it, a permission request in a chat turn is refused by OpenCode.

## Diagram

```mermaid
flowchart LR
  subgraph browser["Browser zone: any web page can send requests"]
    U["Dashboard and CLI"]
  end
  subgraph daemon["Sebenza server: trusted"]
    API["Routes"]
    C["OpenCode service client (holds password)"]
  end
  F[("service.json, mode 600")]
  subgraph agent["Agent zone: runs repository content as the user"]
    S["OpenCode service"]
    R["opencode run"]
  end
  P["Model provider (external)"]
  U -->|"no login (T-010, open)"| API
  API --> C
  F -->|password| C
  C -->|"password, loopback only"| S
  API -->|"message on stdin, basic and pane environment"| R
  R --> S
  S -->|"untrusted events and text"| C
  S --> P
```

## Decisions

1. The client accepts only a `127.0.0.1` address, follows no redirects or proxy settings, and first checks that the process named in `service.json` is alive and belongs to this user. This covers a stale file; a reused process id is a small remaining risk.
2. `service.json` must belong to the user and be private to them. The password has its own type that prints as redacted, goes only in the authorization header, and is reread on each connection.
3. A missing or refused password means status "unknown". Text from OpenCode or its service has the password removed before it is shown or logged.
4. Session ids must match `ses_` plus letters and digits, and are passed as separate or quoted arguments; messages go on stdin.
5. No web-origin check is added here: another unprotected route already types prompts into any agent's terminal, so T-010 needs one fix for all routes.

## Risks

1. Any program running as the user, including an agent, can read `service.json` and control every OpenCode session. Sebenza does not change this.
2. OpenCode's default allows shell commands without asking, in the terminal and in chat.
3. Repository plugins still run inside OpenCode; the existing scan only warns.
4. A user can still add agy as a custom agent; the docs state the danger.
5. Repository plugins load into the one shared service, so a plugin from one repository may reach sessions of another. Not tested.
6. Auto-naming passes the prompt as a command argument, as it does today, so other programs of the user can see it.

## Threat Model

"Register" names the related row in `.ai/sebenza/SECURITY.md`.

| ID | STRIDE | Threat | Asset / Boundary | Severity | Likelihood | Mitigation | Register |
|----|--------|--------|------------------|----------|------------|------------|----------|
| TM-01 | Elevation of privilege | A web page sends a prompt, interrupts, forks or reads a transcript | Browser ↔ routes | Critical | Medium | Not mitigated here; no new kind of access beyond today's routes. **Needs operator acceptance**, with a separate item for all routes | T-010 (stays Open) |
| TM-02 | Information disclosure | The service password leaks through logs, errors, arguments, disk or the browser | Password ↔ everything else | High | Medium | Decisions 1 to 3 | new |
| TM-03 | Spoofing | A changed `service.json` points Sebenza at another server | File ↔ client | High | Low | Decisions 1 and 2; a program running as the same user is accepted risk | new |
| TM-04 | Tampering | Chat, fork or interrupt reaches another worktree's session | Shared service ↔ worktrees | High | Low | Id from the tab only; directory check before chat, fork, interrupt and history | new |
| TM-05 | Tampering | A crafted id or message becomes a flag or shell command | Disk and user input ↔ arguments | High | Low | Decision 4 | T-002 |
| TM-06 | Information disclosure | The server's own environment reaches agent commands | Server ↔ service | High | Medium | Every `opencode` process the server starts gets the environment described above, without `SEBENZA_CONTROL_URL` or `SEBENZA_CONTROL_TOKEN` | T-024 |
| TM-07 | Elevation of privilege | Injected text makes a chat turn act unapproved | Conversation ↔ host | High | Medium | `--auto` only with bypass; OpenCode's own defaults documented | T-006 |
| TM-08 | Information disclosure | Transcripts leak through logs or fixtures | Service output ↔ logs, repo | High | Medium | Log ids and fixed codes only; fixtures scrubbed and scanned | T-005 |
| TM-09 | Denial of service | A flooding or stalled stream exhausts memory or never ends | Service ↔ server | Medium | Medium | Caps on line and total size, and time limits: at any limit the turn ends with an error and is interrupted through the service; retry delay | T-035 |
| TM-10 | Elevation of privilege | A repository plugin in the shared service reaches other projects' sessions | Repository content ↔ shared service | High | Low | None in Sebenza; existing scan warns; documented | T-006 |

## Compliance

- Developer tool: no PHI by design, and no HIPAA feature is added.
- OpenCode sends code and prompts to the user's model provider under their agreement.
- Fixtures hold no real personal data, accounts, home paths or tokens.
