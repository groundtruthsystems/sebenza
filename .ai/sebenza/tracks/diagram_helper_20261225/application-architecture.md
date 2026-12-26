# Application Architecture — Diagram chat helper

[Back to the design](./design.md)

## Narrative

One new server service, **diagram chat**, owns turns, grants, proposals and Apply. It runs the helper
through the existing role runner and saves only through `DiagramSpaceService`. The checks are pure
functions, run on reply and again on Apply. Terms are defined in the [design](./design.md#terms).

A turn works like the Coordinator's (`coordinator_turn` in `solution.rs`). The POST scans only the
message and the selected diagram, then returns. A background task copies the rest and runs the role
while the page polls.

When a new BPMN diagram has no layout, the page sends positions with Apply, from the existing
auto-layout. The daemon writes the layout XML, so the page cannot change the model. In a change to an
existing BPMN diagram, the helper must draw what it adds, and may not drop the layout.

Parts are worked out when a proposal is read. If its diagram has moved on by then, the proposal becomes
`stale` and shows no parts.

## Components

| Component | Where | Responsibility | Reuses |
|---|---|---|---|
| Chat routes | `sebenza-server/src/diagram_chat_routes.rs` (new) | HTTP, who may call, audit | `require_operator`, the `Write` request guard |
| Chat service | `sebenza-server/src/services/diagram_chat/` (new) | One turn at a time, copies, history, grants, proposal states, recovery | Coordinator turn and apply pattern, `note_scan_findings` |
| Reply parser | same folder, `reply.rs` | Size, strict JSON, limits, message redaction | `extract_json`, `likely_phi`, `redact_secrets` |
| Proposal checks | `common/src/diagram_change/` (new) | Edits, kind, parts, component writing, layout. Library entries are passed in | `BpmnValidator`, with a new mode that checks everything but layout |
| Mermaid reader | `common/src/mermaid/` (new) | Accepts exactly what the canvas accepts for activity and deployment | `frontend/.../mermaid/uml.ts` as reference, shared fixtures |
| Role | `role_runner/mod.rs`, `agent_stream.rs`, `skills/agents/diagram-helper.md` | Launch the helper, always with `claude`; emit the new launch flags; a second run function returns this role's parsed reply | `ToolPolicy`, `RoleJob.cwd` |
| Space, library | `diagram_space.rs`, `diagram_library.rs` | `create_with_id`, which fails if the id exists; read entries under the library lock | existing `locked` |
| Panel | `frontend/.../diagram/shared/` | Target, component and allow-changes pickers; chat as plain text; ticks; preview (which must report failure); grants; Apply; stays visible while an editor is open | `SharedPreview`, `staging.ts` `layout()` |
| CLI | `sebenza-cli/src/diagrams.rs` | `diagrams chat say` and `log` | existing operator login |

## Interfaces

**`/api/diagram-chat`.** "Web" is the operator's browser session; "operator" also allows an operator
logged in from the CLI. The control token that worktree agents hold is refused on every call.

| Call (who) | Body | Result | Refusals |
|---|---|---|---|
| `GET /` (operator) | none | messages, proposals with body, hash and parts, turn, provider, withheld items, grants | `operator_required`, as on every call |
| `POST /messages` (operator) | text, selectedId, targetIds; web only: componentIds, allowChanges (one diagram id, from selectedId or targetIds) | 202, message id | `turn_running`, `needs_grant`, `too_large`, `agent_refused` |
| `POST /grants` (web) | kind, id, revision, provider | grant | `turn_running`, `stale_grant` |
| `DELETE /grants/{id}` (web; works on ended grants too) | none | 204 | `turn_running` |
| `POST /proposals/{id}/apply` (web) | bodyHash, approvedChangeIds, confirmSensitive, confirmUnrequested; positions, only for BPMN without layout | diagram id, revision; a repeat returns the same | `not_pending`, `hash_mismatch`, `needs_layout`, `stale_revision`, `invalid`, `approval_required`, `unrequested_target`, `sensitive_content`, `component_changed`, `space_full` |
| `POST /proposals/{id}/ignore` (web) | none | proposal | `not_pending` |
| `DELETE /` (web) | none | 204 | `turn_running` |

| Rule | Detail |
|---|---|
| `needs_grant` | Stores nothing and returns `[{kind, id, title, revision, provider}]`. The page keeps the text, asks for each grant, and sends it again |
| Grant for a message | Has no item id; its revision is the SHA-256 of the text, so it fits only that text |
| `web_only` | Refuses a CLI login that calls a web-only route or sends a web-only field |
| `positions` | `{shapes: [{elementId, x, y, width, height, expanded}], edges: [{elementId, points: [{x, y}]}]}`, one entry per drawn element. Sent for any other proposal, it is refused as `invalid` |

**Helper reply**: one JSON object; unknown keys are refused.

| Field | Shape |
|---|---|
| `reply` | message text |
| `proposals[]`, change | `diagramId`, `edits[{find, replace}]`, `components[{elementId, componentId}]` |
| `proposals[]`, new | `new {type, title, body}`, `components[...]` |

**Checks on a reply, in order**

| # | Check | A failure affects |
|---|---|---|
| 1 | At most 4 MiB, then strict parse, with one retry that tells the helper what was wrong, as other roles have | whole turn |
| 2 | 10 proposals, 128 KiB per field, 512 KiB in total | whole turn |
| 3 | On `reply`: credentials and the daemon's own tokens are redacted; patient data replaces the message with a notice. A proposal holding a daemon token is refused | the message, or that proposal |
| 4 | Target was copied this turn; at most one change per diagram | that proposal |
| 5 | Remove the markers that split long lines in the copies; use LF line ends; each `find` matches once; no overlaps; result within 128 KiB | that proposal |
| 6 | Kind unchanged; no link written by the helper; component was copied this turn and suits the element; daemon writes values and link | that proposal |
| 7 | Activity, deployment: Mermaid reader accepts. Other UML: known header, no activity or deployment marker. BPMN: `BpmnValidator`, then layout rules: finite positive bounds, at least two points per edge, lanes inside pools, nodes inside their lane or pool, each element drawn once. A new diagram with one process, and no pools or lanes, may omit layout and is then checked without it | that proposal |
| 8 | List parts; flag sensitive text, unrequested target, unattached component; hash the body | none |

A proposal that fails a check is stored as `refused` with its reason and no body, and is never applied.

**Checks on Apply, in order**

| # | Check |
|---|---|
| 1 | Caller is the web operator; take the conversation lock |
| 2 | State is `pending`, hash matches |
| 3 | Target is at the recorded revision |
| 4 | If the BPMN has no layout, write it from the positions sent (`needs_layout` if none). Rerun step 7 and list the parts again |
| 5 | `approvedChangeIds` covers every changed or removed part and unattached component; `confirmUnrequested` covers an unrequested target. Allow-changes covers changes to that one diagram, never removals |
| 6 | Hold the library still; recheck each new link |
| 7 | Record `applying`, save, record `applied`, write the audit line. A save refusal returns it to `pending`, or `stale` if the diagram changed |

**How parts are compared**

| Kind | Part |
|---|---|
| Activity, deployment | Element by id; each property; the component link; connection by source, target and type (a reroute is one removal and one addition); all moves as one group |
| Other Mermaid | Line |
| BPMN | Model element or flow by id; shapes that only moved as one group; `incoming`/`outgoing` that agree with the flows are ignored |
| Any | A difference none of these explains is one "other text" part and needs approval |

## Diagram

```mermaid
sequenceDiagram
  actor Op as Operator
  participant P as Diagrams page
  participant C as Diagram chat service
  participant R as Role runner
  participant K as Proposal checks
  participant S as DiagramSpaceService
  Op->>P: message
  P->>C: POST /messages
  C->>C: scan message and selected diagram
  C-->>P: 202, or needs_grant
  C->>C: scan the rest, apply grants, write copies
  C->>R: run helper in the turn directory
  R-->>C: reply
  C->>K: check each proposal, list parts
  loop while the turn runs
    P->>C: GET /
  end
  Op->>P: tick parts, Apply
  P->>C: POST apply (hash, approvals, positions if needed)
  C->>K: write layout if needed, recheck, list parts again
  C->>C: record applying
  C->>S: update or create_with_id
  S-->>C: saved, or refused
  C->>C: record applied
  C-->>P: diagram id, revision
```

## Decisions

- Checks live in `common` as pure functions, so reply, Apply and hostile-reply tests share one path.
- Consent calls need the browser session, where the preview is; the CLI can only send and read messages.
- The helper always runs `claude`, as the handover chat does. Its model is the Coordinator's when that is also `claude`, otherwise the CLI's default. An optional setting overrides the model and time limit.
- A change never alters a diagram's title, description or tags.
- Component writing (activity and deployment only) edits only that element's own lines, so no Rust Mermaid writer is needed.

## Risks

- **R-1** The Rust and TypeScript Mermaid readers may drift apart; both run the same accept and reject fixtures.
- **R-2** An over-broad "ignore" rule in BPMN comparison would hide a change; the "other text" part is the backstop.
- **R-3** Auto-layout output may fail the layout rules, especially with sub-processes; that proposal then cannot be applied.
- **R-4** A `claude` version without the confinement flags must refuse the turn, never fall back to the older profile.
