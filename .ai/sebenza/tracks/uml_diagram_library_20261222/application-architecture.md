# Application Architecture — UML diagrams and component library

[Design](./design.md)

## Narrative

The *canvas* is our React Flow editor (`GraphCanvas`, inside `DiagramEditor`). It gains `activity` and `deployment` kinds: entries in `KIND_SPECS`, UML shapes and edges, and a serializer each, wrapping `flowchart.ts` as `usecase.ts` does, chosen by a *kind marker* (`%% sebenza:kind`).

`DiagramEditor` gains props so a host can supply a title field, notices, save label, busy state, offered kinds and the library. A new `UmlNoteEditor` uses them, saving through `useNoteWrite` and `SensitiveConfirm`; BPMN's private `ConflictNotice` is extracted and shared. Diagrams inside Markdown notes keep today's kinds and get no library. A lazy `UmlViewer` shows the canvas read-only, or Mermaid when it cannot parse or the kind is sequence.

The daemon gains a `DiagramLibraryService` (`common`) and routes, used by the canvas's `LibraryPanel` and the CLI. For notes, it only learns the `uml` type's 128 KiB cap; the shared note scan also reads entity codes decoded, and it never parses Mermaid.

Update detection runs in the browser: a pure function compares each placed copy's component id and values revision (see [data](./data-architecture.md)) with the library list, giving current, update available, unlinked or unavailable (unreadable entry). Viewer and editor mark it; only the editor accepts. A failed list load marks nothing.

## Diagram

```mermaid
flowchart LR
  subgraph Browser
    notes["NotesPanel: kind picker, UmlNoteCard"]
    bpmn["BpmnEditor (unchanged)"]
    umled["UmlNoteEditor (new)"]
    others["RequestFullscreen, CoordinatorTab"]
    viewer["UmlViewer (new, read-only)"]
    editor["DiagramEditor + GraphCanvas"]
    ser["mermaid/activity, deployment (new)"]
    panel["LibraryPanel (new)"]
    status["componentStatus (new, pure)"]
    write["useNoteWrite (reused)"]
  end
  cli["sebenza-cli diagram-library"]
  subgraph Daemon
    nr["Note routes (uml cap)"]
    lr["library_routes (new)"]
    svc["DiagramLibraryService (new)"]
    scan["content scan (reused)"]
  end
  lib[("diagram-library")]
  notes --> bpmn
  notes --> umled --> editor
  notes --> viewer
  others --> viewer
  viewer --> editor
  editor --> ser
  editor --> panel
  editor --> status
  viewer --> status
  umled --> write -- HTTP --> nr --> scan
  panel -- HTTP --> lr
  status -- "list via HTTP" --> lr
  cli -- HTTP --> lr --> svc --> lib
  svc --> scan
```

### Library routes

All are `Freeze::Open` in `route_table.rs` (a library change is not an item change) and are added to `api-contract` and `api.ts`. `Open` means they stay usable while a solution is closed. Reads use `check_read` (Host and Origin, no token); writes need the operator token ([security](./security-architecture.md)).

| Route | Success | Refusals |
|---|---|---|
| `GET /api/diagram-library` (all `entries`, plus `unreadable`; callers filter) | 200 | 403 bad Host or Origin |
| `GET /api/diagram-library/{id}` | 200 | 400 bad id, 404 `component_not_found` |
| `POST /api/diagram-library` | 201 | 400, 401 (no valid token), 403 `operator_required` (control token), 409 `name_taken` or `library_full`, 413, 422 `invalid_component` or `sensitive_content` |
| `PUT /api/diagram-library/{id}` with `expectedRevision` | 200 | as POST, plus 422 if `umlType` changes, 404, 409 `stale_revision` with the current entry |
| `DELETE /api/diagram-library/{id}?expectedRevision=` | 204 | 401/403, 404, 409 `stale_revision` |

Sensitive content is stored only when resent with `confirmSensitive`, as for notes.

