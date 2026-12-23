// Client for the software factory's solution routes. Reads go out plain
// (the server allows same-origin GETs); every action that runs an agent,
// edits a document or decides something carries the operator token
// (./operator), never the shared control token.

import { AgentsUiConversationEventSchema } from "./api-contract/schemas";
import { operatorToken } from "./operator";
import type { AgentsUiConversationEvent } from "./types";

export type AgentProfile = { agent: string; model?: string | null };

export interface FactoryAgent {
  agent: string;
  installed: boolean;
  enforcement: "verified" | "unverified";
  canReview: boolean;
}

export interface EffectiveProfiles {
  coordinator: AgentProfile;
  designer: AgentProfile;
  solutionReviewer: AgentProfile | null;
  projectReviewer: AgentProfile | null;
}

export interface FactoryOverrides {
  coordinator?: AgentProfile;
  designer?: AgentProfile;
  reviewer?: { solution?: AgentProfile; project?: AgentProfile };
}

export interface FactoryConfig {
  solution?: { coordinator?: AgentProfile; designer?: AgentProfile; reviewer?: AgentProfile };
  project?: { reviewer?: AgentProfile };
}

export interface RoundView {
  round: { level: string; scope: string; cycle: number; round: number };
  verdict: "agreed" | "changes";
  reviewer: AgentProfile;
  problemIds: string[];
  at: string;
}

export interface ProblemView {
  problemId: string;
  requestId: string;
  title: string;
  status: "open" | "resolved";
}

export interface HandoverRejection {
  reason: "wrong_project" | "other";
  comment: string;
  by: string;
  at: string;
}

export interface HandoverCard {
  project: string;
  slug: string;
  status: "drafted" | "approved" | "deferred" | "converted" | "rejected";
  instructionHash: string;
  approvalValid: boolean;
  copyStale: boolean;
  /** Length of the instruction and its target; absent on older servers. */
  words?: number | null;
  wordLimit?: number;
  /** Set while the handover is rejected; absent on older servers. */
  rejection?: HandoverRejection | null;
}

/** One handover-chat message, rendered only as plain text. */
export interface ChatMessage {
  messageId: string;
  ts: string;
  author: string;
  role: "reviewer" | "agent" | "aborted";
  text: string;
  instructionHash: string;
}

export interface ChatThread {
  chatId: string;
  notice: string;
  messages: ChatMessage[];
}

export type JobStatus = "running" | "succeeded" | "failed" | "interrupted";

/** What a finished agent run left behind for diagnosis. */
export interface RunDetail {
  exitCode: number | null;
  signal: number | null;
  timedOut: boolean;
  elapsedMs: number;
  limitSecs: number;
  resultSubtype: string | null;
  numTurns: number | null;
  agentError: string | null;
  stderrTail: string | null;
  unparsedLines: number;
  lastUnparsedLine: string | null;
  replyExcerpt: string | null;
}

/** One attempt at a step; attempt 2 is the repair retry. */
export interface JobRun {
  runId: string;
  attempt: number;
  repairReason: string | null;
  agent: string;
  model: string | null;
  limitSecs: number;
  status: JobStatus;
  startedAt: string;
  finishedAt: string | null;
  detail: RunDetail | null;
  loggedMessages: number;
}

export interface JobStep {
  /** analyst, architect, reviewer, report, coordinator, handover */
  step: string;
  status: JobStatus;
  startedAt: string;
  finishedAt: string | null;
  runs: JobRun[];
}

export interface JobFailure {
  code: string;
  step: string | null;
  summary: string;
  hint: string | null;
  detail: RunDetail | null;
}

export interface SolutionJob {
  jobId: string;
  itemId: string;
  /** start_design, next_round, new_cycle, coordinator, draft_handovers */
  action: string;
  status: JobStatus;
  startedAt: string;
  finishedAt: string | null;
  steps: JobStep[];
  failure: JobFailure | null;
  warnings: string[];
}

