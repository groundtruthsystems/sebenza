# Technical Architecture — Shared diagram space

[Back to the design](./design.md)

## Narrative

Nothing new is deployed: the same daemon gains `/api/diagrams` and the folder
`~/.ai/sebenza/diagrams/`, and the embedded dashboard gains a page. There are no new crates, npm
packages or settings.

`/inbox/diagrams` needs no server change, because unknown paths already return the dashboard.
`main.tsx` picks the page before it falls back to the inbox. Calls go through `hubApi`, which has no
project prefix.

Listing is a plain scan with no index, cache or paging. The target is at most 1 second for 500
maximum-size files (release build, warm cache); it is an estimate until the timed test runs.

Writes hold a lock file in the folder and replace files by rename; reads take no lock. The CLI goes
through the daemon. BPMN validation runs before the lock is taken.

Older daemons ignore the folder, and imported notes are ordinary notes, so rolling back loses
nothing. Backup is a copy of the folder.

## Diagram

```mermaid
flowchart LR
  subgraph host[Operator's machine, Linux or macOS]
    br[Browser: embedded dashboard, editors loaded on demand]
    agent[Worktree agent]
    op[Operator's terminal]
    cli[sebenza-cli]
    subgraph daemon[sebenza-server on 127.0.0.1:5111]
      spa[Dashboard files]
      api["/api/diagrams and notes API"]
      pool[Blocking thread pool]
      val[Shared BPMN validator, 2 at a time]
    end
    subgraph home[~/.ai/sebenza]
      dg[(diagrams)]
      lib[(diagram-library)]
      inbox[(inbox)]
    end
    br -- GET /inbox/diagrams --> spa
    br -- HTTP JSON --> api
    op --> cli
    agent --> cli -- HTTP JSON --> api
    api --> pool
    pool --> val
    pool --> dg
    pool --> lib
    pool --> inbox
  end
```

## Decisions

- Keep the 500-file cap and the plain scan; revisit only if the timed test misses 1 second.
- Create counts file names without reading them, and get, update and delete read only the named file, unlike the component library.
- Keep the limit of 2 concurrent BPMN validations, shared with notes.
- `POST`, `PUT` and `validate` take the notes routes' 264 KiB request limit; each new route gets a `route_table.rs` entry.
- `JsonDirStore` keeps the library's path, lock and temporary names, so old and new daemons still exclude each other.

## Risks

- A newer CLI against an older daemon gets the dashboard page with status 200; it must require the expected status and JSON, or `put` and `delete` could claim success.
- A hung process holding the lock blocks writes, as in the component library; reads continue.
- Hand edits and restored copies bypass the lock and the cap; bad files are listed as unusable.
- The tests that guard raw HTML do not cover the new page and picker until they are added.
- There is no automatic backup.
