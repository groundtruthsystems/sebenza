# Technical Architecture — BPMN diagram notes ([design](./design.md))

## Narrative
No new service, store or deployment unit is added. The feature is code inside the existing loopback `sebenza-server` and its embedded SPA.

**XML stack.** A pure-Rust `roxmltree` pre-pass rejects DOCTYPE and ENTITY, caps depth and elements, and feeds the plane-DI rules. libxml2 then validates against the XSDs; no mature pure-Rust XSD validator exists. The `libxml` crate may link only a system libxml2 and hide `XML_PARSE_NONET`. The **first task is therefore a link spike**: build libxml2 from vendored source on every release target and reach those options through FFI. If the spike fails, the operator decides; there is no silent dynamic-link fallback.

**Concurrency and state.** Validation runs before the item lock is taken, on `spawn_blocking`, behind a semaphore of 2. libxml2's global state is initialised once, and the schemas are compiled once. Nothing else in the daemon uses libxml2.

**Frontend.** `dompurify` is already a dependency. The new exact-pinned packages are `bpmn-js` and `bpmn-auto-layout`. They load with their CSS and fonts as a lazy `import()` chunk served from the embedded SPA, never from a CDN.

## Diagram
```mermaid
flowchart TB
  subgraph Host["Operator machine - loopback only"]
    subgraph Browser
      SPA["React SPA - core bundle"]
      subgraph Lazy["Lazy chunk - import(), embedded"]
        BJS["bpmn-js Viewer/Modeler + CSS"]
        BAL["bpmn-auto-layout"]
      end
      DP["DOMPurify - SVG export"]
    end
    subgraph Daemon["sebenza-server 127.0.0.1:5111"]
      BL["Body limit - note POST/PUT, validate only"]
      subgraph Blk["spawn_blocking, semaphore 2, no lock"]
        PRE["roxmltree pre-pass + caps"]
        XSD["libxml2 XSD - vendored, NONET, no DTD"]
        PLN["Plane-DI rules"]
      end
      ADM["Admission + writes under item lock"]
    end
    subgraph Disk["Local disk"]
      DRAFT["item draft .md"]
      EVT["events.jsonl"]
      CFG["~/.ai/sebenza.yaml"]
    end
    CLI["sebenza-cli"]
  end
  SPA --> BJS --> BAL
  BJS --> DP
  SPA -- "HTTP JSON" --> BL
  CLI -- HTTP --> BL
  BL --> PRE --> XSD --> PLN --> ADM
  ADM --> DRAFT
  ADM --> EVT
  CFG --> ADM
```

## Decisions
- **XSD.** libxml2 is built from vendored source with zlib, iconv and lzma off, linked statically, and wrapped by the pure `BpmnValidator` port. The no-network option, entity substitution off, no DTD load and an erroring entity loader are pinned and tested. The link spike is done when all three targets build, including the aarch64 cross toolchain if `release.yml` cross-compiles, and the link check shows no dynamic libxml2 or zlib.
- **Body limit.** `2 × MAX_DIAGRAM_BYTES + 8 KiB` is set on the note POST and PUT routes and on dry-run only. Every other route keeps axum's 2 MiB default. Factor 2 is the worst-case JSON escaping of valid XML, and the 413 maps to `ApiError` `too_large`.
- **CI and docs.** `ci.yml` gains a Linux x86_64, Linux aarch64 and macOS matrix with a static-link check. `tech-stack.md` and the contributor setup list the C toolchain.
- **Role budgets (Q8).** Optional keys with conservative defaults (design Terms, Role budget). A CLI with neither a byte-level tokenizer nor an exact counter cannot be configured.
- **NFR guidance (not gates).** Validation of 128 KiB in about 20 ms, and admission p95 around 150 ms for 20 notes and 5 roles. The lazy chunk stays out of the core bundle. Measure before optimising.

## Risks
- The libxml2 build adds a C toolchain, larger binaries and a CVE stream to track (design Q8).
- libxml2 hardening can regress on an upgrade. Mitigation: permanent XXE, billion-laughs and zero-connection tests.
- A blocking libxml2 call cannot be cancelled. The caps and the semaphore are the real bound, not a timeout.
- `events.jsonl` growth: the fold must stream and skip version bodies.
- Rollback: older binaries ignore `note_version` (`InboxEventKind::Unknown`) and the new keys, so a downgrade is safe.
