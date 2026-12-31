import { z } from "zod";
import {
  AgentsUiConversationEventSchema,
  InboxJobEventSchema,
  apiPaths,
  createApi,
  createApiClient,
  TaskGraphSchema,
} from "./api-contract";
import type {
  DeletedNoteSchema,
  CreateLibraryComponentRequestSchema,
  DiagramLibrarySchema,
  ExistingCheck,
  LibraryComponentSchema,
  LibraryRefusalSchema,
  AcquiredRemoteLockSchema,
  CreateSharedDiagramRequestSchema,
  DeletedRemoteDiagramSchema,
  ForceUnlockRequestSchema,
  RemoteDiagramRefusalSchema,
  RemoteDiagramSchema,
  RemoteDiagramsSchema,
  RemoteDiagramStatusSchema,
  RemoteDiagramSummarySchema,
  ApplyProposalRequestSchema,
  ChatGrantSchema,
  DiagramChatRefusalSchema,
  DiagramChatSchema,
  DiagramProposalSchema,
  SendChatMessageRequestSchema,
  SharedDiagramRefusalSchema,
  SharedDiagramSchema,
  SharedDiagramsSchema,
  SharedDiagramSummarySchema,
  InboxAgentJob,
  NoteRefusalSchema,
  NoteVersionBodySchema,
  NoteVersionSchema,
  InboxRequestFilter,
  SaveTrackFileResponse,
  SubmitReviewRunRequest,
} from "./api-contract";
import { clearOperatorToken, isOperatorRequired, OperatorRequired, operatorToken } from "./operator";
import type {
  ActiveProjectWorktrees,
  AgentDetails,
  AgentResponse,
  AgentsUiConversationEvent,
  AgentsUiInterruptResponse,
  AgentsUiSendMessageRequest,
  AgentsUiSendMessageResponse,
  AgentsUiWorktreeConversationResponse,
  AppNotification,
  Tracks,
  TrackFileResponse,
  Portfolio,
  FileUploadResult,
  InstanceSummary,
  ProjectInitPhase,
  ProjectInitState,
  ProjectSummary,
  ProjectWorktreeSnapshot,
  UpsertCustomAgentRequest,
  ValidateCustomAgentResponse,
  WorktreeInfo,
  WorktreeTab,
} from "./types";

/** The active project's URL prefix, taken from the first path segment (the
 *  server serves each project under `/<prefix>/...` on the shared port). Empty
 *  when at the root before the bootstrap redirect picks a project. */
export const activePrefix: string =
  window.location.pathname.split("/")[1] ?? "";

/** Base path for the active project's API + WebSocket calls. */
export const apiBase: string = activePrefix ? `/${activePrefix}` : "";

/** Per-project client — every worktree/agent/config call is scoped to the
 *  active project. */
export const api = createApi(apiBase);

/** Hub client — project list/add/remove + the migration sensor are global (no prefix). */
const hubApi = createApi("");
/** The same hub client without unwrapping, for routes whose 409 carries data
 *  the caller needs (note conflicts). */
const rawHubApi = createApiClient("");

function mapAgentStatus(status: string): string {
  switch (status) {
    case "creating":
    case "running":
    case "starting":
      return "working";
    case "idle":
      return "waiting";
    // Blocked on a permission prompt in the agent's own UI. Shares `waiting`'s visual
    // treatment (it needs you either way) but keeps its own value so the label can say
    // WHAT kind of attention it needs. Sebenza cannot answer the prompt for you.
    case "awaiting_permission":
      return "awaiting-permission";
    case "stopped":
      return "done";
    case "error":
      return "error";
    case "unknown":
      return "unknown";
    default:
      return "idle";
  }
}

export function mapWorktree(snapshot: ProjectWorktreeSnapshot): WorktreeInfo {
  return {
    branch: snapshot.branch,
    kind: snapshot.kind,
    label: snapshot.label,
    ...(snapshot.baseBranch ? { baseBranch: snapshot.baseBranch } : {}),
    archived: snapshot.archived,
    agent: mapAgentStatus(snapshot.status),
    mux: snapshot.mux ? "✓" : "",
    path: snapshot.path,
    dir: snapshot.dir,
    dirty: snapshot.dirty,
    unpushed: snapshot.unpushed,
    status: snapshot.status,
    feedbackState: snapshot.feedbackState,
    ...(snapshot.capabilities ? { capabilities: snapshot.capabilities } : {}),
    elapsed: snapshot.elapsed,
    profile: snapshot.profile,
    agentName: snapshot.agentName,
    agentLabel: snapshot.agentLabel,
    agentTerminalStale: snapshot.agentTerminalStale,
    services: snapshot.services,
    paneCount: snapshot.paneCount,
    prs: snapshot.prs,
    creating: snapshot.creation !== null,
    creationPhase: snapshot.creation?.phase ?? null,
    source: snapshot.source,
    oneshot: snapshot.oneshot,
    tabs: snapshot.tabs,
    activeTabId: snapshot.activeTabId,
  };
}

/** Fork a conversation into a new tab: the root's, or that of the OpenCode tab `sourceTabId`. */
export async function createWorktreeTab(
  branch: string,
  sourceTabId?: string,
): Promise<WorktreeTab> {
  const response = await api.createWorktreeTab({
    params: { name: branch },
    body: sourceTabId ? { sourceTabId } : {},
  });
  return response.tab;
}

export async function createWorktreeShellTab(
  branch: string,
): Promise<WorktreeTab> {
  const response = await api.createWorktreeShellTab({
    params: { name: branch },
  });
  return response.tab;
}

/** Start a fresh session of `agentId` as a new tab in `branch`'s worktree. */
export async function createWorktreeAgentTab(
  branch: string,
  agentId: string,
): Promise<WorktreeTab> {
  const response = await api.createWorktreeAgentTab({
    params: { name: branch },
    body: { agent: agentId },
  });
  return response.tab;
}

/** Set or replace `branch`'s reviewer/test agent; returns its new tab. */
export async function setWorktreeReviewer(
  branch: string,
  reviewer: { agent: string; model?: string | null },
): Promise<WorktreeTab> {
  const response = await api.setWorktreeReviewer({
    params: { name: branch },
    body: reviewer,
  });
  return response.tab;
}

export function selectWorktreeTab(
  branch: string,
  tabId: string,
): Promise<void> {
  return api
    .selectWorktreeTab({ params: { name: branch, tabId } })
    .then(() => undefined);
}

export function deleteWorktreeTab(
  branch: string,
  tabId: string,
): Promise<void> {
  return api
    .deleteWorktreeTab({ params: { name: branch, tabId } })
    .then(() => undefined);
}

