# Revised contracts C2 to C5, after gate V0

[Back to design](./design.md). Evidence: "Gate V0 results" in `.ai/sebenza/tech-stack.md`.
**Status:** confirmed by the operator on 2026-12-30 as the basis for the design. Building waits for
design approval.

## Why they changed

The original contracts assumed the OpenCode terminal and `opencode run` could both write one
session. In 2.7 both use one background service, which is the single writer. The session lease,
input locking, terminal restart, TUI plugin and startup recovery are no longer needed.

## C2. Session identity

- Sebenza creates the session in the service with a `ses_` id, saves the id on the tab, then opens `opencode --session <id>`.
- Chat, history, fork and status always use the saved id. The UI names it.
- Chat, interrupt, history and status use the root tab's session; fork can pick a tab.
- Status comes from the service's events. The generated plugin is dropped.

## C3. Fork

- The service copies the selected tab's saved session; a new tab opens on the copy.
- 404 for a foreign tab. 409 with no tab created if there is no saved session or it is empty. 503 if the service is unavailable.

## C4. Chat turn and interrupt

- `opencode run --format json --session <id>`, message on stdin, `--auto` only with bypass.
- Interrupt calls the service for that session id only. Idle is what the service reports.
- A turn ends after 15 minutes of silence or 2 hours in total, through the same interrupt.
- **Overlap:** a message sent while another turn is active, for example in the terminal, is queued, not refused. OpenCode may then answer several messages at once, or drop the first reply. The panel says so when the session was busy, and reloads the whole conversation after every turn.
- Tool parts use `id`; errors carry `type` and `message`. The full table is in the application document.

## C5. agy

Not a built-in agent. `init` detects it. Headless agy is not used anywhere in Sebenza.

## Changed after the operator's confirmation

These six points still need approval, as part of the design approval.

1. **agy is out.** With `--mode accept-edits` it asked before commands but edited a file outside the repository unasked. Ctrl+C and subagents were then not tested.
2. **Old root tabs adopt a session.** C2 said they get a new one. That would hide the user's conversation, so on reopening the root tab adopts the newest session of its directory, close to what `--continue` does today.
3. **The status plugin is replaced, not repaired.** Status works again through the service's events, as C2 said.
4. **The session-switch limit also covers status**, not only chat and fork.
5. **Containers:** OpenCode is terminal only there. Chat, interrupt, fork, status and history need a saved session, and the host cannot reach a container's service.
6. **Interrupt covers the whole session**, so it also stops a turn started in the terminal.
