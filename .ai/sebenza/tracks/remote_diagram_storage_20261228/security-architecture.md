# Security Architecture: Remote shared diagram storage

Part of [design.md](./design.md).

## Narrative

Every route is checked before GCS or stored state is touched. Reads (`/status`, list, open) use the existing `check_read`: Host and Origin, no token. Create, copy, save, delete, lock, release and force unlock use the existing `Write` guard, which needs the operator token and audits success and refusal.

The lock token coordinates editors; it is not access control. A process running as the same user can use the Application Default Credentials (ADC) directly and bypass Sebenza.

The token is 32 operating-system random bytes, and creation fails if they cannot be read (the existing `random_hex` falls back to a time seed, so it is not used). Hashes are compared with the constant-time `same` from `operator_auth.rs`, moved to `common`. The acquire response carries the token once; after that it travels only in a request header, and clients never print or log it.

Bucket content is untrusted. Provider errors become fixed codes; their text is never returned or logged.

## Diagram

```mermaid
flowchart LR
  subgraph People["Operator zone"]
    WEB["Web app: token in tab storage"]
    CLI["CLI: token in 0600 file"]
  end
  subgraph Agents["Untrusted zone: worktree agents, same OS user"]
    AG["Agent or local process"]
  end
  subgraph Daemon["Daemon zone"]
    API["remote-diagrams routes"]
    SVC["Service: privacy gate, checks, locks"]
  end
  subgraph Disk["Local disk zone: owner-only files"]
    J[("Unlock journal")]
    ADC[("ADC file")]
  end
  subgraph Cloud["Google Cloud zone"]
    B[("Private bucket")]
  end
  WEB -->|"loopback HTTP; Host and Origin; operator token for changes"| API
  CLI -->|"loopback HTTP; operator token for changes"| API
  AG -->|"loopback HTTP; reads need no token"| API
  API --> SVC
  SVC -->|"file permissions"| J
  SVC -->|"file read"| ADC
  SVC -->|"HTTPS; ADC OAuth token; Google encrypts at rest"| B
  AG -.->|"residual: can read ADC if unsandboxed"| ADC
  AG -.->|"residual: HTTPS with ADC, bypasses Sebenza"| B
```

## Decisions

- `/status` returns enabled, a fixed reason code, the bucket name and an opaque space tag, which the copy action shows as its destination; never the prefix, principal or provider text.
- Listings and opens never return a token or its hash; holder names are visible to any local reader.
- Reads count bytes received, not the reported size, and refuse compressed objects; opening BPMN reruns the existing XML pre-pass.
- The CLI prints remote text as local does: control characters stripped, multi-line text inside marked fences, labelled untrusted; the web app uses the existing guarded previews.
- Beyond the shared guard, remote routes audit Host and Origin refusals (UC-05g), audit a delete result of `gone` as unconfirmed, and log confirmed sensitive findings as local does.

## Risks

- Same-user agents can bypass Sebenza through ADC; grant object roles on this bucket only and keep ADC out of sandboxes.
- Privacy can change between check and write, exposing stored content; the administrator keeps prevention `enforced`.
- A push after a delete can republish content someone removed on purpose; the new id is announced.
- The normal audit is only a log line; setup advises Cloud Audit Logs.
- Serving beyond loopback exposes tokenless reads to the network; the setup guide warns about it.

## Threat Model

"Mitigated" means by design, until implemented and tested. `T-nnn` ids are rows of the project's [threat register](../../SECURITY.md).

| ID | STRIDE | Threat | Boundary | Severity | Likelihood | Status | Mitigation |
|---|---|---|---|---|---|---|---|
| RT-01 (T-024) | Elevation of privilege | Same-user agent forges or reuses the operator token to change, delete or force unlock | Agent to operator routes | Critical | High | Open | `Write` guard and audit on every change; deters only outside a sandbox |
| RT-02 | Elevation of privilege | Same-user process uses ADC to write the bucket directly, bypassing locks, checks, gate and audit | Local disk to bucket | High | Medium | Open | Not enforceable by Sebenza; least-privilege dedicated identity, sandbox without ADC |
| RT-03 (T-020) | Information disclosure | Local process reads diagrams, holder and machine names without a token | Read routes | Medium | Medium | Accepted | `check_read` blocks rebinding and cross-origin reads; loopback default |
| RT-04 | Spoofing | A copied lock token is used to save or release as the holder | Tab storage, CLI file | Medium | Low | Mitigated | Operator token also required; `0700`/`0600`, symlinks refused, ULID-checked path, removed on release; revision check |
| RT-05 | Information disclosure | Lock token or Google credential leaks through logs, audit, errors, responses or objects | Daemon outputs | High | Low | Mitigated | Redacting type; fixed codes; no provider error text; the GCS library's own logging filtered off whatever `RUST_LOG` says; sentinel tests, CLI output included |
| RT-06 (T-005) | Information disclosure | PHI or secrets are copied to everyone who can read the bucket, and retained | Daemon to bucket | High | Medium | Accepted | Content checks and confirmation; explicit copy; no-PHI rule; removal procedure |
| RT-07 | Information disclosure | Bucket becomes public after the check, exposing the write and stored diagrams | Bucket settings | High | Low | Accepted | Fresh check at each operation and before each write; administrator duty |
| RT-08 | Tampering | Agent edits `sebenza.yaml` to point at another bucket, so later copies reach an attacker | Settings file | High | Low | Open | Restart needed; no API writes the setting; bucket shown on copy and logged at start; no endpoint setting; tokens, creates and copies bound to the space the user was shown |
| RT-09 (T-006) | Elevation of privilege | Text from another bucket writer steers an agent that reads it | Bucket to CLI to agent | High | Medium | Open | Fences, untrusted label, one-line labels, escaped JSON; fencing does not enforce |
| RT-10 (T-004, T-063) | Information disclosure | Hostile diagram or holder label runs script, loads remote images or injects terminal escapes | Bucket to web and CLI | High | Low | Mitigated | Strict Mermaid and remote-load check; React text; holder labels with control, format or bidirectional characters are malformed; the CLI strips the same set from remote text |
| RT-11 (T-035) | Denial of service | Direct writer plants BPMN with entity expansion that never passed validation | Bucket to daemon and editor | Medium | Low | Mitigated | Pre-pass on open; no XML parsing while listing; full validation on save |
| RT-12 | Repudiation | A force unlock or delete cannot be attributed across machines | Journal, audit | Medium | Medium | Accepted | Durable intent before unlock; audit of all changes; Cloud Audit Logs; labels unverified |
| RT-13 (T-035) | Denial of service | Huge or hostile bucket, or repeated tokenless reads, exhausts memory, time or cloud spend | Bucket and local clients to daemon | Medium | Medium | Mitigated | Daemon-wide limits on remote work, taken before a thread is used; listing stops at the cap; byte bounds; summary cache |
| RT-14 (T-059) | Tampering | A compromised dependency of the GCS client runs with daemon tokens and credentials | Build supply chain | High | Low | Mitigated | Official Google crate, locked version, server crate only, `cargo audit` |

## Compliance

- PHI is not permitted. No HIPAA compliance or business associate agreement is assumed.
- The content scan is a heuristic. Treat PHI found in a bucket as an incident, soft-deleted and versioned copies included.
- Holder labels are personal data (name, machine): visible to bucket readers, cleared on release, kept in local journals. The setup guide says so.
