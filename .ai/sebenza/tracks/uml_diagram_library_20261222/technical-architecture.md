# Technical Architecture — UML diagrams and component library

[Design](./design.md)

## Narrative

It all ships in the existing `sebenza-server` and `sebenza-cli` binaries: no new process, port, package or setting. Canvas, viewer and library panel load through `import()`. Daemons on different ports share the library folder through its file lock, held in `spawn_blocking`.

Activity layout stays in `layout.ts` with dagre: rank all elements along the flow, ignoring lanes, then place each in its lane's band, side by side where ranks collide. Deployment keeps compound layout.

If the daemon is unreachable, the canvas keeps its work, saving fails visibly and the panel offers retry; nothing queues offline.

On a solution, all notes and documents share the role agents' prompt budget, about 111 KB by default. A save that exceeds it is refused (`item_budget_exceeded`), often well below the 128 KiB note cap; the editor shows this and keeps the canvas.

Roll back by swapping binaries. The library folder is left untouched. An older daemon keeps `uml` notes as plain text but refuses body edits over 16 KiB. Its web fallback answers library routes with 200 and HTML, so the CLI must treat any non-JSON reply as unsupported.

The core bundle gains no static import of React Flow, dagre or Mermaid, checked from the build output.

## Diagram

```mermaid
flowchart TB
  subgraph host["Operator's machine"]
    subgraph browser["Browser tab"]
      core["Core bundle"]
      lazy["Lazy chunks: canvas, viewer,<br/>library panel, vendor-diagram"]
      cache["Library list<br/>shared by the page"]
    end
    cli["sebenza-cli"]
    subgraph d1["sebenza-server :5111 (loopback)"]
      spa["Embedded SPA"]
      api["Note and library routes"]
    end
    d2["Second daemon, other port"]
    subgraph disk["~/.ai/sebenza"]
      lib[("diagram-library<br/>id.json + .lock")]
      inbox[("inbox")]
    end
    skill["Worktree skill<br/>inbox.py"]
  end
  spa -- assets --> core
  core -- "import()" --> lazy
  lazy --> cache
  cache -- HTTP --> api
  lazy -- "save note" --> api
  cli -- HTTP --> api
  api -- "locked writes" --> lib
  d2 -- "locked writes" --> lib
  api --> inbox
  inbox -. "converted item: inbox-notes.json" .-> skill
```

## Decisions

- The library list is fetched when a notes page with a linked `uml` note, or the panel, opens, and shared by that page; search runs in the browser.
- Lane placement is a pure function over dagre ranks, not a new layout package: testable, and lanes stay parallel.
- Raise the skill's limits (`MAX_NOTE_CHARS` 64 Ki, `MAX_NOTES_BYTES` 256 kB) to 128 Ki and 1 MiB, so large `uml` notes reach agents whole.
- No new configuration or metrics: writes go to the existing audit log, and unreadable files to `tracing`, without component text.
- Declare Rust 1.89 in `tech-stack.md` (and `rust-version`) before implementation.

## Risks

- A library filled near every field limit makes a list reply of tens of megabytes; no speed target is set, and paging waits for a measured need.
- An older installed skill truncates notes over 64 Ki characters and drops a manifest over 256 kB; the updated one still drops a manifest over 1 MiB, with a warning.
- After rollback, a hand edit in the older daemon's plain-text editor can leave a note opening in source mode only.
- A stuck process holding `.lock` stalls every daemon's library writes; reads continue.
