// Stub: phase-9-task-3 implements the import pipeline.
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

export function precheck(_bytes: Uint8Array): Precheck {
  return { ok: true, xml: "" };
}

/** What a source dry-run means for the import. */
export type SourceVerdict = "pass" | "layout" | "defer" | "refuse";

export function classifySource(_check: DiagramCheck): SourceVerdict {
  return "pass";
}

/** The steps the import runs, injected so the order can be observed. */
export interface ImportSteps {
  dryRun(xml: string): Promise<DiagramCheck>;
  hasLayout(xml: string): Promise<boolean>;
  layout(xml: string): Promise<string>;
  stage(xml: string): Promise<string>;
}

export type ImportResult = { kind: "swap"; xml: string } | { kind: "refused"; failure: ImportFailure };

export async function importDiagram(_bytes: Uint8Array, _steps: ImportSteps): Promise<ImportResult> {
  return { kind: "refused", failure: { code: "stub", message: "stub" } };
}
