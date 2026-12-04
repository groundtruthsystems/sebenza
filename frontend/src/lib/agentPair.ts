import type { AgentProfile } from "./solutionApi";

/**
 * Why `reviewer` cannot pair with `work`, as far as the browser can tell, or
 * null. Mirrors the obvious cases of the daemon's independence rule (BR-08):
 * the same agent needs both models set, and different. A work profile whose
 * `model` is `undefined` (not known) only gets the reviewer-side checks. Model capability is
 * judged by the daemon, whose refusal is shown when it disagrees.
 */
export function pairProblem(work: AgentProfile, reviewer: AgentProfile): string | null {
  if (reviewer.agent.toLowerCase() !== work.agent.toLowerCase()) return null;
  const rm = reviewer.model?.trim();
  if (!rm)
    return `The reviewer runs on ${reviewer.agent} like the work agent, so both need a model set, and they must differ.`;
  // `undefined`: the work agent's model is not known here; the daemon judges.
  if (work.model === undefined) return null;
  const wm = work.model?.trim();
  if (!wm)
    return `The reviewer runs on ${reviewer.agent} like the work agent, so both need a model set, and they must differ.`;
  if (rm.toLowerCase() === wm.toLowerCase())
    return `The reviewer and the work agent both run ${reviewer.agent} ${rm}; pick another agent or a more capable model.`;
  return null;
}
