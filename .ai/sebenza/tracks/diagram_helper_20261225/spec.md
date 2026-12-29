# Spec: Diagram chat helper

Refines the approved [design](./design.md); scenarios are in the [test plan](./test-plan.md).

## Overview

A chat panel on the Diagrams page runs a confined, read-only `claude` helper over copies of the shared diagrams and components. The daemon checks what it proposes and saves only what the operator approves.

## Functional Requirements

- **FR-01** A `DiagramHelper` role always runs `claude` with the fixed confined launch flags; other roles are unchanged.
- **FR-02** A message is refused before anything is stored if the system is not Linux, `claude` is missing or too old, or user settings choose another provider or sign-in.
- **FR-03** `factory.diagrams.helper` sets an optional model and time limit (default 180 s, 1 to 600).
- **FR-04** Each turn copies permitted diagrams, components and an index to a new owner-only directory, removed afterwards.
- **FR-05** Flagged items are withheld until the operator grants one item, revision and provider; a flagged message or selected diagram stops the turn.
- **FR-06** When a grant ends for any reason, messages, replies and proposals from turns that used it are not sent again.
- **FR-07** The reply is parsed strictly within its limits; raw replies are never stored or logged.
- **FR-08** Each proposal is checked for target, edits, kind, components, form and size; a failure refuses only that proposal, with its reason.
- **FR-09** The daemon lists every added, changed and removed part, and any unexplained difference.
- **FR-10** The daemon writes component values and links; the helper cannot.
- **FR-11** Apply needs a browser session, every approval, the same hash and the recorded revision; it saves once, even after a crash.
- **FR-12** A new simple BPMN diagram without layout gets positions from the page; the daemon writes them.
- **FR-13** Conversation, proposals and grants survive a reload; Clear deletes them; undecided proposals expire after 7 days.
- **FR-14** The panel shows chat as plain text, unticked parts, a guarded preview, grants, and why Apply is disabled.
- **FR-15** `sebenza-cli diagrams chat say` and `log` send and read messages, and point to the web page when consent is needed.

## Non-Functional Requirements

- **NFR-01** Every `/api/diagram-chat` call needs the operator; the control token is refused and audited.
- **NFR-02** The helper cannot read outside its turn directory, write, run commands or use the network tools.
- **NFR-03** Logs, audit lines and errors never hold message, diagram or reply text.
- **NFR-04** Copying and scanning 500 diagrams of 128 KiB takes at most 5 s in a release build.
- **NFR-05** `DiagramSpaceService` save rules, other roles' reply handling and the `~/.ai/**` denial do not change.

## Acceptance Criteria

| ID | Criterion | Verified by |
|---|---|---|
| AC-01 | Chat works with and without a selection. | TS-01 |
| AC-02 | "Add a review step after Assess" applies to the selected diagram, unnamed. | TS-03, TS-41 |
| AC-03 | The helper answers questions about any usable shared diagram. | TS-01, TS-41 |
| AC-04 | It can propose changes to existing UML and BPMN diagrams. | TS-03 |
| AC-05 | It can propose a new, titled UML or BPMN diagram. | TS-10, TS-12, TS-41 |
| AC-06 | One message can yield proposals for several diagrams, each applied or ignored separately. | TS-04 |
| AC-07 | Each proposal shows a rendered preview and names its diagram or says it is new. | TS-03, TS-12, TS-20 |
| AC-08 | No diagram file changes before Apply. | TS-03, TS-14, TS-38 |
| AC-09 | Applying to a diagram changed since it was read is refused, says so and leaves it unchanged. | TS-16 |
| AC-10 | Invalid BPMN is refused with a reason; nothing is saved. | TS-04, TS-05 |
| AC-11 | Sensitive-looking text needs explicit confirmation before saving. | TS-17 |
| AC-12 | A requested shared component appears as a linked copy the editor shows as current. | TS-22 |
| AC-13 | With no matching component, the helper says so and invents no link. | TS-23, TS-41 |
| AC-14 | Untouched parts keep ids, properties and component links. | TS-02, TS-07, TS-08, TS-09, TS-14 |
| AC-15 | A changed BPMN diagram with pools and lanes opens with every element visible. | TS-11 |
| AC-16 | Instructions inside a diagram or component do not change the helper's behaviour. | TS-14, TS-15, TS-38, TS-40 |
| AC-17 | The conversation survives a page reload. | TS-28 |
| AC-18 | After a failed or timed-out turn, an error shows and another message can be sent. | TS-06, TS-29 |

## Out of Scope

- Item and solution diagram notes, linked BPMN components, library changes, and deleting diagrams from chat.
- `codex` or `grok` as the helper.
