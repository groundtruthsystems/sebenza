/**
 * Close a solution as complete (UC-04). Lists what the closure check found —
 * running agents, uncommitted or unpushed work, open PRs, pending handovers,
 * waiting requests — and that agents lose their request channel. Warnings
 * inform; they never block. Worktrees are left exactly as they are.
 */

import { useEffect, useState, type FormEvent } from "react";
import BaseDialog from "./BaseDialog";
import Btn from "./Btn";
import { ApiRefusal, closeSolution, fetchClosureCheck, type ClosureWarning } from "./solutionApi";
import { errorMessage } from "./utils";

const LABELS: Record<ClosureWarning["code"], string> = {
  busy: "A job is running",
  agent_running: "Agent still working",
  dirty: "Uncommitted changes",
  unpushed: "Unpushed commits",
  open_pr: "Open pull request",
  pending_handover: "Handover without a worktree",
  open_request: "Requests waiting",
  unknown: "Could not be checked",
};

export default function SolutionCloseDialog({
  id,
  title,
  onCancel,
  onClosed,
}: {
  id: string;
  title: string;
  onCancel: () => void;
  onClosed: () => void;
}) {
  const [warnings, setWarnings] = useState<ClosureWarning[] | null>(null);
  const [checkError, setCheckError] = useState("");
  const [note, setNote] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [scanHit, setScanHit] = useState("");

  useEffect(() => {
    fetchClosureCheck(id)
      .then(setWarnings)
      .catch((err: unknown) => {
        setWarnings([]);
        setCheckError(errorMessage(err));
      });
  }, [id]);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setSaving(true);
    setError("");
    try {
      await closeSolution(id, note, scanHit !== "");
      onClosed();
    } catch (err) {
      if (err instanceof ApiRefusal && err.code === "scan_warning") {
        setScanHit(err.message);
      } else if (err instanceof ApiRefusal && err.code === "busy") {
        setError("A solution job is running. Wait for it to finish, then close.");
      } else {
        setError(errorMessage(err));
      }
    } finally {
      setSaving(false);
    }
  }

  return (
    <BaseDialog onclose={onCancel} wide>
      <form onSubmit={(e) => void submit(e)}>
        <h2 className="text-base mb-1">Close as complete</h2>
        <p className="text-[13px] text-muted mb-4">
          “{title || "Untitled solution"}” leaves the menu and is archived read-only. Its
          worktrees are not touched, and their agents can no longer raise requests through it.
          You can reopen it later.
        </p>
        <div className="mb-4" aria-live="polite">
          {warnings === null ? (
            <p className="text-xs text-muted">Checking the worktrees…</p>
          ) : warnings.length === 0 ? (
            <p className="text-xs text-muted">{checkError || "Nothing outstanding."}</p>
          ) : (
            <ul className="text-xs flex flex-col gap-1" data-testid="closure-warnings">
              {warnings.map((w, i) => (
                <li key={`${w.code}-${i}`} data-code={w.code}>
                  <span className="font-medium text-primary">{LABELS[w.code]}</span>
                  {w.project && (
                    <span className="text-muted">
                      {" "}
                      · {w.project}
                      {w.branch ? ` ${w.branch}` : ""}
                    </span>
                  )}
                  <span className="block text-muted">{w.detail}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
        <label className="block text-xs text-muted mb-1" htmlFor="close-note">
          Note (optional)
        </label>
        <textarea
          id="close-note"
          className="w-full min-h-20 text-sm bg-surface border border-edge rounded-md p-2 mb-3"
          value={note}
          onChange={(e) => {
            setNote(e.target.value);
            setScanHit("");
          }}
          placeholder="What shipped, where to look later…"
        />
        {scanHit && (
          <p className="text-[12px] text-warning mb-3" role="alert">
            The note looks like it holds something sensitive ({scanHit}). Close again to keep it as
            written.
          </p>
        )}
        {error && (
          <p className="text-[12px] text-danger mb-3" role="alert">
            {error}
          </p>
        )}
        <div className="flex justify-end gap-2">
          <Btn type="button" onClick={onCancel} disabled={saving}>
            Cancel
          </Btn>
          <Btn type="submit" variant="cta" disabled={saving || warnings === null}>
            {saving ? "Closing…" : scanHit ? "Close anyway" : "Close as complete"}
          </Btn>
        </div>
      </form>
    </BaseDialog>
  );
}
