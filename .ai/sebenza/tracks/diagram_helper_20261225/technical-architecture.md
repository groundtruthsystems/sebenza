# Technical Architecture — Diagram chat helper

[Back to the design](./design.md)

## Narrative

The helper adds no deployed part, port or dependency. It runs inside the existing daemon (the Sebenza
server) on the operator's machine, as one more child process: `claude`. The helper runs on Linux only: on any
other system the daemon refuses each message, until TS-39 has passed there and the system is added in the
code. The rest of Sebenza is not affected.

Before accepting a message, the daemon checks that the installed `claude` can be confined, and refuses
the message if not. There is no fallback to the older read-only profile.

Each turn gets a new owner-only directory in the system temporary folder. Listing, scanning and copying
run on a blocking thread, outside the request and outside the helper's time limit.

The role runner runs at most `systemAgent.maxConcurrent` jobs at once (default 2). With 2 or more, it
keeps one slot free of long design and review jobs, for chat turns. The helper and the Coordinator share
that slot, so one may wait for the other.

Restricted mode ignores the user's own Claude settings files. A provider chosen only there would be
silently replaced, so the daemon refuses the turn and names what to set in its own environment. The ordinary `claude` login still works; the confinement test ran with it.

## Settings and Targets

| Item | Value |
|---|---|
| Config entry | `factory.diagrams.helper: { model, timeout_secs }` in `~/.ai/sebenza.yaml`, all optional |
| Defaults | `model`: the Coordinator's if it runs `claude`, otherwise the CLI's default. `timeout_secs`: 180, allowed 1 to 600 |
| Compatibility | Existing files work unchanged. An older daemon rejects a file that has `diagrams`; the README says to remove it before downgrading |
| Dashboard save | Keeps the `diagrams` block when the saved form omits it |
| Accepted systems | Linux. Any other, known or not, is refused before anything is stored, copied or sent, and the panel says why. No setting turns this off |
| Accepted CLI | Version 2.1.358 or later, read before each message with the handover chat's `read_version` (about 10 ms). The real file, with links resolved, is found once per turn and used for both the check and the run |
| User settings that refuse a turn | A provider switch (Bedrock, Vertex), address, region, project, AWS profile, API key or login token that differs from, or is missing in, what the child will receive. A sign-in helper (`apiKeyHelper`), unless the child receives a key or token. Microsoft Foundry is always refused, there or in the daemon's environment |
| Refusal | `agent_refused` with a fixed message, before anything is stored or copied |
| Launch flags | As fixed in [security](./security-architecture.md#decisions); other roles' arguments unchanged |
| Environment | This role also receives the Bedrock, Vertex and login-token variables other roles do not; the addresses among them are part of the provider name |
| Turn directory | `<temp>/sebenza-diagram-turn-<ulid>/`, real path, created new with 0700; refused under a denied path such as `~/.ai` |
| Slots | No new ones. With a limit of 1, a turn can wait behind a design or review job; the panel shows "waiting" |
| Time limit | Per attempt, from when a slot is held; with the one retry, at most twice the limit |
| Preparation target | At most 5 s for 500 diagrams of 128 KiB, release build |
| Measured | 1.95 s, of which scanning 1.49 s; one thread, fast machine, temporary folder in memory |
| If the target is missed | Keep scan results in memory by content hash. Not built now |
| Poll (`GET /`) | Never scans; returns the withheld list saved by the last turn |
| Logging | Ids, agent, CLI version, durations, counts, error code. Never text, titles, file paths or CLI output |

## Diagram

```mermaid
flowchart LR
  subgraph machine["Operator's machine (Linux)"]
    ui["Browser: Diagrams page"]
    cli["sebenza-cli"]
    subgraph daemon["Sebenza daemon (one process)"]
      chat["Diagram chat service"]
      prep["Blocking thread: list, scan, copy"]
      runner["Role runner: chat slot, time limit, version check"]
    end
    agent["claude child process: restricted"]
    turn[("Temporary folder: turn directory, 0700")]
    store[("~/.ai/sebenza: diagrams, library, conversation")]
    managed["Administrator's Claude settings"]
  end
  provider["Model provider"]
  ui -->|"HTTP"| chat
  cli -->|"HTTP"| chat
  chat --> prep
  prep -->|"read"| store
  prep -->|"write copies"| turn
  chat --> runner
  runner -->|"prompt on stdin, chosen environment"| agent
  managed -.->|"still apply"| agent
  agent -->|"read only"| turn
  agent -->|"HTTPS"| provider
```

## Decisions

- Require the first `claude` version proven to confine; one that does not know a flag refuses to start, which was checked.
- Refuse a turn, rather than guess, when the user's Claude settings choose a provider or sign-in the daemon's environment does not.
- Work out the provider from the child's environment and the administrator's settings file, never from user settings.
- Reuse the role runner and chat slot, adding only a time limit per job and the new launch flags.
- Prepare in one blocking task, with no cache or dependency; the measurement is well inside the target.

## Risks

- **R-13** A later `claude` release could keep the flag names but weaken confinement; the conformance test must run on each upgrade.
- **R-14** Administrator settings still apply and could widen access; they are trusted, as the administrator controls the machine.
- **R-15** Operators who route through `~/.claude/settings.json` are refused until they set the same values for the daemon.
- **R-16** A helper turn and a Coordinator turn can queue behind each other for up to twice the time limit.
