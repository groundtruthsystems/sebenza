import { useEffect, useState, type FormEvent } from "react";
import AgentPicker from "./AgentPicker";
import BaseDialog from "./BaseDialog";
import Btn from "./Btn";
import { pairProblem } from "./agentPair";
import { solutionApi, type AgentProfile, type FactoryAgent } from "./solutionApi";

/**
 * Choose a worktree's reviewer/test agent. It works beside the worktree's own
 * (work) agent, so it must be independent of it: another agent, or the same
 * agent on a different, at-least-as-capable model. The daemon has the final
 * say and its refusal is shown as the error.
 */
export default function ReviewerDialog({
  branch,
  work,
  initial,
  loading = false,
  error = "",
  onconfirm,
  oncancel,
}: {
  branch: string;
  /** The worktree's work agent, for the independence hint. */
  work: AgentProfile;
  initial: AgentProfile | null;
  loading?: boolean;
  error?: string;
  onconfirm: (reviewer: AgentProfile) => void;
  oncancel: () => void;
}) {
  const [agents, setAgents] = useState<FactoryAgent[]>([]);
  const [reviewer, setReviewer] = useState<AgentProfile | null>(initial);

  useEffect(() => {
    let live = true;
    solutionApi
      .agents()
      .then((r) => live && setAgents(r.agents))
      .catch(() => live && setAgents([]));
    return () => {
      live = false;
    };
  }, []);

  const problem = reviewer ? pairProblem(work, reviewer) : null;
  const canSave = !loading && reviewer !== null && problem === null;

  return (
    <BaseDialog onclose={oncancel}>
      <form
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          if (canSave && reviewer) onconfirm(reviewer);
        }}
      >
        <h2 className="text-base mb-1">Reviewer / test agent</h2>
        <p className="text-[12px] text-muted mb-4">
          Reviews and tests what {work.agent}
          {work.model ? ` (${work.model})` : ""} builds in <code>{branch}</code>.
        </p>
        <AgentPicker label="Reviewer" agents={agents} value={reviewer} reviewer onChange={setReviewer} />
        {problem && <p className="text-[12px] text-warning mt-2">{problem}</p>}
        {error && <p className="text-[12px] text-danger mt-2 whitespace-pre-wrap">{error}</p>}
        <div className="flex justify-end gap-2 mt-4">
          <Btn type="button" onClick={oncancel} disabled={loading}>
            Cancel
          </Btn>
          <Btn type="submit" variant="cta" className="flex items-center gap-1.5" disabled={!canSave}>
            {loading && <span className="spinner"></span>} Save
          </Btn>
        </div>
      </form>
    </BaseDialog>
  );
}