/** One message of a finished run, as the daemon kept it. */
export interface RunLogMessage {
  id?: string;
  role?: string;
  kind: "text" | "thinking" | "toolUse" | "toolResult" | "truncated";
  text: string;
  status?: string;
  createdAt?: string | null;
  toolName?: string | null;
  toolCallId?: string | null;
}

/** A frame of the solution stream. */
export type SolutionStreamFrame =
  | { type: "solution.job"; job: SolutionJob | null }
  | { type: "run.event"; runId: string; event: AgentsUiConversationEvent };

export interface SolutionStreamCallbacks {
  onJob: (job: SolutionJob | null) => void;
  onRunEvent: (runId: string, event: AgentsUiConversationEvent) => void;
  /** The stream failed or closed; the caller falls back to polling. */
  onDown: () => void;
}

/** Follow an item's solution jobs: the latest record on connect and every
 *  change, plus the running agent's activity. Returns a function that closes it. */
export function connectSolutionStream(id: string, cb: SolutionStreamCallbacks): () => void {
  const scheme = window.location.protocol === "https:" ? "wss" : "ws";
  const socket = new WebSocket(`${scheme}://${window.location.host}${item(id)}/solution/stream`);
  let closedByClient = false;
  socket.addEventListener("message", (event) => {
    if (typeof event.data !== "string") return;
    let frame: { type?: string; job?: SolutionJob | null; runId?: string; event?: unknown };
    try {
      frame = JSON.parse(event.data);
    } catch {
      return;
    }
    if (frame.type === "solution.job") cb.onJob(frame.job ?? null);
    else if (frame.type === "run.event" && typeof frame.runId === "string") {
      const parsed = AgentsUiConversationEventSchema.safeParse(frame.event);
      if (parsed.success) cb.onRunEvent(frame.runId, parsed.data);
    }
  });
  const down = () => {
    if (!closedByClient) cb.onDown();
  };
  socket.addEventListener("error", down);
  socket.addEventListener("close", down);
  return () => {
    closedByClient = true;
    socket.close();
  };
}

export interface SolutionView {
  kind: string;
  state: {
    phase: string;
    cycle: number;
    round: number;
    rounds: RoundView[];
    problems: ProblemView[];
    coordinatorNotes: Record<string, string>;
    designApproval: { docHashes: Record<string, string> } | null;
  };
  roundOf: number;
  documents: Record<string, string>;
  designHash: string;
  designApprovalValid: boolean;
  handovers: HandoverCard[];
  job: { running: boolean; step?: string | null; errorCode?: string | null; error?: string | null };
  /** The latest job in full: steps, runs and an explained failure. */
  jobRecord?: SolutionJob | null;
  profiles: EffectiveProfiles | null;
}

export interface TranscriptEntry {
  turnId?: string;
  kind: "operator" | "coordinator" | "report" | "review" | "error" | "applied";
  text?: string;
  agent?: string;
  model?: string | null;
  warnings?: string[];
  noteProposals?: { note_id: string | null; type: string; title: string; body: string }[] | null;
  problemResolutions?: { problem_id: string; text: string }[] | null;
  index?: number;
  code?: string;
  error?: string;
  /** On a job failure: what the operator can do about it. */
  hint?: string | null;
  /** On a job failure: the step that failed (analyst, reviewer, ...). */
  step?: string | null;
  jobId?: string;
  round?: number;
  verdict?: string;
}

/** An API refusal: the HTTP status, the server's `code` and message. */
export class ApiRefusal extends Error {
  constructor(
    public status: number,
    public code: string | undefined,
    message: string,
  ) {
    super(message);
  }
}

