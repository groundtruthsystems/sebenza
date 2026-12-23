# Spec — UML deployment diagrams

The deployment part of the design `uml_diagram_library_20261222` (worktree `sebenza-diagrams-rework`), built first and in its text format. That design's component library, activity diagrams, custom stereotypes, element properties and `uml` note type are not included. Unlike that design, the kind is offered for diagrams inside Markdown notes, so its scope and TS-70 need updating.

## Functional Requirements

- FR-01: The kind picker offers "Deployment diagram", on the canvas, in `TB` or `LR` direction.
- FR-02: Node, device and execution environment are containers and nest to any depth; artifact, component, database, interface and note go in them or at the top level.
- FR-03: Links are communication path (with protocol), «deploy», «use» and note anchor. A new link touching a note is an anchor.
- FR-04: It is saved as a flowchart with `%% sebenza:kind deployment`; every label starts with `«type»`. `#`, `%`, `"`, `«` and `»` in user text are written as entity codes.
- FR-05: Text with a missing, unknown or mismatched type, another link style or another direction opens as source and is saved as written.
- FR-06: An unknown `sebenza:` comment or kind marker opens any diagram as source; it is never dropped on save.
- FR-07: A shape is added to the selected container, or dropped into the innermost one under its centre; containers grow to fit.
- FR-08: Auto-layout nests without overlaps and follows links that end on containers.
- FR-09: The other graph kinds keep their behaviour.
- FR-10: The skill references tell agents to write this format.
