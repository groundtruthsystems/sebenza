# Code review record: first attempt (not an accepted review)

The codex reviewer finished this review, but its sandbox blocked the daemon, so no verdict was
submitted and the round failed as a timeout. The original file, `/tmp/verdict.qHSLEy`, was lost when the machine
restarted. This copy was taken from the session that had read it.

- Verdict: changes. Report: "Two recovery and disclosure cases need changes. The existing tests cover provider changes during turns and recovery after saves separately, but miss grant changes between turns and sensitive confirmations during recovery."

| Finding | Task | Reviewer's text | Fix |
|---|---|---|---|
| F-1 A grant can become usable again after a provider switch | phase-4-task-2 | crates/sebenza-server/src/services/diagram_chat/mod.rs:322,399-446 ends stale grants only when accepting a message. Grant an item on provider A, switch to B and grant an item there without sending a message, then return to A. The next accept sees A as current and silently reuses the original A grant. The same issue occurs when granting a changed revision and then restoring the old content. Reconcile and persist stale grants when granting, before the duplicate check, and test both round trips without an intervening turn in TS-26. | 9222e34 |
| F-2 Crash recovery loses the sensitive confirmation in the Apply audit | phase-5-task-1 | crates/sebenza-server/src/services/diagram_chat/apply.rs:205-209,282-291,410-412 persists an empty confirmed list before saving and fills it only after Point::Saved. A crash at that point causes settle_apply to audit the recovered save with no confirmed kinds, contrary to TS-36. Persist the confirmed kinds from the exact fields being saved before writing, or reconstruct them using the same scanner on the verified saved diagram during recovery. Extend TS-19 with a confirmed sensitive save and assert the recovered audit kinds and single save. | f119e62 |
