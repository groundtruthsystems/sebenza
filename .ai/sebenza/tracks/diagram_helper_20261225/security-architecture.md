# Security Architecture — Diagram chat helper

[Back to the design](./design.md). `T-nnn` are rows of the project's threat register, `.ai/sebenza/SECURITY.md`.

## Narrative

The **helper** (a read-only agent) is untrusted, and so is all diagram and component text. The
**daemon** (the Sebenza server) is the only enforcer. Only the operator, in the web page or logged in
from the CLI, may use any chat call, including reading the conversation. The **control token**, which
worktree agents hold, is refused and the attempt is audited.

Two gates apply: disclosure limits what reaches the provider, and approval limits what is saved.
Injected text can still colour an answer, but it cannot read other files, save or approve.

The helper runs `claude` only, confined to a folder of permitted copies. In a test, version 2.1.358
refused every read outside that folder.

Chat shows as plain text. Proposals are drawn only by the existing guarded preview. Audit lines record action, caller type, ids, provider and outcome, never content. An Apply line also has
the new revision, which extra approvals were given, and the kind of any sensitive text confirmed.

A worktree agent running as the operator's own user is not stopped: it can edit files directly or forge
a browser session. The gates deter and record this; only a sandbox prevents it (T-024).

## Diagram

```mermaid
flowchart LR
  subgraph browser["Operator zone"]
    op["Web panel, CLI"]
  end
  subgraph agents["Same user, untrusted: worktree agents"]
    wa["Holds control token"]
  end
  subgraph daemon["Daemon zone: enforcement"]
    auth{"Operator credential?"}
    gate{"Scan and grant"}
    checks["Reply checks, approval, Apply"]
    store[("Chat store 0600, sensitive")]
    diags[("Diagrams and library")]
  end
  subgraph confined["Confined helper: untrusted output"]
    copies["Turn folder 0700"]
    h["claude, restricted"]
  end
  subgraph ext["External"]
    p["Model provider"]
  end
  op --> auth
  wa -->|"refused 403, audited"| auth
  auth --> gate
  auth --> checks
  diags --> gate
  store --> gate
  gate -->|"permitted bytes"| copies
  copies -->|"read only"| h
  gate -->|"prompt on stdin"| h
  h <-->|"TLS"| p
  h -->|"reply"| checks
  checks --> store
  checks -->|"approved parts only"| diags
  wa -.->|"residual: direct file access"| store
```

## Decisions

- Every call, including `GET /`, checks for the operator before reading any state, as the handover chat does.
- Launch flags are fixed: `--restricted --safe-mode --tools Read,Grep,Glob --allowedTools Read,Grep,Glob --permission-mode dontAsk --no-session-persistence --strict-mcp-config`, with the existing deny rules and hooks off. A `claude` that does not know a flag refuses to start, so the turn fails.
- Each item is read once, and the bytes scanned are the bytes written. Every field sent is scanned, including properties as `key: value` lines. The helper may change or place only items copied in this turn.
- A message inherits the grants of the history sent with it, so when a grant ends for any reason, later text that may quote the item also stops being sent.
- The provider comes from the environment the CLI is given; credentials in its address are removed before it is stored or shown. The daemon's own tokens are redacted from the helper's message, and a proposal holding one is refused.

## Risks

- **R-9** The scan is pattern-based: names and clinical prose pass it and reach the provider.
- **R-10** Confinement depends on one vendor's flags, so the conformance tests run again on each CLI upgrade.
- **R-11** Additions need no tick, so an injected step can be applied by an operator who does not read the list.
- **R-12** Data already sent cannot be recalled, and the provider's retention is outside Sebenza.

## Threat Model

Severity is the risk before controls.

| ID | Threat | Category | Severity | Control | Residual |
|---|---|---|---|---|---|
| TH-1 | Injected helper reads files outside the turn folder | Information disclosure | Critical | Fixed launch flags, `claude` only, minimum version, canary tests | Low; vendor behaviour |
| TH-2 | Flagged text reaches the provider through a title, index, prompt, history, a copy race or a placed component | Information disclosure | High | Scan the bytes sent, all fields; copied-this-turn rule; grants inherited | Medium; scanner misses |
| TH-3 | Injected text changes or removes content, or targets another diagram or component, and it is saved | Tampering | High | Strict parser; approval per part; confirmation for unrequested targets and unattached components; hash and revision checks | Low; unread additions |
| TH-4 | A reply or proposal runs script or loads a remote address | Information disclosure | High | Plain-text chat; guarded preview; Apply disabled when the preview is blocked | Low; pattern-based (T-063) |
| TH-5 | A worktree agent with the control token reads the chat, grants or applies | Elevation of privilege | Critical | Operator check on every call, audited refusal | Low through the API |
| TH-6 | An agent running as the same user forges the operator session or edits the files | Elevation of privilege | Critical | Owner-only files, hash binding, audit | Medium; open under T-024 |
| TH-7 | Pasted patient data or credentials stay in the store or leftover copies | Information disclosure | High | Owner-only files, body expiry, Clear, folder cleanup, no saved session | Medium; accepted, no message age limit |
| TH-8 | A grant applies to a different destination than the one shown | Spoofing | High | Provider read from the child's environment and checked again at send; refused if user settings choose another | Low; managed settings can redirect |
| TH-9 | A `CLAUDE.md` above the turn folder steers the helper | Tampering | Medium | `--safe-mode`; canary test | Low |
| TH-10 | Chat text leaks through errors, logs or terminal control characters | Information disclosure | Medium | Fixed error codes, ids-only logs, CLI strips control characters and labels output as data | Low |
| TH-11 | It is unclear what was sent or applied | Repudiation | Medium | One audit line per turn, grant, revoke, apply, ignore and clear | Low; local log can be edited |
| TH-12 | Oversized replies or repeated turns exhaust the daemon or budget | Denial of service | Medium | Size caps, one turn at a time, time limit, operator only | Low |

## Compliance

- Self-hosted, and not a store for protected health information; the README says not to put patient data in messages or diagrams.
- The operator chooses the provider and is responsible for its agreement and retention terms. The scan is not de-identification, and a grant is not legal authorisation.
