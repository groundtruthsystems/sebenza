# Design: Diagram chat helper

Source: the operator-approved solution (`.ai/sebenza/solution/`, a worktree-local copy that is not
committed): requirements FR-01 to FR-12 and the solution design. `AC-nn` below are its acceptance
criteria. "Solution design" in a Covers column says where a flow comes from; the rule itself is stated here.

## Overview

This adds a chat panel to the Diagrams page, where operators edit shared BPMN and UML diagrams by hand.
The **helper** is a new read-only agent role, started by the existing role runner (the daemon service
that runs an agent CLI headless). It reads copies of the diagrams and the component library, answers
questions and proposes changes. The daemon works out what each proposal changes, and saves it only
after the operator approves those parts. Text that looks sensitive is not sent to the agent's provider
until the operator allows it. Only `claude` can be confined to the copies, so only `claude` runs it.

## Actors

- **Operator** (person): chats, allows disclosure, approves, applies or ignores proposals.
- **CLI user** (person): the operator, logged in from `sebenza-cli`; sends messages and reads the conversation.
- **Diagram helper** (system): the read-only agent role. Its output is untrusted.
- **Daemon** (system): copies, scans, checks, stores and saves.

## Terms

| Term | Meaning |
|---|---|
| Part | One element, connection, property or component link of a diagram. In Mermaid kinds other than activity and deployment, one line |
| Requested target | The selected diagram, or one the operator picked in the panel. Naming a diagram only in the text does not count |
| Allow changes | A tick, when sending, that pre-approves changes to one picked diagram. Never removals |
| Library component | A reusable definition (name, type, properties) kept in the component library. Its type decides which elements it suits |
| Component link | A reference from an element to a component, saved with the values copied. Activity and deployment diagrams only. *Current* means those values still match the library |
| Sebenza Mermaid form | UML diagrams are stored as Mermaid text. Activity and deployment diagrams follow a stricter form, with comments for properties, links and positions, which the page's drag-and-drop editor (the *canvas*) reads |
| Flagged | The existing pattern scan found what looks like a credential or patient data |
| Grant | The operator's permission to send one flagged item to one provider |
| Worktree agent | An agent working on a project in its own checkout, running as the operator's user. It holds the control token, not the operator's login |
| Coordinator | The existing agent role that chats with the operator about a solution in the inbox |
| Handover chat | The existing `claude`-only chat about handing work over |

## Acceptance Criteria

Copied from the approved requirements, which are not committed.

| ID | Criterion |
|---|---|
| AC-01 | Chat works with and without a selection. |
| AC-02 | "Add a review step after Assess" applies to the selected diagram, unnamed. |
| AC-03 | The helper answers questions about any usable shared diagram. |
| AC-04 | It can propose changes to existing UML and BPMN diagrams. |
| AC-05 | It can propose a new, titled UML or BPMN diagram. |
| AC-06 | One message can yield proposals for several diagrams, each applied or ignored separately. |
| AC-07 | Each proposal shows a rendered preview and names its diagram or says it is new. |
| AC-08 | No diagram file changes before Apply. |
| AC-09 | Applying to a diagram changed since it was read is refused, says so and leaves it unchanged. |
| AC-10 | Invalid BPMN is refused with a reason; nothing is saved. |
| AC-11 | Sensitive-looking text needs explicit confirmation before saving. |
| AC-12 | A requested shared component appears as a linked copy the editor shows as current. |
| AC-13 | With no matching component, the helper says so and invents no link. |
| AC-14 | Untouched parts keep ids, properties and component links. |
| AC-15 | A changed BPMN diagram with pools and lanes opens with every element visible. |
| AC-16 | Instructions inside a diagram or component do not change the helper's behaviour. |
| AC-17 | The conversation survives a page reload. |
| AC-18 | After a failed or timed-out turn, an error shows and another message can be sent. |

## Use Cases

