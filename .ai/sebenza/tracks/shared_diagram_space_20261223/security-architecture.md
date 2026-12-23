# Security Architecture — Shared diagram space

[Back to the design](./design.md)

## Narrative

The space reuses existing controls. Reads check `Host` and `Origin` and take no token. Create, update
and delete require the operator before the body or the store is looked at. The BPMN check asks only
for the control token. Import is an ordinary
note write: agents can already make one, and only confirming sensitive text needs the operator.

For local readers this matches the component library. What is new is that whole designs are listed
for every project's agents, and a shared copy outlives the item it came from.

Stored text is untrusted wherever it goes: the CLI marks it as data, previews use the guarded
renderers, and imported notes get the existing fences. These reduce prompt injection but do not stop
it.

| Credential | Who holds it | What it allows |
|---|---|---|
| Control token | A file on the machine, sent by the dashboard, `sebenza-cli` and worktree agents | Ordinary writes, such as adding a note, and the BPMN check |
| Operator token | The dashboard, and `sebenza-cli` after `sebenza-cli login` is confirmed in the dashboard | Changing shared diagrams, and keeping text flagged as sensitive |

A **fence** is the marked `untrusted-data` block Sebenza already puts around notes in agent prompts.

## Diagram

```mermaid
flowchart LR
  subgraph B[Operator browser and CLI]
    UI[Dashboard]
    OP[sebenza-cli, signed in]
  end
  subgraph A[Worktree agent - untrusted]
    AG[Agent using sebenza-cli]
  end
  subgraph D[Daemon - Host and Origin checked]
    R[GET diagrams - no token]
    W[POST PUT DELETE - operator]
    V[validate - control token]
    N[Notes API - control token, operator to confirm]
    S[Scan and BPMN validation]
  end
  subgraph H[Same-user disk, private modes, unencrypted]
    F[(diagrams)]
    I[(inbox items)]
  end
  OP --> W
  UI --> W
  UI --> R
  UI --> V
  UI --> N
  AG -- labelled as data --> R
  AG -- import --> N
  AG -. refused and audited .-> W
  W --> S --> F
  R --> F
  V --> S
  N --> S --> I
  AG -. same user can bypass the daemon .-> H
```

## Decisions

- `validate` accepts the control token: it stores nothing, and validates and scans as the note dry run does, without an item's budget.
- Every save scans title, description, tags and a UML body with `note_scan_findings`, and a BPMN body through `BpmnValidator::shared()`.
- `diagrams list` and `get` label output as data. `get` prints description and body last, each fenced (`fence_reversible` for BPMN); JSON carries the library's `_notice` label.
- The page and picker draw UML only with `MermaidPreview` and BPMN only with `BpmnViewer`.
- Writes and refusals are audited by id, revision and credential class; a confirmed sensitive save also logs field and category. Content is never logged.

## Risks

- "Operator only" deters and audits but is not enforced against an agent running as the same user, which can take the token or edit the files.
- A persuasive diagram saved from one project can steer agents in another, despite labels and fences.
- Any local process can read every shared diagram; listening beyond loopback extends that to the network.
- A shared copy survives deletion of its item, and deleting it leaves imported copies and their history.
- The scan is pattern-based and misses much PHI, such as names.

## Threat Model

IDs are those of the project's [threat register](../../SECURITY.md). Ratings are for this feature only; the
register keeps its own.

| ID | Category | Threat | Likelihood | Impact | Status | Mitigation |
|---|---|---|---|---|---|---|
| T-024 | Elevation of privilege | An agent changes or deletes shared diagrams, or confirms sensitive text, as the operator | High | Medium | Open | Operator check first; refusals audited; revision required; only sandboxing truly enforces it |
| T-006 | Elevation of privilege | Instructions in a title, description, tag or body steer an agent in any project | Medium | High | Open | Operator curation; CLI labels and fences; import carries only type, title and body; notes stay fenced |
| T-063 | Information disclosure | A stored UML body makes the browser load a remote address on preview | Medium | High | Mitigated | `MermaidPreview` checks source and drawn SVG; Mermaid `strict`; sanitiser |
| T-004 | Tampering | Stored text or a drawing runs script in the page or picker | Low | High | Mitigated | Only the guarded viewers draw diagrams; titles, descriptions and tags are plain text |
| T-005 | Information disclosure | A secret or PHI is saved, copied across projects, and kept after its item is deleted | Medium | High | Accepted | Scan on every save and import; operator confirms; private file modes; delete each copy |
| T-020 | Information disclosure | A local process or a rebinding page reads all shared diagrams | Medium | Medium | Accepted | `Host` and `Origin` check blocks rebinding; local processes are not blocked |
| T-001 | Elevation of privilege | A forged cross-origin request plants a diagram that later reaches an agent | Low | High | Mitigated | Token plus `Origin` and `Host` checks on writes and `validate` |
| T-035 | Denial of service | Oversize bodies or repeated listing exhaust the daemon | Low | Medium | Mitigated | Body, file and count caps; off-thread reads; limited concurrent validation |
| T-002 | Tampering | A crafted id or a symlink reaches files outside the folder | Low | High | Mitigated | ULID-only ids; symlinks refused; bounded reads; atomic writes |

## Compliance

- **PHI/HIPAA:** the space is not for PHI and claims no HIPAA safeguard: no encryption at rest, no audited reads, only a heuristic scan. Diagrams describe processes without patient data, and tests use none.
- **If PHI is found:** delete the shared diagram and every imported note, and check note history.
- **Secrets:** no new tokens; existing ones are never written to diagrams or logs.
