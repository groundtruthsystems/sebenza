# Business Architecture — Shared diagram space

[Back to the design](./design.md)

## Narrative

The feature turns diagrams from one-off item notes into reusable assets of the operator's daemon. It
adds three capabilities: **keeping** an inventory of whole UML and BPMN diagrams, **reusing** one in
any inbox item or solution, and **promoting** a worthwhile note diagram into the inventory.

The value is less redrawing, more consistent inputs to design and build, and a place to model
something before any work item exists. The operator owns and curates every shared diagram; worktree
agents only read or import them.

The inventory is a starting point, not a live source of truth. Import takes a snapshot, so editing or
deleting a shared diagram never alters work already in design or build. To bring a change into an
item, the operator imports again and removes the older note.

It has worked if the operator can draw once and reuse across items and projects without copying text
by hand.

## Diagram

```mermaid
flowchart LR
  op([Operator]) --> draw[Draw a diagram]
  note[Diagram note on an item] -- Save to shared --> inv
  draw --> inv[(Shared diagram inventory)]
  inv --> find[Find and preview]
  find -- Import a copy --> item[Note on an inbox item or solution]
  item --> work[Design and build]
  inv -- read, or import a copy --> ag([Worktree agent])
```

## Decisions

- Every import is an independent copy, so work in flight stays stable.
- The inventory is the operator's to change; agents read it and are refused changes (limits in the [security architecture](./security-architecture.md)).
- Reuse runs both ways (import and Save to shared), so the inventory can grow from real work.
- Title, description, tags and a type filter organise it; titles may repeat, and Save to shared always adds a new entry.
- An import is an ordinary note write: it follows whatever rules the item's state already applies to notes.

## Risks

- A copy can fall behind the shared original with nothing to signal it.
- Without history or undelete, a mistaken overwrite or delete loses work unless a current copy exists.
- The inventory lives on one daemon; losing that host loses it unless it is backed up.
- Inconsistent titles and tags let near-duplicates pile up.
- Content specific to one project can be imported into another; the sensitive-text check cannot catch everything.
