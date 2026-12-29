// What a refused note write or import says to the operator: what failed, in
// one line naming its code, plus the daemon's detail and schema reasons.
// Category and location name a sensitive hit; the matched text is never
// sent, so it is never shown.
import {
  DiagramChatRefused,
  LibraryRefused,
  NoteRefused,
  RemoteDiagramRefused,
  SharedDiagramRefused,
  type NoteRefusal,
} from "../../api";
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
  solution_closed: "This solution is closed, so its notes cannot change.",
  layout_unsupported: "Auto-layout cannot lay out this file: it lays out a single process without pools or lanes.",
  import_failed: "bpmn-js could not read this file.",
};

/** Where a library refusal needs words of its own. */
const LIBRARY_TEXT: Record<string, string> = {
  too_large: "The component is over the 64 KiB limit.",
  invalid_component: "The component has a value the library does not accept.",
  name_taken: "The library already has a component of this type with that name.",
  stale_revision: "The component changed since it was loaded; the list was read again.",
  component_not_found: "The component is no longer in the library; the list was read again.",
  library_full: "The library is full. Delete a component first.",
  library_unavailable: "The library could not be read or written.",
};

/** Where a shared-diagram refusal needs words of its own. */
const SHARED_TEXT: Record<string, string> = {
  invalid_diagram: "The diagram has a value that is not accepted.",
  stale_revision: "The diagram changed since it was opened.",
  diagram_not_found: "The diagram is no longer there, or its file cannot be used.",
  space_full: "There is no room for another shared diagram. Delete one first.",
  diagrams_unavailable: "The shared diagrams could not be read or written.",
};

/** Where a remote-diagram refusal needs words of its own. */
const REMOTE_TEXT: Record<string, string> = {
  invalid_diagram: SHARED_TEXT.invalid_diagram,
  stale_revision: SHARED_TEXT.stale_revision,
  space_full: SHARED_TEXT.space_full,
  diagram_not_found: "The diagram no longer exists.",
  diagram_unusable: "The diagram is there, but it cannot be used.",
  diagram_locked: "Someone else holds the lock.",
  lock_required: "Lock the diagram first.",
  lock_lost: "Your lock is gone; nothing was changed.",
  lock_changed: "The lock changed after it was shown, so nothing was removed. Look at it again.",
  lock_malformed: "The diagram's lock data is damaged. Force unlock it first.",
  remote_not_configured: "Remote diagrams are not set up.",
  remote_bucket_not_private: "The bucket is not protected against public access, so Sebenza does not use it.",
  remote_space_changed: "The bucket changed since this page showed it. Nothing was saved.",
  remote_access_denied: "Google Cloud refused access to the bucket.",
  remote_privacy_unverified: "Sebenza could not check that the bucket is private, so it did nothing.",
  remote_unavailable: "The bucket could not be reached. Try again.",
  audit_unavailable: "The force unlock could not be recorded, so nothing was removed.",
  remote_outcome_unknown: "It may or may not have happened. Look at the diagram and the list before you try again.",
  diagrams_unavailable: "Something went wrong in Sebenza.",
};

/** Where a refusal of the diagram helper needs words of its own. The rest say
 *  enough themselves. */
const CHAT_TEXT: Record<string, string> = {
  too_large: "The message is over the 16 KiB limit.",
  turn_running: "The helper is still answering the last message.",
  needs_grant: "Something here looks sensitive. Nothing was sent.",
  stale_grant: "The item or the provider changed. Look at it again before you allow it.",
  not_pending: "This proposal was already decided, or it expired.",
  hash_mismatch: "This is not the proposal you were shown. It was read again.",
  stale_revision: "The diagram changed since the helper read it. Ask again.",
  approval_required: "Some changes are not ticked yet.",
  unrequested_target: "You did not pick this diagram. Confirm that it may be changed.",
  component_changed: "A shared component it uses was changed or deleted. Ask again.",
  space_full: SHARED_TEXT.space_full,
  invalid: "The daemon refused it.",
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

function reworded(failure: Failure, words: Record<string, string>): Failure {
  return { ...failure, text: (failure.code && words[failure.code]) ?? failure.text };
}

/** A client-side refusal, named by `code` like a daemon one. */
export function clientFailure(code: string, detail?: string): Failure {
  return { code, text: TEXT[code] ?? detail ?? code, detail, reasons: [] };
}

/** Any error a note write or import can throw, as the UI shows it. */
export function describeFailure(err: unknown): Failure {
  if (err instanceof NoteRefused) return describeRefusal(err.refusal);
  if (err instanceof LibraryRefused) return reworded(describeRefusal(err.refusal), LIBRARY_TEXT);
  if (err instanceof RemoteDiagramRefused) return reworded(describeRefusal(err.refusal), REMOTE_TEXT);
  if (err instanceof SharedDiagramRefused) return reworded(describeRefusal(err.refusal), SHARED_TEXT);
  if (err instanceof DiagramChatRefused) {
    const failure = describeRefusal(err.refusal);
    const own = failure.code === "sensitive_content" ? failure.text : CHAT_TEXT[failure.code ?? ""];
    return { ...failure, text: own ?? err.refusal.error };
  }
  if (isOperatorRequired(err)) return { code: "operator_required", text: OPERATOR_REQUIRED_MESSAGE, reasons: [] };
  return { text: err instanceof Error ? err.message : String(err), reasons: [] };
}