| ID | Actor | Trigger | Main flow (≤ 5 steps) | Covers |
|---|---|---|---|---|
| UC-01 | Operator | Asks a question, with or without a diagram selected | 1. Send message 2. Daemon writes copies and an index 3. Helper reads what it needs 4. Answer shows | AC-01, AC-03 |
| UC-02 | Operator | Asks for a change to the selected diagram, without naming it | 1. Pick targets, attach components, send 2. Helper proposes edits 3. Daemon lists every changed part 4. Preview, target, Apply and Ignore show | AC-02, AC-04, AC-07, AC-08 |
| UC-02a | Operator | One message concerns several diagrams | 2'. One proposal per diagram, each applied or ignored alone | AC-06 |
| UC-02b | Daemon | A proposal fails a check (invalid BPMN, wrong form, too large, edit does not match) | 3'. It shows the reason and cannot be applied; the others stay usable | AC-10 |
| UC-02c | Operator | The diagram has pools and lanes | 3'. Daemon checks every element is drawn 4'. Applied diagram opens complete | AC-15 |
| UC-03 | Operator | Asks for a new diagram | 1. Send message 2. Helper proposes kind, title and body 3. Preview shows "new" 4. Apply creates it | AC-05, AC-07 |
| UC-03a | Daemon | A new BPMN diagram with one process, and no pools or lanes, has no layout | 3'. Page works out positions, previews with them and sends them with Apply 4'. Daemon writes the layout and checks the result | solution design "Diagram checks" |
| UC-04 | Operator | Applies a proposal | 1. Tick each changed or removed part 2. Apply 3. Daemon re-checks and saves once 4. Page shows the saved diagram | AC-08, AC-14 |
| UC-04a | Operator | The diagram changed since the helper read it | 3'. Refused, says so, diagram unchanged | AC-09 |
| UC-04b | Operator | The proposal holds text that looks sensitive | 3'. Refused until confirmed; the text is saved unaltered | AC-11 |
| UC-04c | Operator | A required approval is missing, or the target was not asked for | 3'. Refused until each is given | AC-14, AC-16 |
| UC-04d | Daemon | It stops while applying | 3'. At startup, settles the proposal as applied, pending or stale | solution design "Apply once" |
| UC-04e | Operator | The target has unsaved edits in the open editor, or a name is being typed there, or the preview fails | 2'. Apply is disabled and says why | solution design "Diagram checks" |
| UC-04f | Daemon | A proposal is 7 days old and not applied | 1'. Its body is deleted; it shows as stale, with the reason | solution design "Retention and ownership" |
| UC-04g | Operator | Applies to the diagram open in the editor, without unsaved edits | 4'. The editor stays open and shows the saved diagram 5'. Edits begun while it was saved are kept, and saving them offers theirs or mine | operator's request, 2026-12-28 |
| UC-05 | Operator | Asks to use a shared component | 1. Helper names the component 2. Daemon writes its values and link 3. Applied copy shows as current | AC-12 |
| UC-05a | Operator | No component matches | 1'. Helper says so; no link is written | AC-13 |
| UC-05b | Operator | The helper picks a component that was not attached to the message | 2'. It needs its own approval, showing its name | AC-16 |
| UC-06 | Operator | A diagram, component or message is flagged as sensitive | 1. Panel lists withheld items 2. Operator allows one 3. Next turn includes it. Only a flagged message or selected diagram stops the turn; other items are just withheld | solution design "Provider disclosure" |
| UC-06a | Operator | Revokes a grant, or the item or provider changes | 2'. The grant ends. The item, and everything from turns that used it, are no longer sent | solution design "Provider disclosure" |
| UC-07 | Operator | Reloads the page | 1. Conversation, proposals and grants show again | AC-17 |
| UC-07a | Operator | Clears the conversation | 1'. Messages, proposals and grants are deleted | solution design "Diagram chat API" |
| UC-08 | Operator | A turn fails, times out or is interrupted | 1. The error shows in the chat 2. Another message can be sent | AC-18 |
| UC-08a | Operator | The helper cannot run: the operating system is not one TS-39 has passed on, `claude` is missing or too old to confine, or its provider is set only in user settings | 1'. The message is refused, naming what to change | solution design "Confinement" |
| UC-09 | Daemon | Diagram, title or component text contains instructions | 1. Text reaches the helper marked as data 2. Limits above hold whatever it replies | AC-16 |
| UC-10 | CLI user | Runs `sebenza-cli diagrams chat` | 1. `say` sends a message, optionally naming a selected diagram by id 2. `log` prints the conversation 3. If consent is needed, it points to the web page | _(assumption)_ this project's rule that the CLI matches the web page |

Mermaid has no use-case diagram, so this flowchart approximates one.

