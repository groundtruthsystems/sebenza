# Spec — UML diagrams and component library

Refines [design.md](./design.md), its architecture documents and [test-plan.md](./test-plan.md). Formats, limits, routes and mappings live there and are binding.

## Overview

Items can hold UML activity diagrams, with swimlanes, and deployment diagrams, drawn with real UML elements. One library shared by all solutions stores reusable components, such as a "Sangoma" swimlane, which the operator searches for and places as linked copies. Library changes are offered to each diagram, never applied silently. BPMN notes and diagrams inside Markdown notes are unchanged.

## Functional Requirements

**Diagrams**
- FR-01: The canvas offers `activity` and `deployment` kinds with every element and connection in application-architecture.md.
- FR-02: Containment follows one rule for add, drag, inspector and parser; lanes never nest; moving a container moves its contents.
- FR-03: Activity auto-layout keeps each element inside its lane without overlaps, for `TB` and `LR`.
- FR-04: Saved text reopens with every element, connection, property, link and position unchanged, and Mermaid's own parser accepts it.
- FR-05: Unknown keys, kinds, type words or directions, newer formats and invalid lines open source mode; saved text is never rewritten unasked.
- FR-06: One validator enforces element limits when typing, placing, accepting and before saving.
- FR-07: Existing graph kinds serialize exactly as before; "Flowchart / activity" is retitled "Flowchart".

**Notes**
- FR-08: `uml` is a note type with a 128 KiB cap, stored and screened as text; the daemon never parses it.
- FR-09: The shared note scan reads text notes raw and decoded, on add, replace, any retype to `uml`, and history withholding.
- FR-10: "New diagram" offers activity, deployment, the existing kinds and BPMN; all but BPMN save as `uml`.
- FR-11: Saving handles conflict, sensitive content, size and prompt-budget refusals and an unreachable daemon, always keeping the canvas.
- FR-12: Every place that shows notes draws `uml` notes read-only, with strict Mermaid as fallback.
- FR-13: Diagrams inside Markdown notes keep today's kinds and get no library.
- FR-14: Worktree agents receive `uml` notes whole, up to 128 Ki characters each and 1 MiB together.

**Library**
- FR-15: The daemon stores one JSON file per component with the fields, limits, locking and unreadable-file handling in data-architecture.md.
- FR-16: Names are unique per UML type, ignoring case and spacing; `umlType` never changes.
- FR-17: Five `/api/diagram-library` routes behave as tabled; edits and deletes require the current revision.
- FR-18: Selected savable elements can be saved to the library and become linked; duplicate names offer "use existing" or rename.
- FR-19: The panel searches name, tag and type, shows the saved type, and places by click or drag under the type mapping.
- FR-20: Copies show current, update available, unlinked or unavailable; Accept shows replaced values first; Keep silences until the next change.
- FR-21: The panel edits and deletes entries; stale edits are refused and reloaded.
- FR-22: Closed solutions show no update markers and offer no accept or save to library.
- FR-23: `sebenza-cli diagram-library list|get|put|delete` matches the routes; `inbox diagram get|put` accept `uml` notes.

## Non-Functional Requirements

- NFR-01: Library writes need the operator token; reads pass `check_read`.
- NFR-02: Library writes and refusals are audited without component text.
- NFR-03: No user text can run script, form a Mermaid directive or pollute an object.
- NFR-04: Store access refuses traversal, symlinks and oversized input; modes are 0700 and 0600.
- NFR-05: The core bundle gains no static import of React Flow, dagre or Mermaid.
- NFR-06: The CLI reports a non-JSON library reply as unsupported.
- NFR-07: No new packages or crates; the Rust minimum is declared as 1.89.

## Acceptance Criteria

- AC-01 (FR-01, FR-04): Both UML kinds are drawn, saved and reopened intact. TS-01 to TS-06, TS-08, TS-67, TS-71
- AC-02 (FR-02, FR-03): Containment and lane layout hold. TS-07, TS-10, TS-11, TS-12
- AC-03 (FR-05, FR-06): Unsupported text is preserved and limits are enforced. TS-18, TS-19, TS-20, TS-23, TS-71
- AC-04 (FR-07): Existing kinds and BPMN are unchanged. TS-21, TS-22
- AC-05 (FR-08, FR-09, FR-11): Notes are capped, scanned and never lose work. TS-13, TS-14, TS-15, TS-68
- AC-06 (FR-10, FR-12, FR-13): Pickers and viewers behave as specified. TS-09, TS-16, TS-17, TS-70
- AC-07 (FR-14): Agents receive whole, labelled notes. TS-57, TS-58, TS-59
- AC-08 (FR-15, FR-16, FR-17): The store and routes keep their contract. TS-26, TS-40 to TS-45, TS-48, TS-52
- AC-09 (FR-18, FR-19): Save, search and place work without retyping. TS-24, TS-25, TS-27, TS-28, TS-30, TS-31, TS-66
- AC-10 (FR-20, FR-21, FR-22): Updates are per diagram and never silent. TS-32 to TS-39, TS-69
- AC-11 (FR-23, NFR-06): The CLI matches the dashboard. TS-53, TS-54, TS-55, TS-56
- AC-12 (NFR-01 to NFR-04): Security controls hold. TS-46, TS-47, TS-49, TS-50, TS-51, TS-60, TS-61
- AC-13 (NFR-05): The core bundle stays clean. TS-64
- AC-14 (all): "Sangoma" is reused across two solutions and both diagram kinds. TS-65

## Out of Scope

- Library components in BPMN diagrams or in diagrams inside Markdown notes.
- Components made of several elements.
- Undo or history for deleted components.
- Converting existing diagrams to UML.
- Fixing forgeable operator sessions (T-024).
