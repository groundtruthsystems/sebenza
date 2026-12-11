# Business Architecture — BPMN diagram notes ([design](./design.md))

## Narrative
**Value.** Operators brief the solution roles through inbox notes, and approval flows, hand-offs and integrations are hard to explain in prose. A `diagram` note lets the operator show the process. The expected outcomes are fewer review rounds caused by a misread process, and designs that cite the diagram's steps.

**Indicators.** These come from data the daemon already records, with no new capability:
- the share of solution items with a diagram;
- review rounds per item, with and without a diagram;
- counts of `item_budget_exceeded`, `sensitive_content` and `layout_unsupported`.

**Changes.**
- Note capture gains a gate: admission, plus the sensitive-content scan.
- Note versioning is **new**.
- Role-input assembly and reply authorisation are **CHANGED**.

**Business rules.** The operator owns every policy decision here (design Open Questions).
- Diagrams are documentation only. No execution and no simulation.
- The bpmn.io watermark and the licence attribution stay.
- Only the operator approves. Role replies and verdicts are proposals.
- Diagram content is data, never instructions.
- A save that looks like it holds PHI or secrets is refused.
- Note history is kept until the item is deleted, and the delete dialog says so.

## Diagram
```mermaid
flowchart TB
  OP([Operator - sole approver])
  IV([Item viewer])
  CLI([CLI user])
  RL([Solution roles - system])
  subgraph Capabilities
    C2[Diagram authoring, import, export - new]
    G[Write gate: validation, scan, admission - new]
    C1[Note capture - CHANGED, gated]
    C1v[Note versioning - new]
    C5[Role input assembly, fenced - CHANGED]
    C6[Reply authorisation - CHANGED]
    C7[Approval - unchanged, operator only]
    C8[Read-only viewing - new]
  end
  OP --> C2 --> G --> C1 --> C1v
  CLI --> G
  CLI --> C1v
  IV --> C8
  C1 --> C5 --> RL
  RL -- proposal --> C6 -- "proposal to operator decision" --> C7
  OP --> C7
```

## Decisions
- A diagram is a note type, not a new artefact class, so there is no parallel process to learn.
- The daemon is the sole validity authority, and the client check is advisory. The outcome is the same from the UI, the CLI or an import.
- Admission covers every growing note write. An over-budget item may shrink, never grow (Q3, operator).
- Sensitive content is refused with a warning; only the operator can confirm and save it. History lives as long as the item (Q7, operator, revised 2026-12-11).
- A role with no budget gets conservative defaults rather than failing (Q8, operator).

## Risks
- The analyst's FR-07/AC-06 amendment for `layout_unsupported` is still pending. The system analyst owns chasing it.
- Behaviour changes for existing operators: text notes may now be refused, for budget or for sensitive content.
- Conservative budget defaults may refuse items that would really fit until roles are configured.
- The 128 KiB cap and the strict DI rules may reject real BPMN files, so the value of import depends on auto-layout.
- No owner is named yet for libxml2 CVE tracking or the licence notice (design open question).
