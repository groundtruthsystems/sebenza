# Application Architecture — Shared diagram space

[Back to the design](./design.md)

## Narrative

A new `DiagramSpaceService` in `common` stores whole diagrams through `JsonDirStore`, a helper
extracted from `diagram_library_store.rs` (folder, lock, atomic write, symlink refusal, bounded
read). It applies a note's checks by calling what `inbox_service.rs` calls: `BpmnValidator`,
`note_scan_findings` and the caps in `note_codec.rs`. Title, description and tags follow the component
library's field rules, whose helpers in `diagram_component.rs` it reuses.
`diagram_routes.rs` serves `/api/diagrams` with the access and audit pattern of `library_routes.rs`.

The UML canvas, `DiagramEditor`, already takes its save from outside, so a `SharedUmlEditor` sits
beside `UmlNoteEditor`, which does not change. `BpmnEditor` owns its save, so it is instead handed a
`DiagramSave` object and a `check(xml)` function: a note wrapper builds them from today's
`useNoteSave` and `validateInboxDiagram`, a shared wrapper from `/api/diagrams`.

Import reads one diagram, then adds it with the existing `useNoteWrite`, so conflicts, sensitive-text
confirmation, budgets and BPMN refusals behave as for any note. The CLI uses the same two routes.

## Diagram

```mermaid
flowchart LR
  subgraph fe[Dashboard]
    page[DiagramsPage at /inbox/diagrams]
    picker[ImportDiagramPicker in NoteAdder]
    editors[DiagramEditor and BpmnEditor]
    noteSave[note wrappers]
    sharedSave[shared wrappers]
    write[useNoteWrite]
  end
  subgraph cli[sebenza-cli]
    cmd[diagrams.rs]
  end
  subgraph srv[sebenza-server]
    dr[diagram_routes.rs]
    ir[inbox_routes.rs - unchanged API]
  end
  subgraph common[common]
    ds[DiagramSpaceService]
    rules[BpmnValidator, content_scan, note_codec]
    inbox[InboxService]
    store[JsonDirStore]
    lib[LibraryStore]
  end
  page --> editors
  noteSave --> editors
  sharedSave --> editors
  sharedSave --> dr
  noteSave --> write --> ir
  picker -- read by id --> dr
  picker -- add note --> write
  cmd --> dr
  cmd -- import --> ir
  dr --> ds --> rules
  ir --> inbox --> rules
  ds --> store --> disk[(~/.ai/sebenza/diagrams)]
  lib --> store
```

## API

"Read" checks `Host` and `Origin` and needs no token. "Operator" needs the operator sign-in.
"Control" needs the control token (see the [security architecture](./security-architecture.md)).

| Route | Access | Request | Success | Refusals |
|---|---|---|---|---|
| `GET /api/diagrams` | read | — | `{entries, unreadable}`; entries have no body or revision | 403, 500 `diagrams_unavailable` |
| `GET /api/diagrams/{id}` | read | — | the diagram with its body and revision | 400, 403, 404 `diagram_not_found`, 500 |
| `POST /api/diagrams` | operator | `type, title, body, description?, tags?, confirmSensitive?` | 201, the diagram | 401, 403, 400, 413 `too_large`, 422 `invalid_diagram`, `sensitive_content` or a BPMN code, 409 `space_full`, 500 |
| `PUT /api/diagrams/{id}` | operator | the same plus `expectedRevision` | 200, the diagram | as POST but `space_full`; 404; 409 `stale_revision` with the whole diagram as `current` |
| `DELETE /api/diagrams/{id}?expectedRevision=` | operator | — | 204 | 400, 401, 403, 404, 409 `stale_revision` |
| `POST /api/diagrams/validate` | control | `xml` | `{ok: true}` | 401, 403, 413, 422 BPMN code or `sensitive_content` |

## CLI

Reading needs no sign-in; `put` and `delete` need `sebenza-cli login`. A refusal exits
non-zero and prints its code. Nothing is retried, except that `--confirm-sensitive` resends once after
`sensitive_content`.

| Command | Behaviour |
|---|---|
| `diagrams list [--json]` | Id, type, title and tags of each diagram, and unusable files |
| `diagrams get <id> [--json]` | One diagram. `--json` is the form `put` reads |
| `diagrams put <file.json> [--id <id>] [--expected-revision R] [--confirm-sensitive]` | Without `--id`, always creates. With it, replaces that diagram at `R`, or at the file's own `revision`. Only `type`, `title`, `description`, `tags` and `body` are sent |
| `diagrams delete <id> --expected-revision R` | Deletes it |
| `diagrams import <id> <item-id> [--title T] [--confirm-sensitive]` | Reads the diagram and the item's note list, then adds the note |

To duplicate, `put` the output of `get --json`. To save a note to shared, `put` that note's object from
`sebenza-cli inbox notes`.

## Changes to Existing Code

| Where | Change |
|---|---|
| `diagram_library_store.rs` | Folder, lock, atomic write and symlink checks move to `JsonDirStore`, which takes the size cap and decoder and adds reading one file and listing names |
| `diagram_component.rs` | The private length, one-line, multi-line and tag checks become shared helpers |
| `library_routes.rs` | `Write`, which checks the operator and audits the outcome, becomes generic over the error |
| `inbox_routes.rs` | `validate_blocking`, `rejection_error` and `check` become visible to `diagram_routes.rs` |
| `BpmnEditor.tsx` | The default export stays the note editor with today's props, so its tests and chunk do not change; a named export takes `DiagramSave` and `check` |
| `api.ts`, `noteWrites.ts` | A 409 `solution_closed` becomes a refusal instead of "notes changed", using the existing `isSolutionClosed` |
| `refusals.ts` | Wording for the new codes. The shared wrappers pass their own `consequence` text to `SensitiveConfirm` |

## Decisions

- `DiagramSave` carries busy, changed, the description and tags fields, clear, save (which says whether it stored) and notices (given the editor's keep, load and stored callbacks), so an edit to the fields alone can be saved and is never dropped.
- `inbox_service.rs` stays untouched: its checks are thin calls to shared functions, not worth moving.
- The service checks the body cap first (413), then gathers scan hits from every field and refuses once, naming each; BPMN is validated in report mode, which returns scan hits instead of stopping at them.
- Import and Save to shared are disabled on a closed solution by the disabled `fieldset` already around the notes.
- Duplicate is a create made by the client; there is no duplicate or import route.

## Risks

- The extractions above touch working paths; each lands alone, with its existing tests unchanged.
- A tab opened before a solution closed still offers Import; the refusal says the solution is closed.
- An autosave just before import can make the first attempt stale; the picker stays open with the reloaded list, and the operator presses Import again.
- The editors load as separate chunks; the shared wrappers must load the same way or the core bundle grows.
- A diagram the space accepts can still exceed an item's budget; the preview cannot predict it.
