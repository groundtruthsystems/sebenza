//! Validation of `diagram` note bodies: BPMN 2.0 XML with DI layout
//! (track `bpmn_diagram_notes_20261210`, FR-02, FR-03).
//!
//! [`BpmnValidator::validate`] runs steps 0–3 of the pipeline, in order,
//! and stops at the first failure with one reason code:
//!
//! 0. **Size** — the decoded UTF-8 byte count against [`MAX_DIAGRAM_BYTES`]
//!    before any XML code runs (`too_large`), then CRLF and lone CR to LF.
//! 1. **Hardened parse** — a pure-Rust `roxmltree` pre-pass that refuses a
//!    DOCTYPE, an entity declaration or an XInclude element
//!    (`dtd_forbidden`), anything malformed (`not_xml`), and documents
//!    deeper than [`MAX_DEPTH`] or with more than [`MAX_ELEMENTS`] elements
//!    (`too_large`). Then the sensitive-content scan (`sensitive_content`,
//!    Q7), unless the caller reports instead of refusing.
//! 2. **Schema** — libxml2 validates against the vendored OMG XSDs
//!    (`schema_invalid`, with each error's line and namespace).
//! 3. **Plane DI** — one diagram, one plane, every element drawn exactly
//!    once ([`plane`]: `di_unsupported_plane`, `di_wrong_type`,
//!    `di_missing`, `di_dangling`).
//!
//! Step 4, brief admission, belongs to the write transaction, not here.
//!
//! The whole pipeline is blocking and runs behind a semaphore of
//! [`MAX_CONCURRENT_VALIDATIONS`]; async callers wrap it in
//! `spawn_blocking`. libxml2 is initialised and the schemas are compiled
//! once per process; libxml2 never loads a DTD and never touches the
//! network (see [`schema`]).

mod layout;
mod plane;
mod prepass;
mod schema;

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use crate::domain::note_codec::normalize_newlines;
use crate::services::content_scan::{ScanFinding, scan_findings};

pub use crate::domain::note_codec::MAX_DIAGRAM_BYTES;
pub use layout::{
    EdgePosition, Point, Positions, ShapePosition, has_layout, layout_problems, write_layout,
};
pub use schema::{PARSE_OPTIONS, vendored_schema};

/// Deepest element nesting the pre-pass accepts (the root is depth 1).
pub const MAX_DEPTH: usize = 64;
/// Most elements the pre-pass accepts in one diagram.
pub const MAX_ELEMENTS: usize = 10_000;
/// Validations that may run at once (NFR-02).
pub const MAX_CONCURRENT_VALIDATIONS: usize = 2;
/// Most schema errors reported in one `schema_invalid` refusal.
pub const MAX_SCHEMA_REASONS: usize = 20;

/// What step 1 does with a sensitive-content hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMode {
    /// Refuse with `sensitive_content` (the default for every write).
    Refuse,
    /// Carry on and return the findings: the operator has confirmed (Q7).
    Report,
}

/// A body that passed steps 0–3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validated {
    /// The body with line ends normalised to LF: the bytes to store.
    pub xml: String,
    /// Scan hits, only ever non-empty under [`ScanMode::Report`].
    pub findings: Vec<ScanFinding>,
}

/// Which schema an XSD error belongs to: the process model, or the layout
/// (BPMNDI and the DC and DI schemas it builds on).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaNamespace {
    Model,
    Bpmndi,
}

impl SchemaNamespace {
    /// `model` or `BPMNDI`, as the reasons name them.
    pub fn as_str(self) -> &'static str {
        match self {
            SchemaNamespace::Model => "model",
            SchemaNamespace::Bpmndi => "BPMNDI",
        }
    }
}

/// One XSD error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaIssue {
    /// 1-based line in the normalised body; 0 when libxml2 gave none.
    pub line: u32,
    pub namespace: SchemaNamespace,
    /// libxml2's message, trimmed and bounded.
    pub message: String,
}

