# Application Architecture — BPMN diagram notes ([design](./design.md))

## Narrative
All work lands in existing seams. No new store is added, and no process engine.

**Brief rendering moves into `common`.** `fence()` (the existing `system_agent/prompt.rs:39` version, moved; `code_view.rs` reuses it) and a pure `render_brief(fixed, notes)` move into `common`. `SolutionService` implements `BriefContext`, which supplies each role's non-note parts, and is injected at server start as an `Arc<dyn BriefContext + Send + Sync>` into `InboxService`. Construction without it fails. Contract: `fixed_parts` is called under the item lock, so it is read-only and calls no locked store method. `BriefAdmission` takes notes as input, so admission and dispatch render the same bytes. `fence()` keeps its behaviour for existing notes (TS-68 goldens). Diagrams use a reversible mode of the same helper: no trailing trim, and each `<` or `</` followed by zero or more `~` and then `untrusted-data` (any case) gains one more `~`. Unfencing removes one `~`, so every valid diagram, including one with fence text in a comment or CDATA, reaches each role byte-equal (handover §5). The role prompt states the rule.

**One transaction.** `InboxService` runs steps 0–3 outside the lock. It then calls `InboxStore::with_item_lock`, which does:
1. read the draft;
2. step 4, admission;
3. a durable `note_version` append (for a replace or a delete);
4. the draft write, through a new store method that is not locked.

Invariant: the item lock is never taken while the log lock is held. Dry-run runs the same step 4, with the same Q3 rule, against the current draft. Its candidate is a `diagram` with the replaced note's title, or, for a new note, with the widest valid title (120 four-byte characters; Q2 fixes the body, so no title is sent), so a passing dry-run means the save passes whatever title it carries. It is advisory: a rename, or another write in between, can still make the save refuse, and the editor keeps its state when that happens (UC-02a). It stores nothing.

**Every write path goes through it.** `add_note`, `update_note`, `delete_note`, `apply_proposal` and the whole-body `save_body` (`inbox_routes.rs:634`) all use this transaction. `save_body` diffs the notes, scans and validates only the changed ones, admits once against the final set, appends all versions, then writes the draft once. `force_write_body` is internal-only and gets the same guard.

**Errors.** The existing `ApiError` body `{error, code}` carries the reason (see Interfaces).

## Diagram
```mermaid
flowchart LR
  subgraph FE["frontend/src/lib"]
    NP["NotesPanel / InboxView"]
    DV["DiagramViewer - bpmn-js Viewer"]
    DE["DiagramEditor - Modeler, staging, auto-layout, export"]
    CT["api-contract + api.ts"]
  end
  CLI["sebenza-cli inbox.rs"]
  subgraph SRV["sebenza-server"]
    BL["body limit - note POST/PUT, validate"]
    RT["inbox_routes.rs"]
    SOL["SolutionService - implements BriefContext"]
    RR["role_runner - dispatch id, reply authorisation"]
  end
  subgraph COM["crates/common"]
    SVC["InboxService - pipeline + transaction"]
    BV["BpmnValidator"]
    BA["BriefAdmission + render_brief + fence"]
    NC["note_codec - diagram type"]
    ST["InboxStore - with_item_lock, events.jsonl"]
  end
  NP -- lazy import --> DV
  NP -- lazy import --> DE
  DE -- "HTTP JSON" --> CT
  CT -- HTTP --> BL
  CLI -- HTTP --> BL
  BL --> RT -- fn --> SVC
  SVC --> BV
  SVC --> BA
  SOL -. "BriefContext trait" .-> BA
  SVC -- "with_item_lock, durable append" --> ST
  SVC --> NC
  RT -- "GET versions (under item lock)" --> SVC
  RR -- "dispatch re-check" --> BA
  SOL -- "render_brief" --> BA
```

## Interfaces
| Route | Method | Body | Result |
|---|---|---|---|
| `/api/inbox/{id}/notes` | POST | existing shape, `type:"diagram"` | Unchanged response. Failures: 413 `too_large` while streaming; otherwise 422 `{error, code}`, where `code` is one of `too_large`, `dtd_forbidden`, `not_xml`, `schema_invalid`, `di_unsupported_plane`, `di_wrong_type`, `di_missing`, `di_dangling`, `sensitive_content` (Q7; carries `category` and `location`, never the matched text) or `item_budget_exceeded` (a role's token budget or prompt byte limit); 503 `brief_unavailable` or `no_brief_context` when admission cannot run. An optional `confirm_sensitive: true` saves despite a scan hit; it needs the operator token (`require_operator`), otherwise 403 `operator_required`. `schema_invalid` fills the existing `reasons` field with each error's line and namespace (model or BPMNDI) |
| `/api/inbox/{id}/notes/{nid}` | PUT | existing shape | As POST. A `note_version` event is appended (all note types) |
| `/api/inbox/{id}/notes/{nid}` | DELETE | existing | A final `note_version` is appended |
| `/api/inbox/{id}/notes/diagram/validate` | POST | exactly `{xml, replaces_note_id?}` | 200, or the same failures as a save: steps 0–3, then admission (step 4) in a save's order. A replace is admitted with the note's title, a new diagram with the widest valid title. Stores nothing |
| `/api/inbox/{id}/notes/{nid}/versions` | GET | none | `[{version, note_hash, sha256, at, caller, bytes, kind, duplicate}]` (`kind`: replaced or deleted; `bytes` derived from the body); works for deleted notes. Operator token only (`require_operator`) |
| `/api/inbox/{id}/notes/{nid}/versions/{n}` | GET | none | One earlier body, operator token only (`require_operator`); 404 if unknown |
| `/api/inbox/{id}/deleted-notes` | GET | none | `[{note_id, generation, title, deleted_at}]`, derived from each note's final `kind: deleted` version. Operator token only (`require_operator`) |

The dry-run keeps the approved path `/notes/diagram/validate`; it has one more segment than `/notes/{nid}`, and a route test pins that a legacy note with id `diagram` stays reachable. `/deleted-notes` sits outside `/notes/{nid}`. Ids may be reused, including the default `n1` recreated when the last note is deleted, so history is keyed by `(note_id, generation)`: a `deleted` version ends a generation. Version routes take `?generation=g`, defaulting to the current or latest one. Version reads take the item lock, so the log and draft come from one state. Version reads go through `InboxService` read methods. `BriefContext` is a thin adapter over the solution store, built before `InboxService`, so there is no `Arc` cycle.

## Decisions
- One transaction in `InboxService` is used by every write path, including `save_body` and `apply_proposal`.
- `fence()` and `render_brief` live in `common`, and the server supplies the non-note parts through `BriefContext`. There is one renderer, and no dependency cycle.
- Validation runs outside the lock. Only admission and the writes hold the item lock.
- Admission runs on any write that grows the brief. Deletes, reorders and shrinking edits skip it (Q3).
- Role-reply checks sit behind one `authorise_reply(dispatch, reply)` function, specified in the [security audit](./security-architecture.md#authorisation-audit-handover-26).

## Risks
- Moving `fence()` touches every role prompt. Golden tests must pin the bytes they produce today.
- Rendering every role's brief under the lock may be slow on large items. Measure it first.
- Diffing notes in `save_body` could mis-attribute a change when a note's id changes. The diff is keyed on note id.
- The note-route stream limit rises to about 264 KiB. The service still caps text notes at 16 KiB.
- Client and server plane rules may drift, so the client check stays advisory.
