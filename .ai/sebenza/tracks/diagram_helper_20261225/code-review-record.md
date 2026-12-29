# Code review record: first attempt (not an accepted review)

The codex reviewer finished this review, but its sandbox blocked the daemon, so no verdict was
submitted and the round failed as a timeout. The original file, `/tmp/verdict.qHSLEy`, was lost when the machine
restarted. This copy was taken from the session that had read it.

- Verdict: changes. Report: "Two recovery and disclosure cases need changes. The existing tests cover provider changes during turns and recovery after saves separately, but miss grant changes between turns and sensitive confirmations during recovery."

| Finding | Task | Reviewer's text | Fix |
|---|---|---|---|
| F-1 A grant can become usable again after a provider switch | phase-4-task-2 | crates/sebenza-server/src/services/diagram_chat/mod.rs:322,399-446 ends stale grants only when accepting a message. Grant an item on provider A, switch to B and grant an item there without sending a message, then return to A. The next accept sees A as current and silently reuses the original A grant. The same issue occurs when granting a changed revision and then restoring the old content. Reconcile and persist stale grants when granting, before the duplicate check, and test both round trips without an intervening turn in TS-26. | 9222e34 |
| F-2 Crash recovery loses the sensitive confirmation in the Apply audit | phase-5-task-1 | crates/sebenza-server/src/services/diagram_chat/apply.rs:205-209,282-291,410-412 persists an empty confirmed list before saving and fills it only after Point::Saved. A crash at that point causes settle_apply to audit the recovered save with no confirmed kinds, contrary to TS-36. Persist the confirmed kinds from the exact fields being saved before writing, or reconstruct them using the same scanner on the verified saved diagram during recovery. Extend TS-19 with a confirmed sensitive save and assert the recovered audit kinds and single save. | f119e62 |

## Changes since the first code review

The operator approved the design at hash `ea3a7a0c2144501961b9c101b1a74184895ff9172fb830295e962b1573b9e5e8`.

| Commit | Change |
|---|---|
| 9222e34, f119e62 | Fix findings F-1 and F-2 |
| 8bd06c1 | When a grant ends for any reason, messages from turns that used it are not sent again |
| 382d1ba | The helper says one fixed sentence about planted instructions |
| f7c8e15 | More live tests: planted instructions in new places, and a small change to a large diagram |
| da0f7b3, 3e598f0 | The open editor stays open on what was applied. Unsaved edits and names being typed block Apply; an edit begun while Apply runs is kept, and saving it offers "Load theirs" or "Keep mine" |
| a50c381, d07f936, 2b0caae | The helper runs on Linux only |
| 325f601, a2aeec1 | Clippy: one error in `sebenza-cli` (`parse_no_args`), two warnings in a test |

The operator asked for these points to be checked in particular:

1. The file-read confinement and the operating system refusal.
2. The rule for ended grants (8bd06c1) and the injection fix (382d1ba).
3. That nothing is saved until the operator applies a proposal, and the provider consent rules.
4. The editor update: unsaved edits, a name still being typed, and the choice between "Load theirs" and "Keep mine".
5. The clippy fix.

## Code review round 1 of 3 (accepted by the daemon, at 4574fa4)

Verdict: changes. The reviewer did not check live confinement or injection.

| Finding | Severity | Task | Fix |
|---|---|---|---|
| F-1 A provider switch seen only by the chat view can still revive grants | High | phase-4-task-2 | eaa823c. Reading the chat, startup and the hourly pass end such grants, and those whose item changed |
| F-3 A message not sent before can enter history on several providers | High | phase-4-task-2 | eaa823c. It records the provider and grants of the turn that first sends it |
| F-4 Message consent can refer to text the operator has replaced | Medium | phase-6-task-2 | ad9bf6f. Also for a diagram that is no longer chosen, and for text typed while the message before it is sent |

Also changed since, at the operator's request: a proposed UML change can be shown full screen like a BPMN one, and a full-screen editor stays so when a proposal is applied.

## Code review round 2 of 3 (accepted by the daemon, at 7401195)

Verdict: changes. F-3, F-4 and the full-screen changes are resolved. One finding, and one test that failed once.

| Finding | Severity | Task | Fix |
|---|---|---|---|
| F-1 A grant shown as ended during a running turn can become live again | High | phase-4-task-2 | 0916cd9. The stored grants are the only copy, and an end that was seen is saved by grant id under the conversation lock |
| TS-36 failed once, then passed | - | phase-4-task-2 | f919510. A read while the file was being saved reported it as damaged. It is now read again |

Found while fixing F-1, and fixed in 0916cd9:

- A turn that waited for a slot, and the one retry, were not checked again before they were sent.
- A change that stopped a turn, refused a grant or made a proposal stale did not end the grant.
- A flagged message could be sent after its own grant had ended.
- A turn whose sender disconnected, or whose result could not be saved, showed as running for up to an hour.

Left as it is: an item that cannot be read for any reason ends its grant. It fails safe; the operator has to allow it again.

## Code review round 3 of 3 (accepted by the daemon, at 8500dbe)

Verdict: changes. F-1 is resolved. No round is left, so the track has no accepted review.

| Finding | Severity | Task | Fix |
|---|---|---|---|
| F-5 Successful Apply leaves the previous revision's disclosure grant live | High | phase-5-task-1 | Open, waiting for the operator's decision |

The grant for the diagram's old text ends the next time the chat is read, not in the step that records the Apply. If the old text is put back before then, it can be sent without asking again.
