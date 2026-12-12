// Importing a `.bpmn` file (UC-04). The file is untrusted. In order:
// 1. a client pre-check (size, UTF-8, DOCTYPE/ENTITY) before anything else
//    sees it;
// 2. a dry-run of the source, which refuses on size, parse, scan or a
//    model-namespace schema error. DI faults and the budget are deferred to
//    the staged candidate;
// 3. auto-layout when the DI is missing or broken, then a staging Modeler
//    loads the candidate and reserialises it;
// 4. a dry-run of the staged XML, the one that is swapped into the draft.
// The daemon stays the authority; the client rules here only refuse early.
import type { DiagramCheck, NoteRefusal } from "../../api";

/** The daemon's cap on a diagram body, in UTF-8 bytes. */
export const MAX_DIAGRAM_BYTES = 128 * 1024;

/** Why an import was refused: a daemon refusal, or a client-only code. */
export interface ImportFailure {
  code: string;
  message: string;
  refusal?: NoteRefusal;
}

export type Precheck = { ok: true; xml: string } | { ok: false; failure: ImportFailure };

const BOM = "﻿";
const DECLARATION = /<!(DOCTYPE|ENTITY)/i;
const DI_CODES = new Set(["di_missing", "di_dangling", "di_wrong_type", "di_unsupported_plane"]);
const BPMNDI_REASON = /^line \d+ BPMNDI:/;

const fail = (code: string, message: string, refusal?: NoteRefusal): { ok: false; failure: ImportFailure } => ({
  ok: false,
  failure: { code, message, refusal },
});

/** Step 1. Anywhere in the file, not just the prolog: stricter than the
 *  daemon, which is fine for a check that only refuses early. */
export function precheck(bytes: Uint8Array): Precheck {
  if (bytes.byteLength > MAX_DIAGRAM_BYTES) {
    return fail("too_large", `the file is ${bytes.byteLength} bytes; the limit is ${MAX_DIAGRAM_BYTES}`);
  }
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return fail("not_xml", "the file is not UTF-8 text");
  }
  if (DECLARATION.test(text)) return fail("dtd_forbidden", "the file declares a DOCTYPE or an entity");
  return { ok: true, xml: text.startsWith(BOM) ? text.slice(BOM.length) : text };
}

/** What a source dry-run means for the import. */
export type SourceVerdict = "pass" | "layout" | "defer" | "refuse";

const onlyLayoutReasons = (reasons: string[] | undefined) =>
  !!reasons && reasons.length > 0 && reasons.every((r) => BPMNDI_REASON.test(r));

const isDiFault = (refusal: NoteRefusal) =>
  DI_CODES.has(refusal.code ?? "") || (refusal.code === "schema_invalid" && onlyLayoutReasons(refusal.reasons));

/** Step 2. DI faults are repaired by layout, the budget is judged on the
 *  staged XML, and anything else refuses the file. */
export function classifySource(check: DiagramCheck): SourceVerdict {
  if (check.kind === "ok") return "pass";
  if (isDiFault(check.refusal)) return "layout";
  if (check.refusal.code === "item_budget_exceeded") return "defer";
  return "refuse";
}

/** The steps the import runs, injected so the order can be observed. */
export interface ImportSteps {
  dryRun(xml: string): Promise<DiagramCheck>;
  /** True when the file carries a diagram (DI) at all. */
  hasLayout(xml: string): Promise<boolean>;
  /** Generated DI; throws when the file is beyond auto-layout. */
  layout(xml: string): Promise<string>;
  /** The candidate loaded into a staging Modeler and saved back out. */
  stage(xml: string): Promise<string>;
}

export type ImportResult = { kind: "swap"; xml: string } | { kind: "refused"; failure: ImportFailure };

const refused = (failure: ImportFailure): ImportResult => ({ kind: "refused", failure });
const fromDaemon = (refusal: NoteRefusal): ImportResult =>
  refused({ code: refusal.code ?? "refused", message: refusal.error, refusal });
const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err));

/** Steps 3 and 4, from a source that may go on. */
async function stageAndCheck(xml: string, laidOut: boolean, steps: ImportSteps): Promise<ImportResult> {
  let candidate = xml;
  if (laidOut) {
    try {
      candidate = await steps.layout(xml);
    } catch (err) {
      return refused({ code: "layout_unsupported", message: messageOf(err) });
    }
  }
  let staged: string;
  try {
    staged = await steps.stage(candidate);
  } catch (err) {
    return refused({ code: laidOut ? "layout_unsupported" : "import_failed", message: messageOf(err) });
  }
  const check = await steps.dryRun(staged);
  if (check.kind === "ok") return { kind: "swap", xml: staged };
  if (laidOut && isDiFault(check.refusal)) return refused({ code: "layout_unsupported", message: check.refusal.error });
  return fromDaemon(check.refusal);
}

/** Run the whole import of `bytes`; nothing here touches the live draft. */
export async function importDiagram(bytes: Uint8Array, steps: ImportSteps): Promise<ImportResult> {
  const pre = precheck(bytes);
  if (!pre.ok) return refused(pre.failure);
  const source = await steps.dryRun(pre.xml);
  const verdict = classifySource(source);
  if (verdict === "refuse" && source.kind === "refused") return fromDaemon(source.refusal);
  const laidOut = verdict === "layout" || (verdict === "defer" && !(await steps.hasLayout(pre.xml)));
  return stageAndCheck(pre.xml, laidOut, steps);
}