async function call<T>(method: string, path: string, body?: unknown, operator = false): Promise<T> {
  const headers: Record<string, string> = {};
  if (body !== undefined) headers["content-type"] = "application/json";
  if (operator) {
    const token = await operatorToken();
    if (token) headers.authorization = `Bearer ${token}`;
  }
  const res = await fetch(path, {
    method,
    credentials: "same-origin",
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const data = (await res.json().catch(() => ({}))) as Record<string, unknown>;
  if (!res.ok) {
    throw new ApiRefusal(
      res.status,
      typeof data.code === "string" ? data.code : undefined,
      typeof data.error === "string" ? data.error : `HTTP ${res.status}`,
    );
  }
  return data as T;
}

const item = (id: string) => `/api/inbox/${encodeURIComponent(id)}`;

export const solutionApi = {
  view: (id: string) => call<SolutionView>("GET", `${item(id)}/solution`),
  transcript: (id: string) =>
    call<{ entries: TranscriptEntry[]; job: SolutionView["job"] }>("GET", `${item(id)}/coordinator/transcript`),
  say: (id: string, message: string, confirmWarnings = false) =>
    call<{ turnId: string }>("POST", `${item(id)}/coordinator/turn`, { message, confirmWarnings }, true),
  apply: (id: string, turnId: string, index: number) =>
    call<{ noteId: string }>("POST", `${item(id)}/coordinator/proposals/${encodeURIComponent(turnId)}/${index}/apply`, {}, true),
  startDesign: (id: string) => call<SolutionView>("POST", `${item(id)}/solution/start-design`, {}, true),
  review: (id: string, newCycle = false) =>
    call<SolutionView>("POST", `${item(id)}/solution/review`, { newCycle }, true),
  doc: (id: string, name: string) =>
    call<{ name: string; content: string; hash: string }>("GET", `${item(id)}/solution/docs/${name}`),
  saveDoc: (id: string, name: string, content: string, expectedHash: string) =>
    call<{ hash: string }>("PUT", `${item(id)}/solution/docs/${name}`, { content, expectedHash }, true),
  /** Resolve an escalated problem. `force` closes it whatever state its
   *  request is in (failed delivery, dismissed, an unwanted proposal). */
  resolve: (id: string, problemId: string, note: string, force = false) =>
    call("POST", `${item(id)}/solution/problems/${encodeURIComponent(problemId)}/resolve`, { note, force }, true),
  approveDesign: (id: string) => call("POST", `${item(id)}/solution/approve-design`, {}, true),
  draftHandovers: (id: string) => call("POST", `${item(id)}/handover/draft`, {}, true),
  editHandover: (id: string, slug: string, content: string, expectedHash: string) =>
    call<{ instructionHash: string }>("PUT", `${item(id)}/handover/${slug}`, { content, expectedHash }, true),
  /** Approve and create the worktree. `agents` picks its work and
   *  reviewer/test agents; unset ones default to the item's designer and
   *  project reviewer. */
  approveHandover: (
    id: string,
    slug: string,
    instructionHash: string,
    agents?: { work?: AgentProfile; reviewer?: AgentProfile },
  ) =>
    call(
      "POST",
      `${item(id)}/handover/${slug}/approve`,
      { instructionHash, ...(agents ?? {}) },
      true,
    ),
  deferHandover: (id: string, slug: string) => call("POST", `${item(id)}/handover/${slug}/defer`, {}, true),
  /** A handover's chat thread; 503 (`chat_unavailable`) while chat is off. */
  chat: (id: string, slug: string) =>
    call<{ chat: ChatThread }>("GET", `${item(id)}/handover/${slug}/chat`, undefined, true),
  /** Ask the handover chat one question. */
  ask: (id: string, slug: string, text: string) =>
    call<{ chat: ChatThread }>("POST", `${item(id)}/handover/${slug}/chat/messages`, { text }, true),
  /** Reject a handover awaiting review; `comment` is required. */
  rejectHandover: (id: string, slug: string, reason: "wrong_project" | "other", comment: string) =>
    call("POST", `${item(id)}/handover/${slug}/reject`, { reason, comment }, true),
  agents: () => call<{ agents: FactoryAgent[] }>("GET", "/api/factory/agents"),
  config: () => call<{ config: FactoryConfig; effective: EffectiveProfiles }>("GET", "/api/factory/config"),
  saveConfig: (config: FactoryConfig) => call("PUT", "/api/factory/config", config, true),
  itemAgents: (id: string) =>
    call<{ overrides: FactoryOverrides; effective: EffectiveProfiles }>("GET", `${item(id)}/factory/agents`),
  saveItemAgents: (id: string, overrides: FactoryOverrides) =>
    call<{ effective: EffectiveProfiles }>("PUT", `${item(id)}/factory/agents`, overrides, true),
  /** The item's design/review jobs, newest first. */
  jobs: (id: string) => call<{ jobs: SolutionJob[] }>("GET", `${item(id)}/solution/jobs`),
  /** One finished run's activity, as kept when it ended. */
  runLog: (id: string, jobId: string, runId: string) =>
    call<{ messages: RunLogMessage[] }>(
      "GET",
      `${item(id)}/solution/jobs/${encodeURIComponent(jobId)}/runs/${encodeURIComponent(runId)}`,
    ),
  stream: connectSolutionStream,
};

export type SolutionApi = typeof solutionApi;

// --- Solution workspaces: rail, workspace, close and reopen -----------------

/** An accepted solution as the rail and the archive list it. */
export interface SolutionSummary {
  id: string;
  title: string;
  phase: string;
  projects: string[];
  openRequests: number;
  updatedAt: string;
  closedAt: string | null;
}

export interface SolutionClosure {
  at: string;
  by: string;
  note: string | null;
  eventId: string;
}

export type WorkspaceEntryState =
  | "live"
  | "creating"
  | "failed"
  | "missing"
  | "unavailable"
  | "pending";

export interface WorkspaceEntry {
  project: string;
  projectName: string;
  prefix: string | null;
  branch: string;
  state: WorkspaceEntryState;
  worktreePath: string | null;
  handover: HandoverCard["status"] | null;
  error: string | null;
  agentStatus: string | null;
  dirty: boolean;
  unpushed: boolean;
  openPrs: number;
}

export interface SolutionWorkspaceView {
  id: string;
  title: string;
  phase: string;
  accepted: boolean;
  projects: string[];
  closure: SolutionClosure | null;
  entries: WorkspaceEntry[];
}

export interface ClosureWarning {
  code:
    | "busy"
    | "agent_running"
    | "dirty"
    | "unpushed"
    | "open_pr"
    | "pending_handover"
    | "open_request"
    | "unknown";
  project: string | null;
  branch: string | null;
  detail: string;
}

export async function fetchSolutions(state: "active" | "closed"): Promise<SolutionSummary[]> {
  const res = await call<{ solutions: SolutionSummary[] }>(
    "GET",
    `/api/inbox/solutions?state=${state}`,
  );
  return res.solutions;
}

export function fetchSolutionWorkspace(id: string): Promise<SolutionWorkspaceView> {
  return call("GET", `${item(id)}/solution/workspace`);
}

export async function fetchClosureCheck(id: string): Promise<ClosureWarning[]> {
  const res = await call<{ warnings: ClosureWarning[] }>(
    "GET",
    `${item(id)}/solution/closure-check`,
    undefined,
    true,
  );
  return res.warnings;
}

export function closeSolution(
  id: string,
  note: string,
  confirmWarnings = false,
): Promise<{ recorded: boolean; closure: SolutionClosure | null }> {
  return call(
    "POST",
    `${item(id)}/solution/close`,
    { note: note.trim() || undefined, confirmWarnings },
    true,
  );
}

export function reopenSolution(id: string): Promise<{ recorded: boolean; phase: string }> {
  return call("POST", `${item(id)}/solution/reopen`, {}, true);
}
