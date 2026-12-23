# Data Architecture — Shared diagram space

[Back to the design](./design.md)

## Narrative

There is one new entity, the **shared diagram**: one JSON file each, `~/.ai/sebenza/diagrams/<ULID>.json`,
the only source of truth for it. Its safe-file handling is shared with the component library.

Import copies `type`, `title` (the operator may change it) and `body` into an ordinary note, through
the notes API, so validation, screening and size budgets apply again. Description, tags, id and
revision stay behind. Save to shared is the reverse copy. Duplicate copies everything but the id and
timestamps.

A UML body can hold links to library components (`%% sebenza:element` comments). They are copied
unchanged and still resolve, since the library belongs to the same daemon.

The list returns summaries without bodies or revisions; full bodies could make one response 64 MiB.

An **unusable file** (`unreadable` in the API) is one that is not a regular file, is over the size cap, is not valid JSON, has
an unknown version or field, or breaks a field rule. It is listed with its id and a reason that
quotes nothing. Sebenza answers 404 for it by id and leaves it on disk, so only removing the file by hand frees its place.

## Diagram

```mermaid
classDiagram
  class SharedDiagram {
    +int schemaVersion
    +ULID id
    +uml_or_diagram type
    +String title
    +String description
    +String[] tags
    +String body
    +Time createdAt
    +Time updatedAt
    +revision() computed
  }
  class Note {
    +String id
    +String type
    +String title
    +String body
    +hash() computed
  }
  class Component {
    +ULID id
    +String name
    +valuesRevision() computed
  }
  SharedDiagram ..> Note : import copies type, title, body
  Note ..> SharedDiagram : save to shared copies type, title, body
  SharedDiagram "*" ..> "*" Component : UML body refers by id
  Note "*" ..> "*" Component : UML body refers by id
```

| Field | Limit | Notes |
|---|---|---|
| `schemaVersion` | `1` | Any other value makes the file unusable |
| `id` | ULID | Set by the daemon; must match the file name |
| `type` | `uml` or `diagram` | Fixed once saved |
| `title` | 1–120 characters | Trimmed, one line; may repeat. Duplicate shortens it so " (copy)" fits |
| `description` | 1,000 characters | Optional; no control characters except line ends and tab |
| `tags` | 10 tags of 40 characters | Trimmed, one line, no control characters; repeats dropped, ignoring case |
| `body` | 1 byte to 128 KiB | Line ends become LF; no other control characters except tab. BPMN is validated on save; Mermaid is not parsed |
| `createdAt`, `updatedAt` | RFC 3339 | Set by the daemon |
| revision | SHA-1, computed | Over every field but the timestamps, never stored; update and delete must send it |
| file | 264 KiB | Twice the body cap plus 8 KiB, the figure the notes routes use; a save that would exceed it is refused |
| inventory | 500 files | Unusable files count; only create is refused when full |

## Decisions

- The type cannot change on update (422 `invalid_diagram`): the body and its editor depend on it.
- Unknown versions and fields are refused, never rewritten, so an older daemon cannot drop newer data.
- BPMN is validated on save and import, never on list or get, so listing stays cheap.
- Listing reads one file at a time and keeps no bodies; other calls read only the named file. Both refuse a symlinked folder.
- Confirming sensitive text is not remembered: every save and import checks and asks again.

## Risks

- A hand-edited file can hold invalid BPMN or unscreened text; import checks it again.
- A UML note holding other control characters cannot be saved to shared until they are removed.
- Cleaning a shared diagram does not clean its imported copies or their history.
- A shared copy outlives the item it came from and is listed for every project's agents.
- A confirmed overwrite or delete is permanent.

## Classification

| Data | Classification | Handling |
|---|---|---|
| `body` | Internal; may hold secrets or PHI by mistake | Screened on save and import; never logged; not in the list |
| `title`, `description`, `tags` | Internal; same free-text risk | Screened on save; never logged |
| `id`, `type`, timestamps, component links | Internal metadata | Ids logged only when they are valid ULIDs |
| Files and folder | Internal, not encrypted | Folder `0700`, files `0600`, symlinks refused; kept until deleted |

PHI is not meant to be stored here. The screen is a heuristic and cannot guarantee that.