/// Why a diagram was refused. [`Rejection::code`] is the API's `code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    /// Over [`MAX_DIAGRAM_BYTES`], or over a pre-pass cap.
    TooLarge(String),
    /// A DOCTYPE, entity declaration or external reference.
    DtdForbidden(String),
    /// Not well-formed XML, or not UTF-8.
    NotXml(String),
    /// Breaks the BPMN 2.0 XSDs.
    SchemaInvalid(Vec<SchemaIssue>),
    DiUnsupportedPlane(String),
    DiWrongType(String),
    DiMissing(String),
    DiDangling(String),
    /// A scan hit; never carries the matched text.
    SensitiveContent(Vec<ScanFinding>),
    /// The validator itself failed (the schemas did not compile, or libxml2
    /// could not allocate). Not the client's fault.
    Internal(String),
}

impl Rejection {
    /// The stable machine code.
    pub fn code(&self) -> &'static str {
        match self {
            Rejection::TooLarge(_) => "too_large",
            Rejection::DtdForbidden(_) => "dtd_forbidden",
            Rejection::NotXml(_) => "not_xml",
            Rejection::SchemaInvalid(_) => "schema_invalid",
            Rejection::DiUnsupportedPlane(_) => "di_unsupported_plane",
            Rejection::DiWrongType(_) => "di_wrong_type",
            Rejection::DiMissing(_) => "di_missing",
            Rejection::DiDangling(_) => "di_dangling",
            Rejection::SensitiveContent(_) => "sensitive_content",
            Rejection::Internal(_) => "internal",
        }
    }

    /// Machine-readable detail for the API's `reasons`: one entry per
    /// schema error (`line <n> <namespace>: <message>`); empty otherwise.
    pub fn reasons(&self) -> Vec<String> {
        match self {
            Rejection::SchemaInvalid(issues) => issues
                .iter()
                .map(|i| format!("line {} {}: {}", i.line, i.namespace.as_str(), i.message))
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rejection::TooLarge(m)
            | Rejection::DtdForbidden(m)
            | Rejection::NotXml(m)
            | Rejection::DiUnsupportedPlane(m)
            | Rejection::DiWrongType(m)
            | Rejection::DiMissing(m)
            | Rejection::DiDangling(m)
            | Rejection::Internal(m) => f.write_str(m),
            Rejection::SchemaInvalid(issues) => write!(
                f,
                "the diagram is not valid BPMN 2.0 ({} schema error{})",
                issues.len(),
                if issues.len() == 1 { "" } else { "s" }
            ),
            Rejection::SensitiveContent(findings) => {
                let kinds: Vec<&str> = findings.iter().map(|f| f.kind).collect();
                write!(
                    f,
                    "the diagram looks like it contains sensitive content ({}); the operator must confirm it",
                    kinds.join(", ")
                )
            }
        }
    }
}

impl std::error::Error for Rejection {}

/// Counters for tests and diagnostics. They never hold diagram content.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValidatorStats {
    /// Bodies that reached the step-1 parser.
    pub prepass_runs: usize,
    /// Bodies that reached libxml2 (step 2).
    pub libxml2_runs: usize,
    /// Times libxml2 asked to load an external resource while parsing a
    /// diagram (always refused).
    pub fetch_attempts: usize,
    /// Most validations ever inside the pipeline at once.
    pub peak_concurrency: usize,
}

#[derive(Default)]
struct Counters {
    prepass_runs: AtomicUsize,
    libxml2_runs: AtomicUsize,
    fetch_attempts: AtomicUsize,
    peak: AtomicUsize,
}

/// A counting semaphore for blocking threads.
struct Permits {
    in_use: Mutex<usize>,
    freed: Condvar,
    max: usize,
}

struct Permit<'a>(&'a Permits);

impl Permits {
    fn new(max: usize) -> Self {
        Self {
            in_use: Mutex::new(0),
            freed: Condvar::new(),
            max,
        }
    }

    /// Blocks until a permit is free; returns it and how many are in use.
    fn acquire(&self) -> (Permit<'_>, usize) {
        let mut n = self.in_use.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= self.max {
            n = self.freed.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        (Permit(self), *n)
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut n = self.0.in_use.lock().unwrap_or_else(|e| e.into_inner());
        *n -= 1;
        self.0.freed.notify_one();
    }
}

type HoldHook = Arc<dyn Fn() + Send + Sync>;

/// The diagram validator. Cheap to create: the compiled schemas are shared
/// process-wide. Each instance has its own semaphore and counters; the
/// daemon uses [`BpmnValidator::shared`].
pub struct BpmnValidator {
    schemas: &'static schema::Schemas,
    permits: Permits,
    counters: Counters,
    hold: Option<HoldHook>,
}

impl BpmnValidator {
    /// A validator with its own semaphore of [`MAX_CONCURRENT_VALIDATIONS`].
    /// Fails only if the vendored schemas do not compile.
    pub fn new() -> Result<Self, Rejection> {
        Ok(Self {
            schemas: schema::Schemas::get().map_err(|e| Rejection::Internal(e.clone()))?,
            permits: Permits::new(MAX_CONCURRENT_VALIDATIONS),
            counters: Counters::default(),
            hold: None,
        })
    }