export async function fetchWorktrees(): Promise<WorktreeInfo[]> {
  const response = await api.fetchWorktrees();
  return response.worktrees.map((worktree) => mapWorktree(worktree));
}

/** Every loaded project's worktrees, for the cross-project ticker.
 *
 *  Hub-scoped, so it deliberately bypasses `apiBase`: the point is to see past the
 *  active project. Returns the raw snapshots — the caller runs the same
 *  `deriveTickerItems` used for the single-project ticker, so eligibility stays defined
 *  in one place. */
export async function fetchActiveWorktrees(): Promise<
  ActiveProjectWorktrees[]
> {
  const response = await hubApi.fetchActiveWorktrees();
  return response.projects.map((project) => ({
    prefix: project.prefix,
    name: project.name,
    worktrees: project.worktrees.map((worktree) => mapWorktree(worktree)),
  }));
}

export async function setWorktreeLabel(
  branch: string,
  label: string | null,
): Promise<string | null> {
  const response = await api.setWorktreeLabel({
    params: { name: branch },
    body: { label },
  });
  return response.label;
}

export function attachWorktreeConversation(
  branch: string,
): Promise<AgentsUiWorktreeConversationResponse> {
  return api.attachAgentsWorktreeConversation({
    params: { name: branch },
  });
}

export function fetchWorktreeConversationHistory(
  branch: string,
): Promise<AgentsUiWorktreeConversationResponse> {
  return api.fetchAgentsWorktreeConversationHistory({
    params: { name: branch },
  });
}

/** Sebenza track registry for a worktree (`.ai/sebenza/tracks.json`), or null
 *  when the worktree has no Sebenza workspace. */
export function fetchTracks(branch: string): Promise<Tracks | null> {
  return api.fetchTracks({ params: { name: branch } });
}

/** A single file under a worktree's `.ai/sebenza` dir
 *  (plan.json / spec.md / design.md / test-plan.md). */
export function fetchTrackFile(
  branch: string,
  path: string,
): Promise<TrackFileResponse> {
  return api.fetchTrackFile({ params: { name: branch }, query: { path } });
}

/** Replace a worktree's spec.md / design.md / test-plan.md, gated on the hash
 *  it was loaded at. A stale hash rejects with a 409 conflict. */
export function saveTrackFile(
  branch: string,
  path: string,
  expectedHash: string,
  content: string,
): Promise<SaveTrackFileResponse> {
  return api.saveTrackFile({
    params: { name: branch },
    body: { path, expectedHash, content },
  });
}

/** The user-scoped Sebenza registry (`~/.ai/sebenza/registry.json`) with each
 *  registered project's tracks resolved — the cross-project portfolio view. */
export function fetchRegistry(): Promise<Portfolio> {
  return hubApi.fetchRegistry();
}

/** A track file belonging to a *registered* project, addressed by its absolute
 *  registry `path` rather than by worktree. */
export function fetchRegistryFile(
  project: string,
  path: string,
): Promise<TrackFileResponse> {
  return hubApi.fetchRegistryFile({ query: { project, path } });
}

export function sendWorktreeConversationMessage(
  branch: string,
  body: AgentsUiSendMessageRequest,
): Promise<AgentsUiSendMessageResponse> {
  return api.sendAgentsWorktreeConversationMessage({
    params: { name: branch },
    body,
  });
}

export function interruptWorktreeConversation(
  branch: string,
): Promise<AgentsUiInterruptResponse> {
  return api.interruptAgentsWorktreeConversation({
    params: { name: branch },
  });
}

export function refreshWorktreeAgentTerminal(branch: string): Promise<void> {
  return api
    .refreshWorktreeAgentTerminal({
      params: { name: branch },
    })
    .then(() => undefined);
}

export function launchWorktree(
  branch: string,
  launcherId: string,
): Promise<void> {
  return api
    .launchWorktree({
      params: { name: branch },
      body: { launcherId },
    })
    .then(() => undefined);
}

function withWorktreeName(path: string, branch: string): string {
  return path.replace(":name", encodeURIComponent(branch));
}

export function connectWorktreeConversationStream(
  branch: string,
  callbacks: {
    onEvent: (event: AgentsUiConversationEvent) => void;
    onError: (message: string) => void;
    onClose?: () => void;
  },
): () => void {
  const socket = new WebSocket(
    `${window.location.protocol === "https:" ? "wss" : "ws"}://${window.location.host}${apiBase}${withWorktreeName(
      apiPaths.streamAgentsWorktreeConversation,
      branch,
    )}`,
  );
  let closedByClient = false;

  socket.addEventListener("message", (event) => {
    if (typeof event.data !== "string") return;
    try {
      callbacks.onEvent(
        AgentsUiConversationEventSchema.parse(JSON.parse(event.data)),
      );
    } catch {
      callbacks.onError("Received malformed conversation stream data");
    }
  });

  socket.addEventListener("error", () => {
    callbacks.onError("Conversation stream connection failed");
  });

  socket.addEventListener("close", () => {
    if (!closedByClient) {
      callbacks.onClose?.();
    }
  });

  return () => {
    closedByClient = true;
    socket.close();
  };
}

export function fetchAgents(): Promise<AgentDetails[]> {
  return api.fetchAgents().then((response) => response.agents);
}

export function createAgent(
  body: UpsertCustomAgentRequest,
): Promise<AgentResponse> {
  return api.createAgent({ body });
}

export function updateAgent(
  id: string,
  body: UpsertCustomAgentRequest,
): Promise<AgentResponse> {
  return api.updateAgent({ params: { id }, body });
}

export function deleteAgent(id: string): Promise<void> {
  return api.deleteAgent({ params: { id } }).then(() => undefined);
}

export function validateAgent(
  body: UpsertCustomAgentRequest,
): Promise<ValidateCustomAgentResponse> {
  return api.validateAgent({ body });
}

/** Other Sebenza servers running on this machine (migration sensor) — drives the
 *  banner that prompts the user to consolidate them with `sebenza-cli project migrate`. */
export async function fetchInstances(): Promise<InstanceSummary[]> {
  const response = await hubApi.fetchInstances();
  return response.instances;
}

