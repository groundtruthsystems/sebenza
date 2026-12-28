# Data Architecture — Diagram chat helper

[Back to the design](./design.md)

## Narrative

Shared diagrams and library components stay the only source of truth, in their existing stores. The
chat adds a private store at `~/.ai/sebenza/diagram-chat/`, plus temporary copies.

A **turn** is one message and the helper's run on it. A **body** is the full diagram text a proposal
would save. A **grant** is permission to send one flagged item to one provider.

The store is one conversation file, rewritten on each change, and one file per proposal body. Every
write replaces the whole file, so a crash leaves the old or the new version.

No snapshot or list of changed parts is stored. Apply requires the diagram to be at the recorded
revision, so the parts are worked out again from the current file and the body.

Raw replies exist only in memory. The store holds whatever the operator pastes, possibly patient data
or credentials. It is owner-only and is not a store for protected health information.

## Stores

Folders are 0700 and files 0600. Files carry `schemaVersion: 1`; a newer version is refused and never
overwritten. A corrupt file shows an error, and Clear removes it.

| Store | Holds | Deleted |
|---|---|---|
| Shared diagrams, component library (existing) | Content | By the operator, never by chat |
| `diagram-chat/00000000000000000000000000.json` | Messages, proposal records, grants, withheld list, turn marker | Clear; oldest messages past 200 |
| `diagram-chat/bodies/<proposalId>.json` | One proposal body | When the proposal is applied, ignored, stale or refused; Clear; message dropped. A body with no `pending` or `applying` record is swept, but only once the conversation file has been read or is known not to exist |
| `diagram-chat/.lock`, `turn.lock` | Nothing: who may write; whether a turn runs | Never |
| `<temp>/sebenza-diagram-turn-<ulid>/` | Permitted copies | Turn end; otherwise by the next holder of `turn.lock` |

| Turn directory file | Content |
|---|---|
| `index.jsonl` | One line per item: kind, id, title or name, diagram type, description, tags, file, line count, selected, target. A last line counts withheld and unreadable items without naming them |
| `diagrams/<id>.mmd` or `.bpmn` | Body. Long lines are split so the helper can read them in pages; each split carries a marker unique to the turn, which the prompt gives |
| `library/<id>.json` | Name, type, stereotype, description, tags, properties |

| Record | Fields |
|---|---|
| Message | `id`, `author`, `text`, `createdAt`, `provider` (the helper's messages record the one that produced them; empty on an operator message whose turn failed before sending), `grantsUsed` (including those of the history sent with it), `selectedId`, `targetIds`, `componentIds`, `allowChanges` |
| Proposal | `id`, `messageId`, target or assigned new id, title, kind, `readRevision`, `bodyHash`, `state`, reason, `createdAt`. On Apply: also `savedHash`, the hash of the body with any layout added, `savedRevision`, returned to a repeated Apply, and the approvals and confirmed kinds, so recovery can write the audit line |
| Grant | `id`, item type, item id (none for a message), item revision, provider, `createdAt`, `endedAt` and why. An ended grant never works again |
| Withheld list | Type, id, title and revision of each item the last turn withheld; shown to the operator only |
| Turn marker | Message id, directory path, start time |

| Recovery and expiry | Result |
|---|---|
| `applying`, current body's hash equals `savedHash` | `applied` |
| `applying`, target still at `readRevision`, or new id absent | `pending` |
| `applying`, anything else | `stale` |
| Older than 7 days and still `pending` (checked at startup, on every change and hourly) | `stale` with reason, body removed |

| Limit | Value |
|---|---|
| Operator message, helper message | 16 KiB (longer is refused), 32 KiB (longer is cut and marked) |
| History sent | Newest eligible whole messages, up to 32 KiB; never proposal bodies |
| Messages kept, conversation file | 200, 16 MiB |

## Diagram

```mermaid
flowchart LR
  subgraph truth["Source of truth (kept until the operator deletes)"]
    D[("Shared diagrams")]
    L[("Component library")]
  end
  op([Operator]) -->|"message, grant"| C[("Conversation file: until Clear or 200 messages")]
  D --> F{"Scan and grant check"}
  L --> F
  C -->|"eligible history"| F
  F --> T["Turn directory copies: one turn"]
  F -->|"prompt"| H["Agent CLI, session saving off"]
  T --> H
  H <-->|"leaves this machine"| P["Provider: retention outside Sebenza"]
  H -->|"raw reply, memory only"| V["Parser and checks"]
  V -->|"message and proposal record"| C
  V --> B[("Body files: until Apply, Ignore, Clear or 7 days")]
  B -->|"Apply"| S["DiagramSpaceService"]
  S --> D
```

## Decisions

- Both stores reuse `JsonDirStore` (one JSON file per record), so deleting a body is deleting a file.
- Apply, Ignore and Clear hold the conversation lock; a turn holds `turn.lock`. An `applying` state or turn marker found with its lock free was abandoned and is settled.
- A grant's revision is the diagram's or component's own revision, or the SHA-256 of a message. `bodyHash` is the SHA-256 of the proposed body, with line ends already LF, as saving makes them.
- The provider is the agent name plus the service address the CLI will use (Bedrock and region, Vertex, or the API host from the existing `provider_endpoint`). Model, CLI version and any credentials in the address are not part of it.
- A past message is sent only if it went to the current provider or was never sent, every grant its turn used is still live (however a grant ends, that turn's messages, replies and proposals are never sent again; the chat still shows them), and its text passes the scan or has a live grant.

## Risks

- **R-5** `claude` role runs save their session today; this role must turn that off, with a test.
- **R-6** Error text can carry pieces of a reply, so chat errors are fixed messages and logs hold ids only.
- **R-7** Messages have no age limit, so pasted text stays until Clear or the 200-message cap; the README says so.
- **R-8** A killed daemon leaves copies in the temporary folder until the next turn, daemon start or reboot.

## Classification

"Sensitive" means it may hold patient data, credentials or project detail; the scan reduces this but does not remove it.

| Data | Class | Leaves the machine | Retention |
|---|---|---|---|
| Diagram and component text | Sensitive | Yes, if unflagged or granted | Until the operator deletes it |
| Operator message | Sensitive | Yes, if unflagged or granted | Clear or message cap |
| Helper message | Sensitive | Yes, as later history | Clear or message cap |
| Proposal body | Sensitive | Came from the provider | Apply, Ignore, Clear or 7 days |
| Proposal title, titles in the withheld list | Sensitive | No | With its message |
| Turn directory copies | Sensitive | Yes, what the helper reads | One turn |
| Raw reply | Sensitive | Came from the provider | Never stored or logged |
| Ids, revisions, hashes, states, grants, reasons, provider | Internal | No | With the conversation |
