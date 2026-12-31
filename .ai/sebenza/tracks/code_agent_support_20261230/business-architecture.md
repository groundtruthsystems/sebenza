# Business Architecture: built-in code agent support

[Back to design](./design.md)

## Narrative

Sebenza is a self-hosted dashboard that runs coding-agent CLIs, one per task in its own git worktree (a separate checkout). Its promise is that the agent is a free choice. For OpenCode that promise is weak: it cannot be chatted with or interrupted from the dashboard, its fork (branching a conversation into a new tab) always fails, and version 2.7 broke status and history.

The **dashboard user** gains working OpenCode controls. The **operator** must run OpenCode 2.7.0 or later. Claude, Codex and Grok users see no change.

OpenCode in a container stays terminal only, and Sebenza cannot follow a session switch made inside the terminal; both are documented.

agy was requested, but gate V0 (our test of the real CLIs) showed it changing files outside the repository without asking. It is left out, and its criteria are reported unmet.

Three rules apply:

- Offer a capability only when it was proven for that agent and place of running.
- When the state is uncertain, say "unknown" or refuse with a reason; do not guess.
- Bypass is granted only when the operator enables it.

## Diagram

```mermaid
flowchart LR
  DET["Check installed tools (CHANGED)"] --> PICK["Choose and launch agent (CHANGED)"]
  CAP["Declare supported actions (CHANGED)"] --> PICK
  PICK --> STAT["Track agent status (CHANGED: OpenCode)"]
  PICK --> CHAT["Chat and interrupt (CHANGED: OpenCode)"]
  PICK --> FORK["Fork a conversation (CHANGED: OpenCode)"]
  PICK --> HIST["Read history (CHANGED: OpenCode)"]
  PROT["Claude, Codex, Grok (unchanged)"]
```

## Decisions

1. agy is not offered: an agent that edits outside its worktree breaks the isolation users rely on.
2. OpenCode 1.x is dropped, because supporting both would mean building a second, more fragile design.
3. Users who still want agy can define it as a custom agent, at their own risk; the docs say what was observed.
4. No regression for Claude, Codex and Grok is a release condition.

## Risks

1. Users on OpenCode 1.x lose it until they upgrade; the message must say so plainly.
2. OpenCode changes quickly: 2.7 broke three things at once. Tested versions are recorded and V0 is repeated after major upgrades.
3. Only one model provider was tested.
4. The agy request stays unfulfilled until agy asks before editing outside the repository.