    /// The process-wide validator, so the semaphore bounds every caller.
    pub fn shared() -> Result<&'static BpmnValidator, Rejection> {
        static SHARED: OnceLock<Result<BpmnValidator, Rejection>> = OnceLock::new();
        SHARED
            .get_or_init(BpmnValidator::new)
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Test hook: `hook` runs while a validation holds its permit, before
    /// any step, so tests can observe the semaphore.
    #[doc(hidden)]
    pub fn with_hold_hook(mut self, hook: HoldHook) -> Self {
        self.hold = Some(hook);
        self
    }

    /// A snapshot of the counters.
    pub fn stats(&self) -> ValidatorStats {
        let c = &self.counters;
        ValidatorStats {
            prepass_runs: c.prepass_runs.load(Ordering::SeqCst),
            libxml2_runs: c.libxml2_runs.load(Ordering::SeqCst),
            fetch_attempts: c.fetch_attempts.load(Ordering::SeqCst),
            peak_concurrency: c.peak.load(Ordering::SeqCst),
        }
    }

    /// [`validate`](Self::validate) for raw bytes: non-UTF-8 is `not_xml`.
    pub fn validate_bytes(&self, bytes: &[u8], scan: ScanMode) -> Result<Validated, Rejection> {
        if bytes.len() > MAX_DIAGRAM_BYTES {
            return Err(too_large(bytes.len()));
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|_| Rejection::NotXml("the diagram is not UTF-8 text".to_string()))?;
        self.validate(text, scan)
    }

    /// Runs steps 0–3 on `xml`. Blocking: may wait for a permit.
    pub fn validate(&self, xml: &str, scan: ScanMode) -> Result<Validated, Rejection> {
        self.run(xml, scan, plane::check)
    }

    /// [`validate`](Self::validate) for a diagram whose layout is still to be
    /// made, which must be one process without pools or lanes.
    pub fn validate_model(&self, xml: &str, scan: ScanMode) -> Result<Validated, Rejection> {
        self.run(xml, scan, plane::check_model)
    }

    fn run(
        &self,
        xml: &str,
        scan: ScanMode,
        last_step: fn(&roxmltree::Document<'_>) -> Result<(), Rejection>,
    ) -> Result<Validated, Rejection> {
        // Step 0 runs before the permit: refusing on size never waits.
        if xml.len() > MAX_DIAGRAM_BYTES {
            return Err(too_large(xml.len()));
        }
        let (_permit, in_use) = self.permits.acquire();
        self.counters.peak.fetch_max(in_use, Ordering::SeqCst);
        if let Some(hold) = &self.hold {
            hold();
        }
        let normalised = normalize_newlines(xml);

        self.counters.prepass_runs.fetch_add(1, Ordering::SeqCst);
        let doc = prepass::parse(&normalised)?;
        let findings = scan_findings(&normalised);
        if scan == ScanMode::Refuse && !findings.is_empty() {
            return Err(Rejection::SensitiveContent(findings));
        }

        self.counters.libxml2_runs.fetch_add(1, Ordering::SeqCst);
        let outcome = self.schemas.validate(prepass::without_bom(&normalised))?;
        self.counters
            .fetch_attempts
            .fetch_add(outcome.fetch_attempts, Ordering::SeqCst);
        if !outcome.issues.is_empty() {
            let issues = outcome
                .issues
                .into_iter()
                .map(|i| schema::classify(i, &doc))
                .collect();
            return Err(Rejection::SchemaInvalid(issues));
        }

        last_step(&doc)?;
        drop(doc);
        Ok(Validated {
            xml: normalised,
            findings,
        })
    }
}

fn too_large(bytes: usize) -> Rejection {
    Rejection::TooLarge(format!(
        "the diagram is {bytes} bytes; the limit is {MAX_DIAGRAM_BYTES}"
    ))
}
