# Business Architecture — UML diagrams and component library

[Design](./design.md)

## Narrative

The operator needs item diagrams that say what a system does and where it runs, in notation that readers and role agents can rely on. Generic flowchart shapes do not, and every diagram redeclares the same actors, systems and nodes.

Two abilities are added: drawing UML activity and deployment diagrams, and keeping a shared vocabulary of components across all solutions.

The process changes from "draw from scratch" to "search, place, and save what is worth reusing". One new, optional duty appears, curating the library: fixing, updating and removing entries. It falls to the operator, who is also accountable for each diagram. No new human roles are needed. Role agents benefit as readers: consistent names and UML types make notes less ambiguous to design and review from.

Value: less repeated declaration, consistent naming across solutions, and diagrams usable as design records.

Success checks: a component saved once can be found and placed on any solution's activity or deployment diagram without retyping; no diagram changes unless the operator changes it; a saved note reopens with every element intact; its text names lanes and UML types; the same library actions work from `sebenza-cli`.

## Diagram

```mermaid
flowchart LR
  op([Operator])
  subgraph Model["Model a solution"]
    draw["Draw activity or deployment diagram<br/>(new)"]
    place["Search and place component<br/>(new)"]
    update["Review library update per diagram<br/>(new)"]
  end
  subgraph Curate["Curate shared vocabulary"]
    save["Save element as component<br/>(new)"]
    lib[("Component library<br/>all solutions")]
    tidy["Edit or delete entry<br/>(new)"]
  end
  read["Design and review from notes<br/>(CHANGED: UML readable)"]
  op --> draw --> place
  draw --> save --> lib
  lib --> place
  op --> tidy --> lib
  lib -->|entry changed| update
  draw --> read
  update --> read
```

## Decisions

- **Naming:** a component name is unique per UML type across the library; results show the saved type, and saving a name that exists under another type gives a notice, because one component already serves both diagrams.
- **Ownership:** the operator alone curates the library; it belongs to no solution, and role agents do not change it, so closing or removing a solution leaves it intact.
- **Reuse:** saving is deliberate and placing makes a linked copy of one element, so each diagram stays a complete record even without the library.
- **Updates:** a library edit is only offered, and the operator accepts or declines it in each diagram, so approved work never shifts silently; closed solutions offer neither updates nor saving.
- **Deletion:** deleting an entry is never blocked by its use and never removes placed copies; they show as unlinked.

## Risks

- The library goes unused if saving or finding costs more than retyping; both must be quick from the canvas.
- Shared entries can carry one solution's confidential or patient details into others; components should describe reusable things only, with the same sensitive-content check as notes.
- Near-duplicate entries (spelling variants) dilute the vocabulary; search and the name warning are the only guard.
- Copies drift when updates are declined or unnoticed, since updates surface only where a diagram is opened; accepted for one operator.
- Existing Mermaid and BPMN notes gain nothing automatically, so consistency arrives only as diagrams are drawn or redrawn.
