// What a refused note write or import says to the operator: what failed, in
// one line naming its code, plus the daemon's detail and schema reasons.
// Category and location name a sensitive hit; the matched text is never
// sent, so it is never shown.
import { NoteRefused, type NoteRefusal } from "../../api";
import { isOperatorRequired, OPERATOR_REQUIRED_MESSAGE } from "../../operator";

/** A failure as the UI shows it. */
export interface Failure {
  code?: string;
  text: string;
  detail?: string;
  reasons: string[];
}

const TEXT: Record<string, string> = {
  too_large: "The diagram is over the 128 KiB limit.",
  dtd_forbidden: "The XML declares a DOCTYPE or an entity, which is not allowed. Remove it and try again.",
  not_xml: "The file is not well-formed UTF-8 XML.",
  schema_invalid: "The diagram is not valid BPMN 2.0.",
  di_unsupported_plane: "The layout is split across planes or uses a drill-down plane; one plane is supported.",
  di_wrong_type: "A shape or edge is drawn for the wrong kind of element.",
  di_missing: "An element has no layout (no shape or edge).",
  di_dangling: "The diagram refers to an id that does not exist.",
  item_budget_exceeded: "The item would no longer fit a solution role's context budget. Shorten or remove a note.",
  layout_unsupported: "Auto-layout cannot lay out this file: it lays out a single process without pools or lanes.",
  import_failed: "bpmn-js could not read this file.",
};

function sensitiveText(refusal: NoteRefusal): string {
  const where = [refusal.category, refusal.location].filter(Boolean).join(", ");
  return `This looks like sensitive content${where ? ` (${where})` : ""}.`;
}

/** The operator-facing form of a daemon refusal. */
export function describeRefusal(refusal: NoteRefusal): Failure {
  const code = refusal.code;
  const text =
    code === "sensitive_content" ? sensitiveText(refusal) : (code && TEXT[code]) ?? "The daemon refused the write.";
  return { code, text, detail: refusal.error, reasons: refusal.reasons ?? [] };
}

/** A client-side refusal, named by `code` like a daemon one. */
export function clientFailure(code: string, detail?: string): Failure {
  return { code, text: TEXT[code] ?? detail ?? code, detail, reasons: [] };
}

/** Any error a note write or import can throw, as the UI shows it. */
export function describeFailure(err: unknown): Failure {
  if (err instanceof NoteRefused) return describeRefusal(err.refusal);
  if (isOperatorRequired(err)) return { code: "operator_required", text: OPERATOR_REQUIRED_MESSAGE, reasons: [] };
  return { text: err instanceof Error ? err.message : String(err), reasons: [] };
}