### Component type mapping

| Library type | On activity | On deployment |
|---|---|---|
| swimlane | swimlane | node |
| node | swimlane | node |
| device, execution environment | swimlane | unchanged |
| action, object node, send signal, receive signal | unchanged | not offered |
| artifact, UML component, database, interface | not offered | unchanged |

Control glyphs (initial, activity final, flow final, decision, merge, fork, join) and notes cannot be saved. Accepting an update changes values, never the placed shape, and first shows each value it replaces, local edits included. "Use existing" on a duplicate name does the same: it shows, then replaces, the element's values and links it.

### UML in Mermaid text

Every element except a decision is labelled `«type» name` or `«type, stereotype» name`, the only record of both. A missing, unknown or shape-mismatched type opens source mode. In every user-typed label, `#`, `%`, `"`, `«` and `»` are written as Mermaid entity codes (`#35;`, `#37;`, `#quot;`, `#171;`, `#187;`) and decoded on read; stereotypes may not contain `«`, `»` or `,` on the canvas or in the library; layout, properties and component links travel in `%% sebenza:` comments (format: [data](./data-architecture.md)).

| Element | Type word | Mermaid shape |
|---|---|---|
| Swimlane | `swimlane` | `subgraph` |
| Node; device; execution environment | `node`; `device`; `environment` | `subgraph`, nested as contained |
| Action | `action` | rounded `( )` |
| Object node; artifact; UML component; interface | `object`; `artifact`; `component`; `interface` | box `[ ]` |
| Send; receive signal | `send`; `receive` | box; the canvas draws the UML pentagon |
| Database | `database` | cylinder `[( )]` |
| Initial; activity final; flow final | `initial`; `final`; `flow-final` | circle `(( ))` |
| Decision; merge | none; `merge` | diamond `{ }` |
| Fork; join | `fork`; `join` | box; the canvas draws a bar |
| Note | `note` | box, joined by `-.-` |

| Connection | Mermaid form |
|---|---|
| Control flow | `-->`, label is the guard, e.g. `[approved]` |
| Object flow | `-.->` labelled `«object»` or `«object» [guard]` |
| Communication path | `---`, labelled with its protocol |
| Deploy; dependency | `-.->` labelled `«deploy»`; `«use»` |

Diagram direction sets lane direction: `TB` vertical, `LR` horizontal. Activity and deployment offer only these two; any other opens source mode.

### Containment (anything may also sit outside a container)

| Container | May hold | May sit in |
|---|---|---|
| Swimlane | every activity element except a swimlane | top level only |
| Node, device, execution environment | each other, artifact, UML component, database, interface, note | top level or each other |

## Decisions

- Extend `GraphDoc` and `DiagramEditor`, not a second editor: undo, source tab, preview and fence editing come free.
- Containment is one pure `canContain(kind, parent, child)` rule, used by add, drag, inspector and parser.
- Every graph parser opens source mode for an unknown `sebenza:` key, or a `kind` value it does not know, so text is never silently rewritten.
- The daemon stores and screens the library but never reads diagrams; placing and update acceptance are client edits saved with the note.
- `sebenza-cli diagram-library list|get|put|delete` uses these routes; `put` POSTs without an id and PUTs with one. `inbox diagram get|put` accept `uml` notes: adding takes `--type uml` (default BPMN), replacing keeps the note's type.

## Risks

- `readMeta` accepts and discards unknown `%% sebenza:` lines today; unfixed, reopening a UML note can lose details.
- Dagre auto-layout does not keep lanes as parallel columns; activity diagrams need lane-aware layout.
- `GraphCanvas` changes (containment, read-only, drop) are shared by five existing graph kinds; regression-test them.
- A missed viewer call site shows raw Mermaid or unfenced markdown for `uml` notes.
- State-diagram shape names `start`/`end` trigger one-per-scope ids in `addNode`; activity shapes must use `initial`/`final`.
