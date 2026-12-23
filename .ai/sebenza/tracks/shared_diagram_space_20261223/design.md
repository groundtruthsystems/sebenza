# Design — Shared diagram space

## Overview

A diagram can only be drawn inside an inbox item today, as one of its notes. This feature adds a
**shared diagram space**: one inventory of whole diagrams per Sebenza daemon, with its own page and
`sebenza-cli diagrams` commands. A diagram is drawn once, then **imported** into any inbox item or
solution as an ordinary note. An import is an independent copy, so later edits to the shared diagram
never change work already in design or build.

It holds the two kinds notes already accept: UML as Mermaid text (`uml`) and BPMN 2.0 (`diagram`).
It is separate from the **component library**, which holds single reusable elements.

Not included: folders, version history, undelete, a model repository with shared elements, and sync
between machines.

| Term | Meaning here |
|---|---|
| Inbox item | A piece of work written down before any worktree exists. It holds an ordered list of **notes**, some of them diagrams |
| Solution | An inbox item that has been accepted for design. It is the same item with the same notes; once closed, its notes cannot change |
| Notes changed | Adding a note sends a hash of the note list as last read. If anyone, or the inbox's own autosave, has changed the list since, the daemon refuses with a conflict |
| Size budget | All of an item's notes together must fit in the prompt its design agents receive; a note that would not fit is refused |
| Component library | Saved single elements, such as a swimlane. A placed copy is marked "update" when its component has changed and "unlinked" when it is gone |
| Outline | The feature outline the operator approved on 2026-12-23, cited in the use case table by its section or step; this design restates all of it |

## Actors

- **Operator** (person): draws, organises and imports diagrams, in the dashboard or the CLI.
- **Worktree agent** (system): may list and read shared diagrams through the CLI, and import one into an item, since it can already add notes. It is refused any change to a shared diagram.

## Use Cases

| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Operator | Wants a diagram that belongs to no item yet | 1. Open Diagrams 2. New diagram, pick a type 3. Draw, add title, description, tags 4. Save 5. It is listed | Outline: Outcome |
| UC-01a | Operator | The text looks sensitive | 4'. Save is refused, naming the fields; confirm or edit | Outline: Rules |
| UC-01b | Operator | BPMN is invalid, or a body is over 128 KiB | 4'. Save is refused with the reason; the canvas is kept | Outline: Rules |
| UC-01c | Operator | Has a `.bpmn` file from another tool | 3'. Load the file into the canvas, then save; it is checked first, as in a note, and a refusal keeps the canvas | Outline: API |
| UC-02 | Operator | Looks for a diagram | 1. Open Diagrams 2. Search title, description or tags; filter by type 3. Select one 4. See its preview | Outline: Outcome |
| UC-02a | Operator | A stored file cannot be read | 2'. It is listed as unusable with a reason; the rest still work | _(assumption)_ |
| UC-03 | Operator | Changes a shared diagram | 1. Select it 2. Edit canvas or details 3. Save over the revision that was opened | Outline: Outcome |
| UC-03a | Operator | It changed since it was opened | 3'. Save is refused; choose Load theirs or Keep mine | Outline: Rules |
| UC-03b | Operator | It was deleted since it was opened | 3'. Save is refused; the canvas is kept and can be saved as a new diagram | _(assumption)_ |
| UC-04 | Operator | Wants a variant | 1. Select it 2. Duplicate 3. A copy titled "… (copy)" opens for editing | Outline: Outcome |
| UC-05 | Operator | No longer needs it | 1. Delete 2. Confirm 3. It is gone; imported copies stay | Outline: Not included |
| UC-06 | Operator | Needs a shared diagram in an item or solution | 1. In the item's notes, choose Import diagram, beside New diagram 2. Search and preview 3. Adjust the note title 4. Import 5. A note of the same type is added last | Outline: Import |
| UC-06a | Operator | The item's notes changed, or the copy exceeds its size budget | 4'. Refused with the reason; the picker stays open | Outline: Import |
| UC-06b | Operator | The diagram looks sensitive | 4'. Confirm again for this item, or cancel | Outline: Import |
| UC-07 | Operator | An item's diagram is worth reusing | 1. Save to shared on the note 2. Check preview and title, add tags 3. Save; the note is unchanged | Outline: Save to shared |
| UC-08 | Operator | Works from a terminal | 1. `sebenza-cli diagrams list`, `get`, `put`, `delete` or `import` 2. Same rules and refusals as the dashboard. The [command table](./application-architecture.md#cli) shows how to duplicate and save a note to shared | Outline: CLI |
| UC-08a | Worktree agent | Runs `put` or `delete` without operator sign-in | 1'. The daemon refuses; nothing changes. `import` works, as adding a note does | Outline: API |

```mermaid
flowchart LR
  op([Operator])
  ag([Worktree agent - system])
  op --> UC01[UC-01 Create a shared diagram]
  op --> UC02[UC-02 Find and preview]
  op --> UC03[UC-03 Edit]
  op --> UC04[UC-04 Duplicate]
  op --> UC05[UC-05 Delete]
  op --> UC06[UC-06 Import into an item or solution]
  op --> UC07[UC-07 Save a note's diagram to shared]
  op --> UC08[UC-08 Use the CLI]
  ag --> UC08
```

This approximates a UML use-case diagram.

## Activity

Importing, the one flow that crosses from the shared space into an item:

```mermaid
flowchart TD
  a[Choose Import diagram] --> b[Search and preview]
  b --> c[Read the whole diagram]
  c --> d[Add it as a note through the existing notes API]
  d --> e{Accepted?}
  e -- yes --> f[Note added last, independent of the original]
  e -- notes changed --> g[Reload the notes, keep the picker open] --> b
  e -- looks sensitive --> h{Operator confirms?}
  h -- yes --> d
  h -- no --> b
  e -- invalid or over budget --> i[Show the reason] --> b
```

## Class

Not produced here: there is one new entity, shown in the [data architecture](./data-architecture.md).

## Component

Not produced here: see the [application architecture](./application-architecture.md).

## Architecture

| Domain | Document | Scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | In scope |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | In scope |
| Security | [security-architecture.md](./security-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | In scope |

## Impact Analysis

- `common`: a new store and service. The component library's file handling and field checks become shared helpers with no behaviour change.
- `sebenza-server`: new `/api/diagrams` routes, including a BPMN check that needs no inbox item.
- `sebenza-cli`: a new `diagrams` command group.
- Dashboard: a page at `/inbox/diagrams`, a rail icon, an import picker, and a Save to shared action.
- The BPMN editor saves only to notes today; where it saves becomes replaceable. The UML canvas already allows this.
- `inbox_service.rs` does not change: the new service calls the same shared checks.
- The note format, the notes API and what the component library does are unchanged.
- Docs: `README.md`, `CHANGE_LOG.md` and the `SECURITY.md` threat register.
- Added beyond the outline: agents may import into items; Keep mine can overwrite a newer version; at most 500 shared diagrams.

## Open Questions for Refinement

- Should an imported note later record which shared diagram it came from? Left out: the note format does not change.
- Is 500 shared diagrams enough? The figure bounds the worst-case listing (about 130 MiB read), not measured use.
- Should Save to shared work on a closed solution? Left out: a closed solution's notes stay fully disabled, as today.
