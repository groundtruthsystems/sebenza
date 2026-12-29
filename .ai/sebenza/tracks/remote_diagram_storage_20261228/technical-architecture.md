# Technical Architecture: Remote shared diagram storage

Part of [design.md](./design.md).

## Narrative

The feature runs inside the existing daemon and adds no service. Only `sebenza-server` depends on the official `google-cloud-storage` crate, version 1.6.0. Metadata calls use gRPC; content upload and download use HTTPS.

The library sets no time limit that covers a whole call, so the adapter wraps every call in its own. A write that times out counts as a lost response; a read that times out counts as unavailable.

Credentials are read, and clients built, at the first remote call. Missing or expired credentials fail that call with a sign-in hint, never daemon start. After an authentication error (HTTP 401, gRPC `Unauthenticated`) the adapter discards the client, so signing in works without a restart.

Pending force-unlock intents are reconciled after a lost response, once on a blocking thread after the daemon starts listening, and before the next force unlock. There is no polling, and with nothing pending no client is built. If GCS is unreachable, they stay pending until the next of these.

Remote work has daemon-wide limits, taken before a blocking thread is used and held until its work ends, so a slow bucket cannot starve local diagrams.

Settings load once at start, so changing or removing the bucket takes effect after a restart.

The two-machine check against real GCS is an ignored test, reported as **not run**.

## Diagram

The operator's deployment diagram, extended with a second computer as in the approved solution design.

```mermaid
flowchart TB
  %% sebenza:kind deployment
  %% sebenza:format 1
  subgraph d1 ["«node» GCP"]
    subgraph d3 ["«node» GCS Bucket"]
      b1[("«database» Diagrams with lock metadata")]
    end
  end
  subgraph d2 ["«device» User Computer"]
    c2["«component» Sebenza daemon"]
    b2[("«database» Local diagrams and journal")]
  end
  subgraph d4 ["«device» Second User Computer"]
    c3["«component» Sebenza daemon"]
  end
  d3 ---|"HTTPS"| d2
  d3 ---|"HTTPS"| d4
  c2 -.->|"«use»"| b2
  c2 -.->|"«use»"| b1
  c3 -.->|"«use»"| b1
```

## Limits and targets

"P" is one privacy check (`GetBucket`). Latencies assume 50 to 300 ms per GCS call and are not measured.

| Item | Time limit | GCS calls, normal case | Expected |
|---|---|---|---|
| One metadata call, update or delete | 10 s | 1 | under 0.3 s |
| One list page (1,000 names, with metadata) | 15 s | 1 | under 1 s |
| One content read, at most `MAX_FILE_BYTES` (about 264 KiB) | 20 s | 1 | under 1 s |
| One upload, a single request | 30 s | 1 | under 1 s |
| List, warm cache | 60 s overall | P, list | under 1 s |
| List, cold, N diagrams | 60 s overall; one listing at a time, another waits up to 10 s; 8 reads at once on scoped threads; keeps what it fetched | P, list, N reads | 500 diagrams: 3 to 20 s |
| Open | per call | P, stat, read | under 1 s |
| Create, copy | per call | P, list for the soft limit, P, upload | 0.2 to 2 s |
| Lock, release, force unlock | per call | P, stat, P, update | 0.2 to 1.5 s |
| Save, delete | per call | P, stat, read, P, write | 0.3 to 2 s |
| Remote operations other than listing | 4 at once per daemon; after 10 s waiting, `remote_unavailable` | none | none |
| Re-read after an unclear write | per call | P, stat | under 0.6 s |

## Client verification

From the crate sources in `~/.cargo/registry/src/*/`: `S` is `google-cloud-storage-1.6.0/src`, `G` is `google-cloud-gax-1.5.0/src`, `I` is `google-cloud-gax-internal-0.7.7/src`, `A` is `google-cloud-auth-1.4.0/src`.

| Requirement | Evidence | Verdict |
|---|---|---|
| Public access prevention is readable | `S/generated/gapic/model.rs:6292` | Yes, a string; unset is empty, not `inherited`. Accept only `enforced` |
| Both preconditions on get, update, delete | `S/generated/gapic/builder.rs:1365,1401,1561,1597,977,1013` | Yes |
| Both preconditions on upload | `S/storage/write_object.rs:109,164` | Yes; generation 0 means "must not exist" |
| Update replaces the whole metadata map | `S/generated/gapic/builder.rs:1644` | A field mask exists; replacement is **not proven**. Compare the returned map with the one sent |
| Write retries can be disabled | `G/retry_policy.rs:293`; `S/storage/write_object.rs:674` | Yes, per request, for both clients |
| No lower layer resends a write | `reqwest-0.12.28/src/retry.rs:258`; `tonic-0.14.5/src/transport/channel/service/reconnect.rs`; `A/retry.rs:69` | None found by reading; not tested |
| Definite refusals | `I/grpc/from_status.rs:46-69`; `I/http.rs:376-392` | Permission denied, not found, failed precondition. gRPC errors by status code; upload and download errors by `http_status_code()` (401, 403, 404, 412), because GCS's JSON errors may lack the `status` field the crate maps from |
| Certainly not sent | `I/grpc/from_status.rs:50`; `I/http.rs:352` | Connect, authentication and request-building errors only |
| Lost response | `I/grpc/from_status.rs:47-56`; `S/storage/perform_upload/unbuffered.rs:131` | Everything else, including decode errors, which can follow a successful upload |
| Whole-call time limit | `S/storage/perform_upload/unbuffered.rs:116` | Missing; wrap calls in `tokio::time::timeout` |
| Library logging is safe | `S/generated/gapic/tracing.rs:40` | Not if `GOOGLE_CLOUD_RUST_LOGGING=true`: it records metadata. Filter it off |
| Dependency weight | Trial lockfile in a scratch copy | 276 to 342 packages; `reqwest` and `sha2` duplicated; `cargo audit` found no vulnerability; not compiled yet |

## Decisions

- No automatic retries on any call; delete by match preconditions only; verify returned metadata after every metadata write.
- Install no TLS provider: each layer of the client falls back to `ring` by itself.
- The fake checks both preconditions atomically, never reuses a generation, resets the metageneration to 1 on each content write and raises it on each metadata update, and fails a replace of a deleted object as a precondition (GCS answers 412).
- The fake injects faults: not sent, lost before applying, lost after applying, applied late, pauses for interleaving, and a privacy change.
- One `tracing` event per GCS call: operation, diagram id, duration, outcome. No content, metadata, labels, tokens or provider messages.

## Risks

- Real GCS may differ, above all in metadata replacement and error codes; fail closed on doubt.
- Uploads, downloads and sign-in trust bundled certificate roots and gRPC the system's, so a proxy may break only one; document it.
- A timed-out write may land later; never resend, re-read, and keep the journal intent pending.
- Cold listings on slow links can exceed 60 seconds; trying again continues from the cache.
- The dependency tree grows; check the build on Rust 1.89 and the three release targets.
