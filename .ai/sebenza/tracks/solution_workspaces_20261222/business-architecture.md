# Business Architecture — Solution workspaces

Part of [design.md](./design.md).

## Narrative

Sebenza organises execution by project and worktree, but the operator's unit of intent is the solution, which spans several of both. Solution workspaces let the operator supervise an approved solution from one place, then formally finish it.

Two processes change. **Supervision:** after design approval, the operator follows handovers and worktrees from the solution instead of rebuilding the picture across the inbox and project dashboards. **Closure:** a new final step in the factory value stream, where the operator declares the outcome delivered. Until now the lifecycle stopped at handover.

The operator is the single accountable actor: they accept, supervise, close and reopen. The daemon derives membership and status. Agents and coordinator roles supply work but never close a solution.

Value: less context switching across projects; an active list showing only unfinished commitments; a durable record of what was asked, decided and handed over.

Success checks: any page or worktree of an active solution is at most two clicks from its rail entry; closed solutions never appear in the rail or add to attention badges; an archived solution stays readable after its worktrees are removed.

## Diagram

```mermaid
flowchart TB
  subgraph Shape["Shape and decide"]
    c1["Solution intake and coordination<br/>(unchanged)"]
    c2["Design, review and approval<br/>(unchanged)"]
    c3["Project handover<br/>(unchanged)"]
  end
  subgraph Supervise
    c4["Accepted-solution portfolio<br/>(new)"]
    c5["Solution-centred workspace<br/>(new)"]
    c6["Worktree supervision and terminal<br/>(CHANGED: reachable by solution)"]
    c7["Operator attention and requests<br/>(CHANGED: scoped by solution)"]
  end
  subgraph Finish["Finish and retain"]
    c8["Solution closure and reopen<br/>(new)"]
    c9["Solution archive and recall<br/>(new)"]
    c10["Worktree lifecycle and archive<br/>(unchanged)"]
  end
  c1 --> c2 --> c3
  c2 -->|accepted| c4 --> c5
  c3 --> c5
  c5 --> c6
  c5 --> c7
  c5 -->|operator decides| c8 --> c9
  c8 -->|reopen| c4
```

## Decisions

- Closure is an operator judgement, separate from design phase; warnings inform but never block (the one precondition: no solution job running, i.e. design, review, coordinator turn, handover drafting or conversion), and merge or track completion never auto-closes.
- A closed solution is frozen until reopened (no approvals, handover conversions, review rounds or coordinator turns, from any client), so the archive stays a reliable record.
- Reopen restores the phase held at closure with history intact; each close and reopen records the credential class and time.
- Closure never merges, removes, deletes or archives worktrees; retiring the solution and retiring a worktree are separate decisions (operator, 2026-12-22).
- Agents in a closed solution's worktrees can no longer raise requests through it (refused requests are not replayed); the close dialog and the CLI say so, and reopening restores the channel. Close, reopen, the workspace view and the archived list get `sebenza-cli` equivalents (CLI/UI parity). An accepted solution cannot be dropped; it leaves the rail only by being closed.

## Risks

- Closing can hide unfinished work; warnings cover running agents, uncommitted or unpushed work, open PRs, pending handovers, open requests, and projects that could not be checked.
- The existing inbox delete could destroy a closed solution's only record; protection lands in the prerequisite security track.
- The archive must not depend on live worktrees or registered projects: documents, handover instructions, project and branch names must survive their removal.
- The rail is icon-only, so several solution entries may be indistinguishable or overflow; entries need title identification.
- Manual-only closure may let finished solutions pile up in the rail (accepted). The archive does not evidence delivery: PR and merge links are not kept.
