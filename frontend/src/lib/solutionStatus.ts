// What a worktree's box on the solution dashboard says and which colour it
// takes. Pure, so every rule can be read and tested in one place.
import type { InboxRequest } from "./api-contract/schemas";
import type { WorkspaceEntry } from "./solutionApi";

/** working: green, needs_you: orange, done: blue, inactive and closed: gray. */
export type PanelTone = "working" | "needs_you" | "done" | "inactive" | "closed";

export interface Progress {
  done: number;
  total: number;
}

export interface PanelInput {
  entry: Pick<WorkspaceEntry, "state" | "agentStatus" | "handover">;
  /** The whole solution is closed. */
  closed: boolean;
  /** Requests of this worktree waiting on the operator. */
  waiting: number;
  /** Planned tasks, or null when they could not be read. */
  progress: Progress | null;
}

export interface PanelStatus {
  tone: PanelTone;
  label: string;
}

/** The same rule as the rail badge (`awaits_operator` in inbox_service.rs). */
export function awaitsOperator(status: InboxRequest["status"]): boolean {
  return status === "open" || status === "proposed" || status === "delivery_failed";
}

export const waitingText = (n: number) => `${n} request${n === 1 ? "" : "s"} waiting on you`;

/** First match wins: closed, needs the operator, working, done, inactive. */
export function panelStatus({ entry, closed, waiting, progress }: PanelInput): PanelStatus {
  const is = (tone: PanelTone, label: string): PanelStatus => ({ tone, label });
  if (closed) return is("closed", "Closed");

  const { state } = entry;
  const agent = state === "live" ? entry.agentStatus : null;
  const planned = progress !== null && progress.total > 0;
  const finished = planned && progress.done >= progress.total;
  const paused = agent === "idle" || agent === "stopped";

  if (waiting > 0) return is("needs_you", waitingText(waiting));
  if (agent === "awaiting_permission") return is("needs_you", "Agent needs permission");
  if (agent === "error") return is("needs_you", "Agent error");
  if (state === "failed") return is("needs_you", "Worktree not created");
  if (state === "missing") return is("needs_you", "Worktree missing");
  if (state === "pending") return is("needs_you", "Handover awaits review");
  if (paused && planned && !finished) return is("needs_you", `Agent ${agent}, tasks left`);

  if (agent === "starting" || agent === "running") return is("working", "Working");
  if (state === "live" && finished) return is("done", "Done");

  if (state === "creating") return is("inactive", "Being created");
  if (state === "unavailable") return is("inactive", "Unavailable");
  if (progress === null) return is("inactive", "Progress unknown");
  if (!planned) return is("inactive", "No tasks planned");
  return is("inactive", "No agent session");
}
