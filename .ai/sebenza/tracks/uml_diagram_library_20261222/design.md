# Design — UML diagrams and component library

Track `uml_diagram_library_20261222`. Architecture: see the `## Architecture` index below.

## Overview

"New diagram" on an inbox or solution item opens only a BPMN editor. A separate canvas for Mermaid diagrams, reached from the toolbar of any Markdown note, has only generic flowchart shapes. This feature adds two UML diagram kinds, **activity** (with swimlanes) and **deployment**, as notes on an item. It also adds one **component library**, shared by all solutions (user decision): save an element such as a "Sangoma" swimlane once, then search for it and place it on any activity or deployment diagram. Placed components are copies with a link, so a library edit never silently changes a diagram. BPMN notes are unchanged.

## Glossary

| Term | Meaning |
|---|---|
| Item | An inbox entry; a solution is an item that holds cross-project requirements and design. |
| Note | One typed section of an item's body (`general`, `diagram`, ...). `diagram` means BPMN XML. |
| UML note | New note type `uml`: Mermaid text plus `%% sebenza:` comments holding positions, properties and component links. It holds an activity, deployment, class, flowchart, state, entity-relationship, use-case or sequence diagram. |
| Source mode | The canvas is unavailable and the diagram's text is edited directly, saved exactly as typed. |
| Component | A library entry (the UML element of that name is written "UML component"): name, UML type, stereotype, description, tags, properties. |
| Placed copy | A diagram element made from a component. It stores its own values, the component id and a hash of the values it was copied from. |
| Role agent | An AI agent the daemon runs on a solution; it reads notes as text. |
| Worktree agent | A coding agent in a git worktree created ("converted") from an item. It gets the item's notes as `inbox-notes.json`, read through the skill script `inbox.py`. |

## Actors

- **Operator**: person; draws diagrams and curates the library.
- **Role agent** and **worktree agent**: systems; read UML notes as text.

## Use Cases

| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Operator | Clicks "New diagram" on an item | 1. Pick UML activity 2. Add lanes, actions, decisions, forks and other UML elements, with properties where useful 3. Connect with control or object flows 4. Save as a `uml` note | request: "full uml components" |
| UC-01a | Operator | Picks another kind | 1'. BPMN opens today's editor; class, flowchart, state, entity-relationship, use-case and sequence open the canvas and save as `uml` | plan |
| UC-01b | Operator | Moves an element between lanes | 2'. The element belongs to the lane it is dropped in; moving a lane moves its contents | _(assumption)_ |
| UC-01c | Operator | Note changed elsewhere, sensitive content found, or note too large | 4'. Conflict, confirmation or refusal shown; canvas kept | plan |
| UC-02 | Operator | Needs a deployment view | 1. Pick UML deployment 2. Nest artifacts and components in nodes, devices or environments 3. Connect with communication paths, deploy or dependency links 4. Save | request: "same for deployment diagrams" |
| UC-03 | Operator | Opens a saved UML note | 1. Note shows the drawn diagram read-only 2. Edit reopens every element as saved | plan |
| UC-03a | Operator | Text was hand-edited beyond what the canvas supports | 1'. Mermaid rendering shown; source editing only; text never rewritten | existing editor behaviour |
| UC-04 | Operator | Wants to reuse an element | 1. Select it 2. Save to library 3. Confirm name, description, tags and properties 4. Placed element is now linked | request: "save that as an instance" |
| UC-04a | Operator | Name already used for that UML type | 3'. Warned; use the existing component (its values replace the element's, shown first) or choose another name. Also told when the name exists under another type | _(assumption)_ |
| UC-05 | Operator | Drawing a diagram | 1. Search the library by name, tag or type; each result shows its saved type 2. Click or drag a result 3. A linked copy lands on the canvas | request: "search for instances" |
| UC-05a | Operator | Component's type differs from what the diagram allows | 2'. Placed as the mapped type, e.g. swimlane becomes deployment node; types with no mapping are not offered | _(assumption)_ |
| UC-06 | Operator | A placed component's library entry changed | 1. Element marked "update available" 2. See what differs 3. Accept, or keep the copy | plan |
| UC-06a | Operator | Entry was deleted | 1'. Copy stays; shown as unlinked | plan |
| UC-07 | Operator | Library needs tidying | 1. Browse the library 2. Edit or delete an entry 3. A stale edit is refused and reloaded | plan |
| UC-08 | Operator | Works from the terminal | 1. `sebenza-cli diagram-library list, get, put, delete` 2. Same checks as the dashboard | workflow: CLI parity |
| UC-07a | Operator | Solution is closed (read-only) | 1'. Its diagrams show no update markers and offer no save to library; the library itself stays editable | _(assumption)_ |
| UC-09 | Role or worktree agent | Runs on an item with UML notes | 1. Receives the Mermaid text, with lanes as named groups and UML types readable | product: agents read notes |

Approximates a UML use-case diagram.

