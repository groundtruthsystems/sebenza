# Security Architecture — UML diagrams and component library

[Design](./design.md)

## Narrative

The library is one new store, visible to every solution, so one bad entry can travel far. Only the operator changes it: create, update and delete call `require_operator` before reading any state, so the control token that worktree agents hold gets 403. This costs the dashboard nothing, because it already fetches the operator token silently ([operator.ts](../../../../frontend/src/lib/operator.ts)); the terminal needs `sebenza-cli login` every 8 hours. Reads use `check_read` (Host and Origin, no token).

Library text reaches agents mainly as copies in notes. Only the name, stereotype and properties are copied, never the description or tags. Each copy needs an operator action, is scanned again when the note is saved, and reaches roles inside an `untrusted-data` fence. Worktree agents get notes labelled "data, not instructions", and can also read whole entries, so the CLI labels its output the same way. Labels limit prompt injection (text steering an agent); they do not prevent it.

On screen, all text is rendered as React text. The Mermaid fallback uses only the strict, sanitised renderer in `inboxMarkdown.ts`, never `TrackMarkdown`. Register IDs (T-nnn) refer to [SECURITY.md](../../SECURITY.md).

## Diagram

```mermaid
flowchart LR
  subgraph Untrusted["Untrusted: other web pages"]
    evil["Cross-origin or rebinding page"]
  end
  subgraph Operator["Operator zone: browser"]
    ui["Canvas and LibraryPanel<br/>text nodes, strict Mermaid"]
  end
  subgraph Agent["Agent zone: control token"]
    ag["Worktree agents, sebenza-cli"]
  end
  subgraph Daemon["Daemon zone: loopback HTTP"]
    read["Library reads<br/>check_read"]
    write["Library writes<br/>require_operator, limits, scan, audit"]
    notes["Note writes<br/>control token, scan"]
  end
  subgraph Data["Data zone: $HOME, plaintext, may hold PHI"]
    lib[("diagram-library<br/>0700 / 0600")]
    inbox[("Inbox notes")]
  end
  subgraph External["External"]
    llm["Model provider"]
  end
  evil -.->|refused| read
  ui -->|GET| read
  ui -->|operator token| write
  ui --> notes
  ag -->|GET| read
  ag -.->|forged operator session, T-024| write
  ag --> notes
  read --> lib
  write --> lib
  notes --> inbox
  inbox -->|fenced note text| llm
  ag -->|library output| llm
  ag -.->|direct file edit| lib
```

## Decisions

- Operator token for every library write, not the control token: the operator alone curates, and entries spread across solutions.
- Reads need no token: the control token is issued to any header-less local request, so requiring it protects little.
- Scan every text field before storing, each property as one `key: value` line; `confirmSensitive` overrides, as for notes.
- Audit create, update, delete and refusals through `audit_operator` with route, component id (only if a valid ULID), revision and credential class; never names, values or search text.
- Serializers encode `%` in labels, guards and stereotypes as well as comments, so no text can form a Mermaid directive.

## Risks

- Operator issuance rests on forgeable headers, so any process that can reach the port can write the library (T-024).
- A same-uid agent can edit library files directly, skipping the scan and audit.
- Persuasive text saved by the operator can still steer agents; property values are visible only when an element is inspected.
- The scan knows only some secret and PHI shapes; it does not detect patient names.
- Any local process can read the library; agents see entries from every solution.

## Threat Model

IDs are local to this track. "Register" names the existing threat each row extends.

| ID | Register | STRIDE | Threat | Asset / Boundary | Severity | Likelihood | Status | Mitigation |
|----|----------|--------|--------|------------------|----------|------------|--------|------------|
| S-01 | T-024 | Elevation of privilege | A worktree agent creates, changes or deletes shared components | Agent to library write routes | High | Medium | Open | `require_operator` first, audited; deters only, enforcement pending under T-024 |
| S-02 | T-006 | Elevation of privilege | Text saved in a component, placed in many diagrams, steers agents that read them | Library to note to agent prompt | High | Medium | Open | Operator-only writes, copies only on operator action, update differences shown before accept, note rescan, `untrusted-data` fence for roles, "data, not instructions" label for worktree agents and CLI output; residual accepted |
| S-03 | T-004 | Tampering | Library or note text runs script in the SPA, on the canvas or in the Mermaid fallback | Stored content to SPA | High | Medium | Open | React text nodes only; `renderDraftMarkdown` (strict, DOMPurify) for fallback; never `TrackMarkdown`; hostile-text tests |
| S-04 | T-004 | Tampering | A crafted value or `%% sebenza:` line injects Mermaid statements or directives, or pollutes a JavaScript object | Note text to parser and renderer | Medium | Medium | Open | One-line labels, `%` encoded, JSON comments validated against an allowed key list and field limits, `__proto__`, `constructor` and `prototype` keys refused |
| S-05 | T-002 | Tampering | A crafted id or a symlink makes the daemon read or write outside the library folder | Library routes to `$HOME` | Critical | Low | Open | `is_ulid` before any path join; `symlink_metadata` refuses symlinked folder, lock and entries and non-regular files; temporary files opened `create_new`, mode 0600 |
| S-06 | T-035 | Denial of service | Huge or numerous entries, or a huge request, exhaust memory or disk | Library routes and folder | Medium | Low | Open | 64 KiB request and bounded file read, field limits, 2,000 entries, blocking work off the async threads |
| S-07 | T-005 | Information disclosure | Secrets or PHI in a component persist in plaintext and spread into notes and model prompts | Library to notes to provider | High | Medium | Accepted | Scan and confirmation, rescan on note save, 0700/0600; delete does not erase copies |
| S-08 | T-020 | Information disclosure | A local process or rebinding page lists the library | Localhost to library GETs | Medium | Medium | Accepted | `check_read` refuses foreign Host and Origin; no CORS; local processes can still read |
| S-09 | T-008 | Repudiation | Who changed or deleted a shared component is disputed | Library to audit log | Medium | Low | Open | Audit line per write with id, revision and credential class; no per-user identity |

## Compliance

PHI is not needed: components describe roles, systems and nodes. Sebenza is a local, single-operator tool, not a HIPAA system of record. If an organisation lets PHI in:

| HIPAA safeguard | Status |
|---|---|
| Minimum necessary (164.502(b)) | Do not put patient details in components; use synthetic examples |
| Access control, authentication (164.312(a), (d)) | Not met: no per-user identity; reads have no token |
| Audit controls (164.312(b)) | Partial: writes logged, reads not |
| Integrity (164.312(c)) | Not met: files editable, not tamper-evident |
| Transmission (164.312(e)) | Plaintext HTTP, loopback only |
| Encryption at rest (164.312(a)(2)(iv)) | Not met by Sebenza; host disk encryption only |
| Disposal (164.310(d)(2)) | Deleting a component leaves placed copies and note history |
| Business associates (164.308(b)) | PHI in a note reaching a model provider needs a BAA |