export async function fetchProjects(): Promise<ProjectSummary[]> {
  const response = await hubApi.fetchProjects();
  return response.projects;
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

const SETUP_POLL_INTERVAL_MS = 600;
const SETUP_TIMEOUT_MS = 5 * 60_000;

/** Add a project and, when the repo has no `.ai/sebenza.yaml`, drive its setup
 *  (scaffold → analyze with Claude → register) to completion, reporting each
 *  phase via `onPhase`. Resolves with the project's prefix once it's ready. */
export async function setUpProject(
  path: string,
  onPhase?: (phase: ProjectInitPhase) => void,
): Promise<{ prefix: string }> {
  const res = await hubApi.addProject({ body: { path } });
  if (!res.initializing) {
    if (!res.project)
      throw new Error(
        "Server accepted the project but returned nothing to open.",
      );
    return { prefix: res.project.prefix };
  }

  const deadline = Date.now() + SETUP_TIMEOUT_MS;
  let lastPhase: ProjectInitPhase | null = null;
  while (Date.now() < deadline) {
    // A transient poll failure shouldn't fail the flow — the backend job keeps
    // running, so swallow it and retry until the deadline.
    const inits = await hubApi
      .projectInits()
      .then((r) => r.inits)
      .catch((): ProjectInitState[] => []);
    const state = inits.find((entry) => entry.path === res.path);
    if (state) {
      if (state.phase !== lastPhase) {
        lastPhase = state.phase;
        onPhase?.(state.phase);
      }
      if (state.phase === "ready" && state.prefix)
        return { prefix: state.prefix };
      if (state.phase === "failed")
        throw new Error(state.error ?? "Project setup failed.");
    }
    await delay(SETUP_POLL_INTERVAL_MS);
  }
  throw new Error("Project setup timed out.");
}

export async function removeProject(prefix: string): Promise<void> {
  await hubApi.removeProject({ params: { prefix } });
}

export type ProjectBootstrap =
  "ready" | "redirecting" | "no-projects" | "registry" | "inbox";

/** Decide what to mount before the app loads, based on the URL prefix and the
 *  known projects:
 *  - `registry`     — `/registry`, the user-scoped portfolio; not a project, so
 *                     it must short-circuit before the redirect below.
 *  - `inbox`        — `/inbox`, the global draft store; likewise not a project,
 *                     and reachable with no projects registered at all.
 *  - `ready`        — the URL points at a real project; mount the dashboard.
 *  - `redirecting`  — the URL has no/unknown prefix but projects exist; a
 *                     redirect to the first project is in flight, mount nothing.
 *  - `no-projects`  — nothing is registered; mount the empty state so the
 *                     dashboard doesn't boot into 404-ing per-project calls. */
export async function ensureProjectPrefix(): Promise<ProjectBootstrap> {
  // `registry` and `inbox` are reserved prefixes server-side, so neither can
  // ever be a project.
  if (activePrefix === "registry") return "registry";
  if (activePrefix === "inbox") return "inbox";
  const projects = await fetchProjects().catch((): ProjectSummary[] => []);
  if (projects.some((project) => project.prefix === activePrefix))
    return "ready";
  const target = projects[0]?.prefix;
  if (!target) return "no-projects";
  window.location.replace(`/${target}/`);
  return "redirecting";
}

export function subscribeNotifications(
  onNotification: (n: AppNotification) => void,
  onDismiss: (id: number) => void,
  onInitial?: (n: AppNotification) => void,
): () => void {
  const es = new EventSource(`${apiBase}/api/notifications/stream`);

  es.addEventListener("initial", (e: MessageEvent) => {
    try {
      const n = JSON.parse(e.data as string) as AppNotification;
      onInitial?.(n);
    } catch {
      /* ignore malformed SSE data */
    }
  });

  es.addEventListener("notification", (e: MessageEvent) => {
    try {
      const n = JSON.parse(e.data as string) as AppNotification;
      onNotification(n);
    } catch {
      /* ignore malformed SSE data */
    }
  });

  es.addEventListener("dismiss", (e: MessageEvent) => {
    try {
      const { id } = JSON.parse(e.data as string) as { id: number };
      onDismiss(id);
    } catch {
      /* ignore malformed SSE data */
    }
  });

  return () => es.close();
}

export async function uploadFiles(
  worktree: string,
  files: File[],
  base: string = apiBase,
): Promise<FileUploadResult> {
  const form = new FormData();
  for (const file of files) {
    form.append("files", file);
  }
  const res = await fetch(
    `${base}/api/worktrees/${encodeURIComponent(worktree)}/upload`,
    {
      method: "POST",
      body: form,
    },
  );
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data as FileUploadResult;
}

// ---------------------------------------------------------------------------
// Inbox — global drafts. These live on the hub client, not the per-project one:
// a draft may exist before it belongs to any project.
//
// Mutating calls carry the control token, which the server requires alongside a
// same-origin check. It is fetched on first use and cached on
// `window.__SEBENZA_CONTROL_TOKEN__`; a cross-origin page cannot read it.
// ---------------------------------------------------------------------------

declare global {
  interface Window {
    __SEBENZA_CONTROL_TOKEN__?: string;
  }
}

/** The control-token header, fetching the token first if this page has not
 *  loaded it yet. Without one the call goes out bare and the server's 401 is
 *  what the UI reports. */
async function inboxAuthHeaders(): Promise<Record<string, string>> {
  await loadInboxControlToken();
  const token = window.__SEBENZA_CONTROL_TOKEN__;
  return token ? { authorization: `Bearer ${token}` } : {};
}

let controlTokenLoad: Promise<void> | null = null;

/** Fetch the control token and cache it on `window`. Simultaneous callers
 *  share one fetch; a failed one is not remembered, so the next call retries.
 *
 *  Served over GET rather than injected into the HTML so it works the same in
 *  dev (Vite proxy) and prod (SPA embedded in the binary). A cross-origin page
 *  can issue this request but cannot read the response - the server mounts no
 *  CORS layer, and the route additionally refuses a foreign `Origin`. */
export async function loadInboxControlToken(): Promise<void> {
  if (window.__SEBENZA_CONTROL_TOKEN__) return;
  controlTokenLoad ??= fetchControlToken().finally(() => {
    controlTokenLoad = null;
  });
  return controlTokenLoad;
}

async function fetchControlToken(): Promise<void> {
  try {
    const res = await fetch("/api/inbox/session", {
      credentials: "same-origin",
    });
    if (!res.ok) return;
    const data = (await res.json()) as { token?: string };
    if (data.token) window.__SEBENZA_CONTROL_TOKEN__ = data.token;
  } catch {
    // Leave it unset: mutating inbox calls will 401 and the UI reports it,
    // which is the honest failure rather than a silent half-working inbox.
  }
}

export async function fetchInboxDrafts(params?: {
  search?: string;
  /** Also list closed solutions and dropped items. */
  includeCompleted?: boolean;
}) {
  return hubApi.fetchInboxDrafts({ query: params ?? {} });
}

export async function fetchInboxDraft(id: string) {
  return hubApi.fetchInboxDraft({ params: { id } });
}

export async function createInboxDraft(
  title: string,
  kind?: "note" | "solution",
) {
  return hubApi.createInboxDraft({
    body: kind ? { title, kind } : { title },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Save the body. `expectedHash` is the `bodyHash` last read; a stale one comes
 *  back 409 and nothing is written. */
export async function saveInboxDraftBody(
  id: string,
  expectedHash: string,
  body: string,
) {
  return hubApi.saveInboxDraftBody({
    params: { id },
    body: { expectedHash, body },
    extraHeaders: await inboxAuthHeaders(),
  });
}

export type InboxNote = {
  id: string;
  type: string;
  title: string;
  body: string;
  hash: string;
};

/** A note write: the new list (and note), or a conflict carrying what the
 *  note or list now is. Other failures throw. */
export type NoteWriteOutcome =
  | { kind: "ok"; notes: InboxNote[]; listHash: string; note?: InboxNote }
  | { kind: "conflict"; current: InboxNote | null; listHash: string };

function noteOutcome(res: { status: number; body: unknown }): NoteWriteOutcome {
  const body = res.body as {
    notes?: InboxNote[];
    listHash?: string;
    note?: InboxNote;
    current?: InboxNote | null;
    error?: string;
    code?: string;
  };
  if (res.status === 200 || res.status === 201) {
    return {
      kind: "ok",
      notes: body.notes ?? [],
      listHash: body.listHash ?? "",
      note: body.note,
    };
  }
  if (res.status === 409 && body.code !== "solution_closed") {
    return {
      kind: "conflict",
      current: body.current ?? null,
      listHash: body.listHash ?? "",
    };
  }
  throw new NoteRefused(res.status, refusalOf(res.status, res.body));
}

/** A refused note write or dry-run, as the daemon sends it. */
export type NoteRefusal = z.infer<typeof NoteRefusalSchema>;

/** A note write the daemon refused (anything but ok or a conflict). The
 *  message is the server's; `refusal.code` names the reason. */
export class NoteRefused extends Error {
  constructor(
    readonly status: number,
    readonly refusal: NoteRefusal,
  ) {
    super(refusal.error);
    this.name = "NoteRefused";
  }
}

function refusalOf(status: number, body: unknown): NoteRefusal {
  const b = (body ?? {}) as Partial<NoteRefusal>;
  return { ...b, error: typeof b.error === "string" ? b.error : `HTTP ${status}` };
}

export type TaskGraph = z.infer<typeof TaskGraphSchema>;

/** The item's worktree/track/task graph. With `etag`, an unchanged graph is
 *  `{ kind: "unchanged" }` (304) and nothing is re-rendered. */
export async function fetchInboxGraph(
  id: string,
  etag?: string,
  signal?: AbortSignal,
): Promise<{ kind: "graph"; graph: TaskGraph } | { kind: "unchanged" }> {
  const res = await rawHubApi.fetchInboxGraph({
    params: { id },
    extraHeaders: etag ? { "if-none-match": `"${etag}"` } : {},
    fetchOptions: signal ? { signal } : undefined,
  });
  if (res.status === 304) return { kind: "unchanged" };
  if (res.status === 200)
    return { kind: "graph", graph: res.body as TaskGraph };
  const body = res.body as { error?: string } | undefined;
  throw new Error(body?.error ?? `HTTP ${res.status}`);
}

/** The item's notes and list hash. */
export async function fetchInboxNotes(id: string) {
  return hubApi.fetchInboxNotes({ params: { id } });
}

/** Add a note after `afterId` (or last), gated on the list hash. */
export async function addInboxNote(
  id: string,
  note: { type: string; title: string; body: string; afterId?: string },
  expectedListHash: string,
): Promise<NoteWriteOutcome> {
  return noteOutcome(
    await rawHubApi.addInboxNote({
      params: { id },
      body: { ...note, expectedListHash },
      extraHeaders: await inboxAuthHeaders(),
    }),
  );
}

/** Edit one note, gated on that note's hash. */
export async function updateInboxNote(
  id: string,
  noteId: string,
  patch: { type?: string; title?: string; body?: string },
  expectedHash: string,
): Promise<NoteWriteOutcome> {
  return noteOutcome(
    await rawHubApi.updateInboxNote({
      params: { id, nid: encodeURIComponent(noteId) },
      body: { ...patch, expectedHash },
      extraHeaders: await inboxAuthHeaders(),
    }),
  );
}

/** Delete one note (the last is cleared instead), gated on the list hash. */
export async function deleteInboxNote(
  id: string,
  noteId: string,
  expectedListHash: string,
): Promise<NoteWriteOutcome> {
  return noteOutcome(
    await rawHubApi.deleteInboxNote({
      params: { id, nid: encodeURIComponent(noteId) },
      query: { expectedListHash },
      body: {},
      extraHeaders: await inboxAuthHeaders(),
    }),
  );
}

/** Put the notes in `order`, gated on the list hash. */
export async function reorderInboxNotes(
  id: string,
  order: string[],
  expectedListHash: string,
): Promise<NoteWriteOutcome> {
  return noteOutcome(
    await rawHubApi.reorderInboxNotes({
      params: { id },
      body: { order, expectedListHash },
      extraHeaders: await inboxAuthHeaders(),
    }),
  );
}

/** A diagram dry-run: steps 0–3 and the scan, nothing stored. Advisory: a
 *  save re-runs everything. */
export type DiagramCheck = { kind: "ok" } | { kind: "refused"; refusal: NoteRefusal };

/** Dry-run `xml` as a new diagram, or as the replacement of `replacesNoteId`.
 *  The body is exactly `{xml, replaces_note_id?}`. */
export async function validateInboxDiagram(
  id: string,
  xml: string,
  replacesNoteId?: string,
): Promise<DiagramCheck> {
  const res = await rawHubApi.validateInboxDiagram({
    params: { id },
    body: replacesNoteId === undefined ? { xml } : { xml, replaces_note_id: replacesNoteId },
    extraHeaders: await inboxAuthHeaders(),
  });
  return checkOutcome(res);
}

function checkOutcome(res: RawResponse): DiagramCheck {
  if (res.status === 200) return { kind: "ok" };
  if (res.status === 413 || res.status === 422) {
    return { kind: "refused", refusal: refusalOf(res.status, res.body) };
  }
  throw new NoteRefused(res.status, refusalOf(res.status, res.body));
}

export type NoteVersion = z.infer<typeof NoteVersionSchema>;
export type NoteVersionBody = z.infer<typeof NoteVersionBodySchema>;
export type DeletedNote = z.infer<typeof DeletedNoteSchema>;

const generationQuery = (generation?: number) =>
  generation === undefined ? undefined : { generation };

/** Operator headers for a note-history read; throws {@link OperatorRequired}
 *  without a session, so nothing is sent the daemon would refuse. */
async function requireOperatorHeaders(): Promise<Record<string, string>> {
  const headers = await operatorHeaders();
  if (!headers.authorization) throw new OperatorRequired();
  return headers;
}

/** One generation of a note's committed versions, metadata only. Without
 *  `generation`, the live one (or the latest, for a deleted note). */
export async function fetchInboxNoteVersions(
  id: string,
  noteId: string,
  generation?: number,
): Promise<NoteVersion[]> {
  return hubApi.fetchInboxNoteVersions({
    params: { id, nid: noteId },
    query: generationQuery(generation),
    extraHeaders: await requireOperatorHeaders(),
  });
}

/** One earlier body. Operator only: a body may hold confirmed sensitive
 *  content, so this throws {@link OperatorRequired} without a session. */
export async function fetchInboxNoteVersion(
  id: string,
  noteId: string,
  version: number,
  generation?: number,
): Promise<NoteVersionBody> {
  return hubApi.fetchInboxNoteVersion({
    params: { id, nid: noteId, n: String(version) },
    query: generationQuery(generation),
    extraHeaders: await requireOperatorHeaders(),
  });
}

/** The item's deleted notes, one row per ended generation. Operator only,
 *  like the version lists. */
export async function fetchInboxDeletedNotes(id: string): Promise<DeletedNote[]> {
  return hubApi.fetchInboxDeletedNotes({ params: { id }, extraHeaders: await requireOperatorHeaders() });
}

/** Rename, link/unlink a project (`projectPath: null` unlinks), or drop. */
export async function patchInboxDraft(
  id: string,
  patch: { title?: string; projectPath?: string | null; status?: "Dropped" },
) {
  return hubApi.patchInboxDraft({
    params: { id },
    body: patch,
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Delete. A promoted draft needs `confirmed`, else the server answers 409. */
export async function deleteInboxDraft(id: string, confirmed = false) {
  return hubApi.deleteInboxDraft({
    params: { id },
    query: { confirmed },
    body: {},
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Start a fan-out. Returns a job id immediately; the wave runs in the
 *  background because git plus tmux is multiple seconds per target. */
export async function convertInboxDraft(
  id: string,
  targets: {
    projectPath: string;
    branch: string;
    prompt: string;
    baseBranch?: string | null;
    agentId?: string | null;
    agentModel?: string | null;
    reviewer?: { agent: string; model?: string | null } | null;
    systemInstruction?: string | null;
    architectFirst?: boolean;
  }[],
) {
  return hubApi.convertInboxDraft({
    params: { id },
    body: { targets },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Ask the system agent for a `systemInstruction` per target, for the
 *  convert dialog to show and the operator to edit. Waits (bounded) for the
 *  job; on `fallback` every instruction is null and the conversion goes
 *  ahead with the operator prompt alone. */
export async function requestConvertInstructions(
  id: string,
  targets: { project: string; branch: string; prompt?: string }[],
) {
  return hubApi.requestConvertInstructions({
    params: { id },
    body: { targets },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Poll a conversion's progress. Unknown ids are a 404 — job ids are ULIDs,
 *  so that is the access check. */
export async function fetchConversionJob(jobId: string) {
  return hubApi.fetchConversionJob({ params: { id: jobId } });
}

/** Set (`P0`-`P3`) or clear (`null`) the operator priority override. While
 *  an override stands the system agent cannot move it. */
export async function setInboxPriority(
  id: string,
  priority: "P0" | "P1" | "P2" | "P3" | null,
) {
  return hubApi.setInboxPriority({
    params: { id },
    body: { priority },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** The overall thread plus one thread per converted worktree. */
export async function fetchInboxComments(id: string) {
  return hubApi.fetchInboxComments({ params: { id } });
}

/** Post an operator comment, to a worktree's thread or (no `worktree`) the
 *  overall one. */
export async function postInboxComment(
  id: string,
  body: string,
  worktree?: { project: string; branch: string },
  deliver?: boolean,
) {
  return hubApi.postInboxComment({
    params: { id },
    body: worktree
      ? { body, worktree, ...(deliver === undefined ? {} : { deliver }) }
      : { body },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Retry pasting an operator comment whose delivery to the agent failed. */
export async function redeliverInboxComment(id: string, eventId: string) {
  return hubApi.redeliverInboxComment({
    params: { id, eventId },
    body: {},
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Inbox-wide counts: requests waiting on the operator, for the nav badge. */
export async function fetchInboxSummary() {
  return hubApi.fetchInboxSummary();
}

/** Every request worktree agents raised against the item, with its state.
 *  `filter` narrows to Unanswered, Answered, Dismissed or All (default). */
export async function fetchInboxRequests(
  id: string,
  filter?: InboxRequestFilter,
) {
  return hubApi.fetchInboxRequests({
    params: { id },
    query: filter ? { filter } : undefined,
  });
}

/** Operator-only request routes refuse the shared control token, so they
 *  carry the dashboard's operator token instead. */
async function operatorHeaders(): Promise<Record<string, string>> {
  const token = await operatorToken();
  return token ? { authorization: `Bearer ${token}` } : {};
}

// --- Diagram component library ------------------------------------------

export type LibraryComponent = z.infer<typeof LibraryComponentSchema>;
export type DiagramLibrary = z.infer<typeof DiagramLibrarySchema>;
export type LibraryInput = z.infer<typeof CreateLibraryComponentRequestSchema>;
export type LibraryRefusal = z.infer<typeof LibraryRefusalSchema>;

/** A library write the daemon refused; `refusal.code` names the reason. */
export class LibraryRefused extends Error {
  constructor(
    readonly status: number,
    readonly refusal: LibraryRefusal,
  ) {
    super(refusal.error);
    this.name = "LibraryRefused";
  }
}

export async function fetchDiagramLibrary(): Promise<DiagramLibrary> {
  return hubApi.fetchDiagramLibrary();
}

const libraryClient = createApiClient("");
type RawResponse = { status: number; body: unknown };

/** Send a library write as the operator. */
function libraryWrite<T>(send: OperatorSend): Promise<T> {
  return operatorWrite(send, (status, refusal) => new LibraryRefused(status, refusal as LibraryRefusal));
}

type OperatorSend = (headers: Record<string, string>) => Promise<RawResponse>;

/** Send a write as the operator, once more after a restarted daemon voids the
 *  token. A refusal throws what `refused` makes of it. */
async function operatorWrite<T>(
  send: OperatorSend,
  refused: (status: number, refusal: NoteRefusal) => Error,
): Promise<T> {
  let res = await send(await requiredOperatorHeaders());
  if (res.status === 401) {
    clearOperatorToken();
    res = await send(await requiredOperatorHeaders());
  }
  if (res.status >= 200 && res.status < 300) return res.body as T;
  const refusal = refusalOf(res.status, res.body);
  if (res.status === 401 || refusal.code === "operator_required") throw new OperatorRequired();
  throw refused(res.status, refusal);
}

async function requiredOperatorHeaders(): Promise<Record<string, string>> {
  const headers = await operatorHeaders();
  if (!headers.authorization) throw new OperatorRequired();
  return headers;
}

export async function createLibraryComponent(input: LibraryInput): Promise<LibraryComponent> {
  return libraryWrite((extraHeaders) => libraryClient.createLibraryComponent({ body: input, extraHeaders }));
}

export async function updateLibraryComponent(
  id: string,
  input: LibraryInput,
  expectedRevision: string,
): Promise<LibraryComponent> {
  return libraryWrite((extraHeaders) =>
    libraryClient.updateLibraryComponent({ params: { id }, body: { ...input, expectedRevision }, extraHeaders }),
  );
}

export async function deleteLibraryComponent(id: string, expectedRevision: string): Promise<void> {
  await libraryWrite((extraHeaders) =>
    libraryClient.deleteLibraryComponent({ params: { id }, query: { expectedRevision }, body: {}, extraHeaders }),
  );
}

// --- Shared diagrams ------------------------------------------------------

export type SharedDiagram = z.infer<typeof SharedDiagramSchema>;
export type SharedDiagramSummary = z.infer<typeof SharedDiagramSummarySchema>;
export type SharedDiagrams = z.infer<typeof SharedDiagramsSchema>;
export type SharedDiagramInput = z.infer<typeof CreateSharedDiagramRequestSchema>;
export type SharedDiagramRefusal = z.infer<typeof SharedDiagramRefusalSchema>;

/** A shared-diagram request the daemon refused; `refusal.code` names the reason. */
export class SharedDiagramRefused extends Error {
  constructor(
    readonly status: number,
    readonly refusal: SharedDiagramRefusal,
  ) {
    super(refusal.error);
    this.name = "SharedDiagramRefused";
  }
}

function sharedWrite<T>(send: OperatorSend): Promise<T> {
  return operatorWrite(send, (status, refusal) => new SharedDiagramRefused(status, refusal));
}

export async function fetchSharedDiagrams(): Promise<SharedDiagrams> {
  return hubApi.fetchSharedDiagrams();
}

/** One diagram with its body; a refusal keeps its code. */
export async function fetchSharedDiagram(id: string): Promise<SharedDiagram> {
  const res = await rawHubApi.fetchSharedDiagram({ params: { id } });
  if (res.status === 200) return res.body as SharedDiagram;
  throw new SharedDiagramRefused(res.status, refusalOf(res.status, res.body));
}

export async function createSharedDiagram(input: SharedDiagramInput): Promise<SharedDiagram> {
  return sharedWrite((extraHeaders) => rawHubApi.createSharedDiagram({ body: input, extraHeaders }));
}

export async function updateSharedDiagram(
  id: string,
  input: SharedDiagramInput,
  expectedRevision: string,
): Promise<SharedDiagram> {
  return sharedWrite((extraHeaders) =>
    rawHubApi.updateSharedDiagram({ params: { id }, body: { ...input, expectedRevision }, extraHeaders }),
  );
}

export async function deleteSharedDiagram(id: string, expectedRevision: string): Promise<void> {
  await sharedWrite((extraHeaders) =>
    rawHubApi.deleteSharedDiagram({ params: { id }, query: { expectedRevision }, body: {}, extraHeaders }),
  );
}

/** {@link validateInboxDiagram} without an item, so without its budget. */
export async function validateSharedDiagram(xml: string): Promise<DiagramCheck> {
  return checkOutcome(await rawHubApi.validateSharedDiagram({ body: { xml }, extraHeaders: await inboxAuthHeaders() }));
}

// --- Remote diagrams ------------------------------------------------------

export type RemoteDiagram = z.infer<typeof RemoteDiagramSchema>;
export type RemoteDiagramSummary = z.infer<typeof RemoteDiagramSummarySchema>;
export type RemoteDiagrams = z.infer<typeof RemoteDiagramsSchema>;
export type RemoteDiagramStatus = z.infer<typeof RemoteDiagramStatusSchema>;
export type RemoteDiagramRefusal = z.infer<typeof RemoteDiagramRefusalSchema>;
export type AcquiredRemoteLock = z.infer<typeof AcquiredRemoteLockSchema>;
export type ShownRemoteLock = z.infer<typeof ForceUnlockRequestSchema>;

/** A remote-diagram request the daemon refused; `refusal.code` names the reason. */
export class RemoteDiagramRefused extends SharedDiagramRefused {
  constructor(
    status: number,
    override readonly refusal: RemoteDiagramRefusal,
  ) {
    super(status, refusal);
    this.name = "RemoteDiagramRefused";
  }
}

function remoteWrite<T>(send: OperatorSend): Promise<T> {
  return operatorWrite(send, (status, refusal) => new RemoteDiagramRefused(status, refusal));
}

async function remoteRead<T>(answer: Promise<RawResponse>): Promise<T> {
  const res = await answer;
  if (res.status === 200) return res.body as T;
  throw new RemoteDiagramRefused(res.status, refusalOf(res.status, res.body));
}

/** The lock token travels only in this header: URLs end up in logs. */
const holding = (token: string) => ({ "x-sebenza-lock-token": token });
/** Names the bucket the user was shown, so that nothing goes to another. */
const destined = (space: string) => ({ "x-sebenza-remote-space": space });

export async function fetchRemoteDiagramStatus(): Promise<RemoteDiagramStatus> {
  return remoteRead(rawHubApi.fetchRemoteDiagramStatus());
}

export async function fetchRemoteDiagrams(): Promise<RemoteDiagrams> {
  return remoteRead(rawHubApi.fetchRemoteDiagrams());
}

export async function fetchRemoteDiagram(id: string): Promise<RemoteDiagram> {
  return remoteRead(rawHubApi.fetchRemoteDiagram({ params: { id } }));
}

/** Save a new diagram in `space`, the one {@link fetchRemoteDiagramStatus} reported. */
export async function createRemoteDiagram(input: SharedDiagramInput, space: string): Promise<RemoteDiagram> {
  return remoteWrite((operator) =>
    rawHubApi.createRemoteDiagram({ body: input, extraHeaders: { ...operator, ...destined(space) } }),
  );
}

/** Save a copy of local diagram `id` in `space`. */
export async function copyDiagramToRemote(id: string, space: string, confirmSensitive = false): Promise<RemoteDiagram> {
  return remoteWrite((operator) =>
    rawHubApi.copyDiagramToRemote({ body: { id, confirmSensitive }, extraHeaders: { ...operator, ...destined(space) } }),
  );
}

export async function updateRemoteDiagram(
  id: string,
  input: SharedDiagramInput,
  expectedRevision: string,
  token: string,
): Promise<RemoteDiagram> {
  return remoteWrite((operator) =>
    rawHubApi.updateRemoteDiagram({
      params: { id },
      body: { ...input, expectedRevision },
      extraHeaders: { ...operator, ...holding(token) },
    }),
  );
}

/** `gone` means only that the diagram no longer exists. */
export async function deleteRemoteDiagram(id: string, expectedRevision: string, token: string): Promise<"deleted" | "gone"> {
  const answer = await remoteWrite<z.infer<typeof DeletedRemoteDiagramSchema>>((operator) =>
    rawHubApi.deleteRemoteDiagram({
      params: { id },
      query: { expectedRevision },
      body: {},
      extraHeaders: { ...operator, ...holding(token) },
    }),
  );
  return answer.result;
}

export async function lockRemoteDiagram(id: string): Promise<AcquiredRemoteLock> {
  return remoteWrite((extraHeaders) => rawHubApi.lockRemoteDiagram({ params: { id }, body: {}, extraHeaders }));
}

export async function releaseRemoteDiagram(id: string, token: string): Promise<void> {
  await remoteWrite((operator) =>
    rawHubApi.releaseRemoteDiagram({ params: { id }, body: {}, extraHeaders: { ...operator, ...holding(token) } }),
  );
}

/** Remove the lock the user was shown, whoever holds it. */
export async function forceUnlockRemoteDiagram(id: string, shown: ShownRemoteLock): Promise<void> {
  await remoteWrite((extraHeaders) =>
    rawHubApi.forceUnlockRemoteDiagram({ params: { id }, body: shown, extraHeaders }),
  );
}

// --- Diagram helper chat --------------------------------------------------

export type DiagramChat = z.infer<typeof DiagramChatSchema>;
export type DiagramProposal = z.infer<typeof DiagramProposalSchema>;
export type ChatGrant = z.infer<typeof ChatGrantSchema>;
export type WithheldItem = DiagramChat["withheld"][number];
export type ChatMessageInput = z.infer<typeof SendChatMessageRequestSchema>;
export type ApplyInput = z.infer<typeof ApplyProposalRequestSchema>;
export type DiagramChatRefusal = z.infer<typeof DiagramChatRefusalSchema>;

/** A chat call the daemon refused; `refusal.code` names the reason. */
export class DiagramChatRefused extends Error {
  constructor(
    readonly status: number,
    readonly refusal: DiagramChatRefusal,
  ) {
    super(refusal.error);
    this.name = "DiagramChatRefused";
  }
}

/** Every chat call is the operator's, reads included. */
function chatCall<T>(send: OperatorSend): Promise<T> {
  return operatorWrite(send, (status, refusal) => new DiagramChatRefused(status, refusal));
}

export async function fetchDiagramChat(): Promise<DiagramChat> {
  return chatCall((extraHeaders) => rawHubApi.fetchDiagramChat({ extraHeaders }));
}

export async function sendDiagramChatMessage(input: ChatMessageInput): Promise<{ messageId: string }> {
  return chatCall((extraHeaders) => rawHubApi.sendDiagramChatMessage({ body: input, extraHeaders }));
}

/** Delete the messages, proposals and permissions. */
export async function clearDiagramChat(): Promise<void> {
  await chatCall((extraHeaders) => rawHubApi.clearDiagramChat({ body: {}, extraHeaders }));
}

/** Let one item go to one provider, as it is now. */
export async function allowDiagramChatItem({ kind, id, revision, provider }: WithheldItem): Promise<ChatGrant> {
  const body = { kind, ...(id === null ? {} : { id }), revision, provider };
  return chatCall((extraHeaders) => rawHubApi.allowDiagramChatItem({ body, extraHeaders }));
}

export async function revokeDiagramChatGrant(id: string): Promise<void> {
  await chatCall((extraHeaders) => rawHubApi.revokeDiagramChatGrant({ params: { id }, body: {}, extraHeaders }));
}

export async function applyDiagramProposal(
  id: string,
  input: ApplyInput,
): Promise<{ diagramId: string; revision: string }> {
  return chatCall((extraHeaders) => rawHubApi.applyDiagramProposal({ params: { id }, body: input, extraHeaders }));
}

export async function ignoreDiagramProposal(id: string): Promise<DiagramProposal> {
  return chatCall((extraHeaders) => rawHubApi.ignoreDiagramProposal({ params: { id }, body: {}, extraHeaders }));
}

/** Dismiss an open, proposed or delivery_failed request (operator only). */
export async function dismissInboxRequest(id: string, requestId: string) {
  return hubApi.dismissInboxRequest({
    params: { id, rid: requestId },
    body: {},
    extraHeaders: await operatorHeaders(),
  });
}

/** Archive a confirmed or resolved request; its status is unchanged. */
export async function archiveInboxRequest(id: string, requestId: string) {
  return hubApi.archiveInboxRequest({
    params: { id, rid: requestId },
    body: {},
    extraHeaders: await operatorHeaders(),
  });
}

/** One manual attempt at a dismissal notice that failed to deliver. */
export async function retryInboxNotice(id: string, requestId: string) {
  return hubApi.retryInboxNotice({
    params: { id, rid: requestId },
    body: {},
    extraHeaders: await operatorHeaders(),
  });
}

/** The request, its answers and its ordered events. */
export async function fetchInboxRequestHistory(id: string, requestId: string) {
  const res = await hubApi.fetchInboxRequestHistory({
    params: { id, rid: requestId },
  });
  return res.history;
}

/** Confirm a request's resolution and deliver it to its worktree.
 *  `contentHash` must be the hash of the text the operator was shown (the
 *  proposal, or `body` when authoring one); `body` with a proposal is an
 *  edit. A stale hash is a 409 and nothing is delivered.
 *
 *  A worktree request takes the control token. A solution problem takes the
 *  operator token (`options.operator`): the control token is refused with
 *  `operator_required`, and an operator token would be refused on a worktree
 *  confirm. With no operator session this throws {@link OperatorRequired}
 *  before the POST, so the control token is not sent in its place. */
export async function confirmInboxRequest(
  id: string,
  requestId: string,
  confirm: { contentHash: string; body?: string },
  options?: { operator?: boolean },
) {
  const headers = options?.operator ? await operatorHeaders() : await inboxAuthHeaders();
  if (options?.operator && !headers.authorization) throw new OperatorRequired();
  try {
    return await hubApi.confirmInboxRequest({
      params: { id, rid: requestId },
      body: confirm,
      extraHeaders: headers,
    });
  } catch (err) {
    if (isOperatorRequired(err)) throw new OperatorRequired();
    throw err;
  }
}

/** Reject a proposal (or a request) with a reason; it reopens. */
export async function rejectInboxRequest(
  id: string,
  requestId: string,
  reason: string,
) {
  return hubApi.rejectInboxRequest({
    params: { id, rid: requestId },
    body: { reason },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Retry a failed delivery as the next attempt. */
export async function redeliverInboxRequest(id: string, requestId: string) {
  return hubApi.redeliverInboxRequest({
    params: { id, rid: requestId },
    body: {},
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Re-run triage on an open (typically flagged) request. */
export async function retryInboxTriage(id: string, requestId: string) {
  return hubApi.retryInboxTriage({
    params: { id, rid: requestId },
    body: {},
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** One system-agent job's state and validated result. */
export async function fetchInboxAgentJob(id: string, jobId: string) {
  return hubApi.fetchInboxAgentJob({ params: { id, jobId } });
}

/** Ask the system agent for a proposed body. Returns the job id; the
 *  proposal arrives on the job (`fetchInboxAgentJob` or the agent stream) and
 *  is never written to the draft. Apply it with `saveInboxDraftBody` and the
 *  hash the editor holds: a 409 means the body changed and needs a merge.
 *  A 503 means the system agent is disabled. */
export async function requestInboxDraftHelp(
  id: string,
  instruction?: string,
  noteId?: string,
) {
  return hubApi.requestInboxDraftHelp({
    params: { id },
    body: {
      ...(instruction ? { instruction } : {}),
      ...(noteId ? { noteId } : {}),
    },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Tombstone a comment, request, proposal or advice body; reads mask it. */
/** Redact a comment. On a closed solution only the operator may
 *  (`options.operator`); with no operator session this throws
 *  {@link OperatorRequired} rather than sending the control token. */
export async function redactInboxComment(
  id: string,
  eventId: string,
  options?: { operator?: boolean },
) {
  const headers = options?.operator ? await operatorHeaders() : await inboxAuthHeaders();
  if (options?.operator && !headers.authorization) throw new OperatorRequired();
  return hubApi.redactInboxComment({
    params: { id, eventId },
    body: {},
    extraHeaders: headers,
  });
}

/** Complete a track of the worktree `worktreeId` through the daemon, which
 *  records the completion, enqueues its review and marks it done. */
export async function completeTrack(trackId: string, worktreeId: string) {
  return hubApi.completeTrack({
    params: { id: trackId },
    body: { worktreeId },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Report the four existing sebenza-review checks of the worktree's track;
 *  the daemon re-derives the verdict from them. */
export async function recordExistingChecks(
  trackId: string,
  worktreeId: string,
  checks: ExistingCheck[],
) {
  return hubApi.recordExistingChecks({
    params: { id: trackId },
    body: { worktreeId, checks },
    extraHeaders: await inboxAuthHeaders(),
  });
}

/** Approve a track's committed plan and snapshot each task's edit boundary
 *  (operator only). */
export async function approveTrackPlan(trackId: string) {
  return hubApi.approveTrackPlan({
    params: { id: trackId },
    body: {},
    extraHeaders: await operatorHeaders(),
  });
}

/** Sign off a track through the daemon's gate (operator only): refused
 *  unless its verdict passes and its refs are the reviewed ones. */
export async function signOffTrack(trackId: string) {
  return hubApi.signOffTrack({
    params: { id: trackId },
    body: {},
    extraHeaders: await operatorHeaders(),
  });
}

/** Settle a finding the two review runs disagree on (operator only):
 *  `confirm` keeps it open, `reject` resolves it. */
export async function decideReviewFinding(
  findingId: string,
  decision: "confirm" | "reject",
) {
  return hubApi.decideFinding({
    params: { id: findingId },
    body: { decision },
    extraHeaders: await operatorHeaders(),
  });
}

/** Claim a standards-review run with its single-use run token. */
export async function claimReviewRun(
  runToken: string,
  kind: "first" | "second",
) {
  return hubApi.claimReviewRun({
    body: { kind },
    extraHeaders: { authorization: `Bearer ${runToken}` },
  });
}

/** Submit a run's disposition matrix; the daemon alone derives the verdict. */
export async function submitReviewRun(
  runId: string,
  runToken: string,
  submission: SubmitReviewRunRequest,
) {
  return hubApi.submitReviewRun({
    params: { id: runId },
    body: submission,
    extraHeaders: { authorization: `Bearer ${runToken}` },
  });
}

/** The active project's latest review job for `trackId` (read-only). */
export async function fetchTrackReviewStatus(trackId: string) {
  return api.fetchTrackReviewStatus({ params: { id: trackId } });
}

/** Every review finding of `trackId` with its status (read-only). */
export async function fetchTrackReviewFindings(trackId: string) {
  return api.fetchTrackReviewFindings({ params: { id: trackId } });
}

/** Follow an item's system-agent jobs: each known job, then every change,
 *  as `inbox.job` events. Returns a function that closes the stream. */
export function connectInboxAgentStream(
  id: string,
  callbacks: {
    onJob: (job: InboxAgentJob) => void;
    onError: (message: string) => void;
    onClose?: () => void;
  },
): () => void {
  const socket = new WebSocket(
    `${window.location.protocol === "https:" ? "wss" : "ws"}://${window.location.host}${apiPaths.streamInboxAgent.replace(
      ":id",
      encodeURIComponent(id),
    )}`,
  );
  let closedByClient = false;
  socket.addEventListener("message", (event) => {
    if (typeof event.data !== "string") return;
    try {
      callbacks.onJob(InboxJobEventSchema.parse(JSON.parse(event.data)).job);
    } catch {
      callbacks.onError("Received malformed agent job data");
    }
  });
  socket.addEventListener("error", () => {
    callbacks.onError("Agent job stream connection failed");
  });
  socket.addEventListener("close", () => {
    if (!closedByClient) callbacks.onClose?.();
  });
  return () => {
    closedByClient = true;
    socket.close();
  };
}

/** Base branches for an arbitrary project, by URL prefix.
 *
 *  The conversion dialog is global but each row targets one project, so it
 *  cannot use the page's own per-project client. This builds one per prefix
 *  rather than adding a hub route that would duplicate an existing one. */
export async function fetchBaseBranchesFor(prefix: string): Promise<string[]> {
  const client = createApi(`/${prefix}`);
  const { branches } = await client.fetchBaseBranches();
  return branches.map((b) => b.name);
}