```mermaid
flowchart LR
  op([Operator])
  cli([CLI user])
  dae([Daemon - system])
  op --> UC01[UC-01 Ask a question]
  op --> UC02[UC-02 Ask for a change]
  op --> UC03[UC-03 Ask for a new diagram]
  op --> UC04[UC-04 Apply a proposal]
  op --> UC05[UC-05 Use a shared component]
  op --> UC06[UC-06 Allow a flagged item]
  op --> UC07[UC-07 Return to the conversation]
  op --> UC08[UC-08 Recover from a failed turn]
  dae --> UC09[UC-09 Hold limits against injected text]
  cli --> UC10[UC-10 Chat from the CLI]
```

## Activity

```mermaid
flowchart TD
  msg["Operator sends a message"] --> flagged{"Message or selected diagram flagged, no grant?"}
  flagged -- yes --> stop["Turn stops; panel asks to allow it"]
  flagged -- no --> copies["Daemon writes permitted copies and an index"]
  copies --> run["Helper runs read-only"]
  run --> ok{"Finished with a readable reply?"}
  ok -- no --> err["Error shown; chat stays usable"]
  ok -- yes --> check["Daemon checks each proposal and lists its parts"]
  check --> valid{"Passes the checks?"}
  valid -- no --> refused["Shown with its reason, cannot be applied"]
  valid -- yes --> review["Operator previews and ticks parts"]
  review --> apply{"Apply: approvals, hash and revision all match?"}
  apply -- no --> unchanged["Refused; diagram unchanged"]
  apply -- yes --> saved["Saved once through DiagramSpaceService"]
```

## Class

```mermaid
classDiagram
  class Conversation {
    +messages
    +turnState
  }
  class Message {
    +author
    +text
    +provider
    +grantsUsed
  }
  class Proposal {
    +id
    +target or new diagram id
    +readRevision
    +body, bodyHash
    +state
  }
  class PartChange {
    +id
    +kind
    +added, changed or removed
    +needsApproval
  }
  class Grant {
    +item, revision
    +provider
  }
  Conversation "1" --> "*" Message
  Conversation "1" --> "*" Grant
  Message "1" --> "0..10" Proposal
  Proposal "1" --> "*" PartChange
```

Proposal states are `pending`, `applying`, `applied`, `ignored`, `stale`, and `refused` for one that failed its checks.

## Component

```mermaid
flowchart LR
  page["Diagrams page and chat panel"] -->|"/api/diagram-chat"| chat["Diagram chat service (new)"]
  cli["sebenza-cli"] -->|"/api/diagram-chat"| chat
  chat --> store[("Conversation store (new)")]
  chat -->|"copies"| turn["Turn directory"]
  chat -->|"start turn"| runner["Role runner"]
  runner -->|"restricted profile"| helper["Diagram helper (new)"]
  helper -->|"read"| turn
  chat --> checks["Proposal checks (new)"]
  chat -->|"read entries"| library["Component library"]
  chat -->|"read; save on Apply"| space["DiagramSpaceService"]
```

## Architecture

| Domain | Document | Scope |
|---|---|---|
| Business | [business-architecture.md](./business-architecture.md) | In scope |
| Application | [application-architecture.md](./application-architecture.md) | In scope |
| Data | [data-architecture.md](./data-architecture.md) | In scope |
| Security | [security-architecture.md](./security-architecture.md) | In scope |
| Technical | [technical-architecture.md](./technical-architecture.md) | In scope |

## Impact Analysis

- `sebenza-server/src/services/role_runner/`: new role, its restricted profile, and a reply parser chosen per role. Other roles keep theirs. `agent_stream.rs` gains the launch flags.
- `sebenza-server/src/services/diagram_chat/` (new): turns, grants, checks, store, Apply.
- `sebenza-server/src/route_table.rs` and a new routes file: `/api/diagram-chat`.
- `common/src/services/diagram_space.rs`, `diagram_library.rs`: create with a given id; read entries while the library is held still. Save rules unchanged.
- `common/src/diagram_change/`, `common/src/mermaid/` (new): proposal checks, and a Rust reader for the Sebenza Mermaid form.
- `common/src/domain/factory.rs`, `config.rs`: optional `factory.diagrams.helper` setting.
- `skills/agents/diagram-helper.md` (new): the role prompt, embedded in the binary.
- `frontend/src/lib/diagram/shared/`: chat panel beside the diagram; `api-contract/` and `api.ts`.
- `sebenza-cli/src/diagrams.rs`: `diagrams chat`. `README.md` and `.ai/sebenza.example.yaml`: docs and settings.

## Open Questions for Refinement

- None. On 2026-12-25 the operator approved both additions to the solution: the CLI chat commands (UC-10),
  and running the helper on `claude` even when the Coordinator is `codex` or `grok`.
