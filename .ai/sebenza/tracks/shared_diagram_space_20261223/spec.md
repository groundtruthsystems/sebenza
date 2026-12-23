# Spec — Shared diagram space

Refines [design.md](./design.md), its architecture documents and [test-plan.md](./test-plan.md). The
routes, fields, limits, CLI commands and code changes set there are binding.

## Overview

A diagram can only be drawn inside an inbox item today. This track adds one inventory of whole UML and
BPMN diagrams per daemon, with a dashboard page and `sebenza-cli diagrams`. A diagram is drawn once
and imported into any item or solution as an independent note.

## Functional Requirements

**Storage and API**
- FR-01: The daemon stores one JSON file per shared diagram with the fields, limits and file rules in the data architecture.
- FR-02: Unusable files are listed with a reason, answer 404 by id, and are never changed.
- FR-03: `/api/diagrams` serves list, get, create, update, delete and validate as in the API table.
- FR-04: Update and delete require the current revision; a stale one is refused with the current diagram.
- FR-05: Every save scans title, description, tags and body, and names every field with a hit; only the operator can confirm.
- FR-06: Create, update and delete need the operator, checked before the body or store is read; writes and refusals are audited without content.

**Diagrams page**
- FR-07: `/inbox/diagrams`, reached from the rail, lists diagrams with search over title, description and tags, a type filter and a preview.
- FR-08: The operator creates and edits UML and BPMN diagrams there, with title, description and tags.
- FR-09: Changing only the description or tags can be saved, and closing asks before discarding it.
- FR-10: Every refused save keeps the canvas; a stale save offers Load theirs and Keep mine, and a deleted diagram offers save as new.
- FR-11: A `.bpmn` file can be loaded into the shared BPMN editor after the same checks as in a note.
- FR-12: Duplicate creates a copy titled "… (copy)"; delete asks first and leaves imported notes alone.

**Import and Save to shared**
- FR-13: Import diagram, beside New diagram, adds the chosen diagram last as a note with only its type, title and body.
- FR-14: A refused import shows the reason and keeps the picker open; changed notes are reloaded first.
- FR-15: Save to shared on a UML or BPMN note previews it, takes title, description and tags, and always creates a new entry.
- FR-16: Both actions are disabled on a closed solution, and a stale tab is told that the solution is closed.

**CLI**
- FR-17: `sebenza-cli diagrams list|get|put|delete|import` behave as in the CLI table.
- FR-18: CLI output labels stored text as data and fences description and body.
- FR-19: A reply without the expected status and JSON is a failure, never a success.

## Non-Functional Requirements

- NFR-01: Listing 500 maximum-size files takes at most 1 second in a release build with a warm cache; a miss is raised with the operator.
- NFR-02: Editors, Mermaid and BPMN libraries stay out of the core bundle.
- NFR-03: Moves of existing code (phase 1 and the BPMN save) keep behaviour, with existing test files unedited. Later tasks may add the new service to test fixtures, extend the rail and static tests, and narrow the note card's "no save button" assertion.
- NFR-04: No new crates, npm packages or settings.
- NFR-05: Previews load nothing from remote addresses and use only the guarded viewers.

## Acceptance Criteria

- AC-01 (FR-01, FR-02): Diagrams are stored, limited and listed as specified, beside unusable files — TS-01, TS-05, TS-06, TS-09, TS-40, TS-42.
- AC-02 (FR-03, FR-06): Every route answers as in the API table, to the right callers only — TS-32, TS-33, TS-34, TS-39, TS-43.
- AC-03 (FR-04, FR-10): No stale save or delete is silent, and no refusal loses work — TS-04, TS-11, TS-12, TS-16.
- AC-04 (FR-05): Sensitive text is refused until the operator confirms — TS-03, TS-24.
- AC-05 (FR-07, FR-08, FR-09): Both diagram types can be drawn, found, previewed and edited — TS-02, TS-07, TS-08, TS-10, TS-46, TS-47.
- AC-06 (FR-11): A valid `.bpmn` file loads and saves; a refused one changes nothing — TS-41.
- AC-07 (FR-12): Duplicate and delete touch only what they should — TS-13, TS-14, TS-15.
- AC-08 (FR-13): Imports into two solutions stay unchanged when the original is edited or deleted — TS-17, TS-18, TS-19, TS-25, TS-26, TS-46.
- AC-09 (FR-14, FR-16): A refused import says why and can be tried again — TS-20, TS-21, TS-22, TS-23.
- AC-10 (FR-15): A note's diagram joins the inventory and the note is unchanged — TS-27, TS-28.
- AC-11 (FR-17, FR-18, FR-19): The CLI matches the dashboard and never claims a false success — TS-29, TS-30, TS-31, TS-35, TS-48.
- AC-12 (NFR-01 to NFR-05): Speed, bundle, existing behaviour and preview safety hold — TS-36, TS-37, TS-38, TS-44, TS-45, TS-47.

## Out of Scope

- Folders, version history and undelete.
- A model repository with elements shared across diagrams.
- Sync between machines.
- A record on a note of the diagram it came from.
- Save to shared on a closed solution.
