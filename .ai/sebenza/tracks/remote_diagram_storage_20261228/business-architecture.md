# Business Architecture: Remote shared diagram storage

Part of [design.md](./design.md).

## Narrative

Today each shared UML or BPMN diagram is tied to one machine. This feature lets a developer or a small team work on one set of diagrams from several machines, using a bucket they own.

The value is portability and safe hand-over. A diagram can be read anywhere, edited by one holder at a time and recovered from an abandoned lock, without a former holder overwriting newer work. Sharing is opt-in and explicit, and local work is unchanged.

Ownership is split:

- **Bucket administrator:** access, privacy, retention, recovery and cost, all outside Sebenza.
- **Editors:** diagram content, releasing locks, and agreeing before they force unlock.
- **Viewers:** read only.
- **Sebenza:** enforces its privacy gate, content checks and locks for its own clients. It cannot restrain someone who writes to the bucket directly.

Success means AC-01 to AC-17 pass against the fake, no accepted save silently overwrites newer work, and local tests run unmodified. What stays unverified against real GCS is listed in [test-plan.md](./test-plan.md).

## Diagram

```mermaid
flowchart LR
  admin([Bucket administrator]) --> gov["Bucket access, privacy and retention (new)"]
  editor([Editor]) --> local["Local diagram authoring (unchanged)"]
  local --> publish["Create, or explicitly copy to remote (new)"]
  editor --> lockedit["Lock-controlled editing and deletion (new)"]
  editor --> recover["Abandoned lock recovery and record (new)"]
  viewer([Viewer]) --> share["Cross-machine viewing (new)"]
  checks["Diagram content checks (unchanged rules, now shared)"] --> space
  gov --> space["Shared remote diagram space (new)"]
  publish --> space
  lockedit --> space
  recover --> space
  space --> share
```

## Decisions

- Bucket administration is a named duty outside Sebenza: whoever controls the bucket controls who sees and changes diagrams.
- Locks are team coordination, not access control: any bucket writer may force unlock, so bucket write access is the real permission.
- Publishing needs an explicit action: copying a local diagram to remote widens its audience to everyone who can read the bucket or reach a daemon that can.
- Setup documentation carries one administrator checklist: privacy, permissions, offboarding, retention and recovery, no PHI and how to remove any that arrives, and removing daemon configuration before relaxing privacy.
- The release is described as verified against a fake only, with the unverified criteria listed.

## Risks

- Real GCS may differ from the fake; report the check as not run, and advise running it before a team relies on the feature.
- Abandoned locks block editing; show holder and age, offer force unlock, and cover it in offboarding guidance.
- Force-unlock records stay on the acting machine and names are unverified; say so, and tell users to agree before unlocking.
- Sensitive text may reach a wider audience and the content check can miss it; use least-privilege access and a clear no-PHI rule.
- Sebenza cannot restore deleted diagrams; the administrator chooses the bucket's recovery and retention settings.
