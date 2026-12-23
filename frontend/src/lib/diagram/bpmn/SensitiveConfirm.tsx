import Btn from "../../Btn";
import FailureNotice from "./FailureNotice";
import type { NoteRefusal } from "../../api";
import type { Failure } from "./refusals";

const NOTE_CONSEQUENCE =
  "Saving keeps it in this note's history until the item is deleted, and solution roles will read it. Only the operator can confirm.";

/**
 * The Q7 warn-and-confirm step: the scan found something that looks like
 * PHI or a secret. Names the category and location (the daemon never sends
 * the matched text) and lets the operator save anyway or go back.
 */
export default function SensitiveConfirm({
  pending,
  failure,
  busy,
  onconfirm,
  oncancel,
  consequence = NOTE_CONSEQUENCE,
}: {
  pending: { refusal: NoteRefusal };
  failure: Failure | null;
  busy: boolean;
  onconfirm: () => void;
  oncancel: () => void;
  /** What saving it anyway leads to. */
  consequence?: string;
}) {
  const { category, location } = pending.refusal;
  return (
    <div
      role="alertdialog"
      aria-label="Sensitive content"
      className="flex flex-col gap-2 rounded border border-warning bg-warning/10 px-3 py-2 text-xs"
    >
      <p className="m-0 font-semibold">This looks like sensitive content.</p>
      <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-2">
        <dt className="text-muted">Category</dt>
        <dd className="m-0">{category ?? "unknown"}</dd>
        <dt className="text-muted">Location</dt>
        <dd className="m-0">{location ?? "unknown"}</dd>
      </dl>
      <p className="m-0 text-muted">
        {consequence}
      </p>
      <FailureNotice failure={failure} />
      <div className="flex gap-2">
        <Btn small type="button" variant="danger-outline" disabled={busy} onClick={onconfirm}>
          Save anyway
        </Btn>
        <Btn small type="button" disabled={busy} onClick={oncancel}>
          Cancel
        </Btn>
      </div>
    </div>
  );
}
