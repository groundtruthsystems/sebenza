import type { InboxRequest } from "./api-contract";
import { worktreeLabel } from "./inbox-collab";
import { statusTone } from "./InboxRequestCard";

/** One request as a line of the split layout's list. Everything else about
 *  it, decisions included, is in the reading pane. */
export default function InboxRequestRow({
  request: r,
  selected,
  triaging,
  onselect,
}: {
  request: InboxRequest;
  selected: boolean;
  /** A triage job is queued or running for this request. */
  triaging: boolean;
  onselect: () => void;
}) {
  return (
    <button
      type="button"
      data-request-row={r.requestId}
      aria-current={selected ? "true" : undefined}
      onClick={onselect}
      className={`w-full shrink-0 text-left rounded-md border px-3 py-2 flex flex-col gap-1 cursor-pointer text-primary focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent ${
        selected ? "border-accent bg-hover" : "border-edge bg-transparent hover:bg-hover"
      }`}
    >
      <span className="w-full truncate text-xs font-semibold">{r.title}</span>
      <span className="w-full flex items-center gap-1.5 text-[10px] text-muted">
        <span className={`px-1 rounded border ${statusTone[r.status]}`}>{r.status}</span>
        {r.flagged && <span className="px-1 rounded border border-danger text-danger">flagged</span>}
        {triaging && <span className="text-accent">triaging…</span>}
        <span className="truncate">{r.worktree ? worktreeLabel(r.worktree) : "solution problem"}</span>
        <span className="ml-auto shrink-0">{r.openedAt.replace("T", " ").slice(0, 16)}</span>
      </span>
    </button>
  );
}