```mermaid
flowchart LR
  op([Operator])
  role([Role or worktree agent - system])
  op --> UC01[UC-01 Draw activity diagram]
  op --> UC02[UC-02 Draw deployment diagram]
  op --> UC03[UC-03 View and reopen UML note]
  op --> UC04[UC-04 Save element to library]
  op --> UC05[UC-05 Search and place component]
  op --> UC06[UC-06 Accept library update]
  op --> UC07[UC-07 Manage library]
  op --> UC08[UC-08 Use library from CLI]
  role --> UC09[UC-09 Read UML note as text]
  UC01 -.-> UC01a[UC-01a Other kind picked]
  UC01 -.-> UC01b[UC-01b Move between lanes]
  UC01 -.-> UC01c[UC-01c Save refused or needs confirming]
  UC03 -.-> UC03a[UC-03a Unsupported source]
  UC04 -.-> UC04a[UC-04a Name in use]
  UC05 -.-> UC05a[UC-05a Mapped type]
  UC06 -.-> UC06a[UC-06a Entry deleted]
  UC07 -.-> UC07a[UC-07a Solution closed]
```

## Activity

Save, place and update a component (UC-04 to UC-06).

```mermaid
flowchart TD
  a[Select element] --> b[Save to library]
  b --> c{Name used for this type?}
  c -- yes --> d[Use existing or rename] --> c
  c -- no --> e[Component stored, element linked]
  e --> f[Search in another diagram] --> g[Place linked copy]
  g --> h{Library entry changed later?}
  h -- no --> i[Copy unchanged]
  h -- edited --> j[Show update available] --> k{Accept?}
  k -- yes --> l[Copy takes the new values]
  k -- no --> i
  h -- deleted --> m[Copy stays, shown as unlinked]
```

## Class

```mermaid
classDiagram
  class DiagramNote {
    type: uml
    title: String
    body: MermaidText
  }
  class PlacedElement {
    umlType: String
    label: String
    stereotype: String
    properties: Map
    componentId: String?
    valuesRevision: String?
  }
  class LibraryComponent {
    id: String
    revision: String
    valuesRevision: String
    name: String
    umlType: String
    stereotype: String
    description: String
    tags: String[]
    properties: Map
  }
  DiagramNote "1" *-- "*" PlacedElement
  PlacedElement "*" ..> "0..1" LibraryComponent : copied from
  PlacedElement "0..1" *-- "*" PlacedElement : lane or node contains
```

The library's `revision` and `valuesRevision` are computed on read, not stored. A component's `name` becomes the element's `label`.

## Component

```mermaid
flowchart LR
  subgraph Browser
    notes[NotesPanel] --> picker[Diagram kind picker]
    picker --> bpmn[BPMN editor - unchanged]
    picker --> canvas[DiagramEditor + UML kinds]
    notes --> viewer[Read-only UML canvas]
    canvas --> panel[Library panel]
  end
  cli[sebenza-cli]
  subgraph Daemon
    nr[Inbox note routes]
    lr[Library routes - new]
  end
  canvas -- HTTP --> nr --> inbox[(Inbox store)]
  panel -- HTTP --> lr --> lib[("~/.ai/sebenza/diagram-library")]
  cli -- HTTP --> lr
```

## Architecture

| Domain | Document | In scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | In scope |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | In scope |
| Security | [security-architecture.md](./security-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | In scope |

## Impact Analysis

- `frontend/src/lib/diagram/`: `model.ts` (existing "Flowchart / activity" retitled "Flowchart"), `ops.ts`, `layout.ts`, `nodes.tsx`, `edges.tsx`, `GraphCanvas.tsx`, `Inspector.tsx`, `DiagramEditor.tsx` gain the UML kinds, containment and read-only mode.
- `frontend/src/lib/diagram/mermaid/`: new `activity.ts` and `deployment.ts`; `text.ts` stops dropping unknown `%% sebenza:` lines.
- New `UmlNoteEditor`, `UmlViewer`, `LibraryPanel`, `componentStatus`; `DiagramEditor` gains props for its host; `ConflictNotice` moves out of `BpmnEditor.tsx`.
- `NotesPanel.tsx`, `CoordinatorTab.tsx`, `RequestFullscreen.tsx`, `NoteVersions.tsx`: show `uml` notes.
- `api-contract` and `api.ts`: library routes.
- `crates/common`: `note_codec.rs` and `inbox_service.rs` (`uml` type, cap, decoded note scan); `brief.rs` is unchanged, as `uml` uses the ordinary text fence; new library service and store.
- `crates/sebenza-server`: `route_table.rs`, new `library_routes.rs`.
- `crates/sebenza-cli`: new `diagram-library`; `inbox diagram get|put` accept `uml`.
- `skills/scripts/inbox.py`: higher note limits.
- `tech-stack.md`, `README.md`, `Cargo.toml` (`rust-version`): Rust 1.89 minimum.

## Open Questions for Refinement

- Should one component hold a group, such as a node with its nested artifacts? _(assumed no: one element each)_
- Should library components later be usable in BPMN diagrams? _(assumed not in this track)_
- Should a kept (declined) update be offered again? _(assumed only after the entry changes again)_
- Is an undo for deleted components needed? _(assumed no)_
