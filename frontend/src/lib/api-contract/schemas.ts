import { z } from "zod";

const BooleanLikeSchema = z.union([
  z.boolean(),
  z.literal("true").transform(() => true),
  z.literal("false").transform(() => false),
]);

export const ErrorResponseSchema = z.object({
  error: z.string(),
  /** Set on refusals a caller branches on (`busy`, `solution_closed`, …). */
  code: z.string().optional(),
});

export const OkResponseSchema = z.object({
  ok: z.literal(true),
});

export const EnabledResponseSchema = z.object({
  ok: z.literal(true),
  enabled: z.boolean(),
});

export const BuiltInAgentIdSchema = z.enum([
  "claude",
  "grok",
  "codex",
  "opencode",
]);
export const AgentIdSchema = z.string().trim().min(1);
export const AgentKindSchema = BuiltInAgentIdSchema;
export const WorktreeCreateModeSchema = z.enum(["new", "existing"]);

/** Oneshot watch config carried on create/open requests. When present, the server-side
 *  oneshot watcher will auto-close the session once the agent finishes. Any
 *  browser-originated interaction with the session disarms the watcher. */
export const OneshotConfigSchema = z.object({
  autoCloseOnDone: z.boolean().optional(),
});

export const AgentCapabilitiesSchema = z.object({
  terminal: z.literal(true),
  inAppChat: z.boolean(),
  conversationHistory: z.boolean(),
  interrupt: z.boolean(),
  resume: z.boolean(),
  /** Can branch a new session off an existing one, keeping its history. */
  fork: z.boolean(),
  /** Sebenza can choose the session id at launch, so it never has to poll for it. */
  pinnableSessionId: z.boolean(),
  /** The agent's hooks can gate (deny/allow) a tool call, not merely observe it.
   *  False for every current built-in. */
  permissionInterception: z.boolean(),
});

export const AgentSummarySchema = z.object({
  id: AgentIdSchema,
  label: z.string(),
  kind: z.enum(["builtin", "custom"]),
  capabilities: AgentCapabilitiesSchema,
  /** Runtimes this agent can be launched in. Absent on older servers. */
  supportedRuntimes: z.array(z.string()).optional(),
});

export const AgentDetailsSchema = z.object({
  id: AgentIdSchema,
  label: z.string(),
  kind: z.enum(["builtin", "custom"]),
  capabilities: AgentCapabilitiesSchema,
  startCommand: z.string().nullable(),
  resumeCommand: z.string().nullable(),
});

export const AgentListResponseSchema = z.object({
  agents: z.array(AgentDetailsSchema),
});

export const UpsertCustomAgentRequestSchema = z.object({
  label: z.string().trim().min(1),
  startCommand: z.string().trim().min(1),
  resumeCommand: z.string().trim().optional(),
});

export const AgentResponseSchema = z.object({
  agent: AgentDetailsSchema,
});

export const ValidateCustomAgentResponseSchema = z.object({
  normalizedId: AgentIdSchema,
  warnings: z.array(z.string()),
});
export const WorktreeCreationPhaseSchema = z.enum([
  "creating_worktree",
  "preparing_runtime",
  "running_post_create_hook",
  "starting_session",
  "reconciling",
]);

export const AvailableBranchSchema = z.object({
  name: z.string(),
});

export const AvailableBranchesQuerySchema = z.object({
  includeRemote: BooleanLikeSchema.optional(),
});

const NumberLikePathParamSchema = z.union([
  z.number().int().nonnegative(),
  z
    .string()
    .regex(/^\d+$/)
    .transform((value) => Number(value)),
]);

export const BranchListResponseSchema = z.object({
  branches: z.array(AvailableBranchSchema),
});

export const WorktreeSourceSchema = z.enum(["ui", "oneshot"]);

/** An agent and, optionally, the model it runs (`AgentProfile` in Rust). */
export const WorktreeAgentProfileSchema = z.object({
  agent: AgentIdSchema,
  model: z.string().nullable().optional(),
});

export const CreateWorktreeRequestSchema = z.object({
  mode: WorktreeCreateModeSchema.optional(),
  branch: z.string().optional(),
  baseBranch: z.string().optional(),
  profile: z.string().optional(),
  agent: AgentIdSchema.optional(),
  agents: z.array(AgentIdSchema).min(1).optional(),
  /** The work agent's model; unset uses the agent's default. */
  agentModel: z.string().optional(),
  /** The reviewer/test agent paired with the work agent. */
  reviewer: WorktreeAgentProfileSchema.optional(),
  prompt: z.string().optional(),
  envOverrides: z.record(z.string()).optional(),
  source: WorktreeSourceSchema.optional(),
  oneshot: OneshotConfigSchema.optional(),
});

export const OpenWorktreeRequestSchema = z.object({
  prompt: z.string().optional(),
  oneshot: OneshotConfigSchema.optional(),
});

/** Which configured launcher (editor/tool) to run against a worktree. */
export const LaunchWorktreeRequestSchema = z.object({
  launcherId: z.string(),
});

export const CreateWorktreeResponseSchema = z.object({
  primaryBranch: z.string(),
  branches: z.array(z.string()),
});

export const SetWorktreeArchivedRequestSchema = z.object({
  archived: z.boolean(),
});

export const SetWorktreeArchivedResponseSchema = z.object({
  ok: z.literal(true),
  archived: z.boolean(),
});

export const SetWorktreeLabelRequestSchema = z.object({
  label: z.string().trim().max(80).nullable(),
});

export const SetWorktreeLabelResponseSchema = z.object({
  ok: z.literal(true),
  label: z.string().nullable(),
});

export const ToggleEnabledRequestSchema = z.object({
  enabled: z.boolean(),
});

export const SendWorktreePromptRequestSchema = z.object({
  text: z.string().min(1),
  preamble: z.string().optional(),
});

export const AgentsSendMessageRequestSchema = z.object({
  text: z.string().trim().min(1),
});

export const PullMainRequestSchema = z.object({
  force: z.boolean().optional(),
  repo: z.string().optional(),
});

export const PullMainStatusSchema = z.enum([
  "updated",
  "already_up_to_date",
  "fetch_failed",
  "merge_failed",
  /** The checkout is on some other branch — pulling would move the wrong one. */
  "skipped_wrong_branch",
]);

export const PullMainResponseSchema = z.object({
  status: PullMainStatusSchema,
  from: z.string().optional(),
  to: z.string().optional(),
  error: z.string().optional(),
});

export const ServiceStatusSchema = z.object({
  name: z.string(),
  port: z.number().nullable(),
  running: z.boolean(),
  url: z.string().nullable().optional(),
});

export const PrCommentSchema = z.object({
  type: z.enum(["comment", "inline"]),
  author: z.string(),
  body: z.string(),
  createdAt: z.string(),
  path: z.string().optional(),
  line: z.number().nullable().optional(),
  diffHunk: z.string().optional(),
  isReply: z.boolean().optional(),
});

export const CiCheckSchema = z.object({
  name: z.string(),
  status: z.enum(["pending", "success", "failed", "skipped"]),
  url: z.string().nullable(),
  runId: z.number().nullable(),
});

export const PrEntrySchema = z.object({
  repo: z.string(),
  number: z.number(),
  state: z.enum(["open", "closed", "merged"]),
  url: z.string(),
  updatedAt: z.string(),
  ciStatus: z.enum(["none", "pending", "success", "failed"]),
  ciChecks: z.array(CiCheckSchema),
  comments: z.array(PrCommentSchema),
});

export const AutoNameProviderSchema = z.enum([
  "claude",
  "grok",
  "codex",
  "opencode",
]);

export const AutoNameConfigResponseSchema = z.object({
  autoName: z
    .object({
      provider: AutoNameProviderSchema,
      model: z.string().optional(),
      systemPrompt: z.string().optional(),
    })
    .nullable(),
});

export const WorktreeCreationStateSchema = z.object({
  phase: WorktreeCreationPhaseSchema,
});

export const AppNotificationSchema = z.object({
  id: z.number(),
  branch: z.string(),
  type: z.enum([
    "agent_stopped",
    "pr_opened",
    "runtime_error",
    "worktree_auto_removed",
    "inbox_request",
  ]),
  message: z.string(),
  url: z.string().optional(),
  timestamp: z.number(),
});

export const WorktreeTabSchema = z.object({
  tabId: z.string(),
  /** `agent` is a fresh session of any configured provider, unlike `fork` which
   *  continues the root conversation with the worktree's own agent. */
  kind: z.enum(["root", "fork", "shell", "agent", "reviewer"]),
  label: z.string(),
  seq: z.number().nullable(),
  sessionId: z.string().nullable(),
  paneId: z.string().optional(),
  /** Agent owning this tab's pane; absent on shell tabs and on tabs written
   *  before per-tab agents existed. */
  agent: AgentIdSchema.optional(),
  createdAt: z.string(),
});

/** `sourceTabId` names the OpenCode tab to fork; without it the root is forked. */
export const CreateTabRequestSchema = z.object({
  sourceTabId: z.string().optional(),
});

export const CreateAgentTabRequestSchema = z.object({
  agent: AgentIdSchema,
});

/** Whether a row is the repository's own checkout or a linked worktree. */
export const WorktreeKindSchema = z.enum(["main", "linked"]);

/** Whether a worktree is waiting on an explicit human response.
 *
 *  `user_question` is reserved: no agent adapter can observe a free-text question
 *  today, so the server never sends it. Clients must still handle it rather than
 *  assume only the first two ever arrive. */
export const WorktreeFeedbackStateSchema = z.enum([
  "none",
  "permission_request",
  "user_question",
]);

export const ProjectWorktreeSnapshotSchema = z.object({
  branch: z.string(),
  /** Defaults to "linked" so an older server (which sends no kind) still parses. */
  kind: WorktreeKindSchema.default("linked"),
  label: z.string().nullable(),
  baseBranch: z.string().optional(),
  path: z.string(),
  dir: z.string(),
  archived: z.boolean(),
  profile: z.string().nullable(),
  agentName: AgentIdSchema.nullable(),
  agentLabel: z.string().nullable(),
  agentTerminalStale: z.boolean(),
  mux: z.boolean(),
  dirty: z.boolean(),
  unpushed: z.boolean(),
  paneCount: z.number(),
  status: z.string(),
  /** Whether a human is being waited on. Separate from `status` because an agent
   *  asking a free-text question is still `running`, so the lifecycle cannot express
   *  it. A typed enum rather than `z.string()` (as `status` is) so an unknown state
   *  fails here instead of reaching the UI unhandled. Default keeps older servers,
   *  which send no such field, valid. */
  feedbackState: WorktreeFeedbackStateSchema.default("none"),
  /** What this worktree's agent can do where it runs. Absent on older servers. */
  capabilities: AgentCapabilitiesSchema.optional(),
  elapsed: z.string(),
  services: z.array(ServiceStatusSchema),
  prs: z.array(PrEntrySchema),
  creation: WorktreeCreationStateSchema.nullable(),
  source: WorktreeSourceSchema,
  /** Present when the server-side oneshot watcher is armed for this worktree.
   *  Cleared by `disarmOneshot` on the first browser-originated interaction.
   *  CLI clients read this to detect "user took over" mid-run. */
  oneshot: OneshotConfigSchema.nullable(),
  /** Agent-pane tabs (`tabs[0]` is the root). Default keeps older servers valid. */
  tabs: z.array(WorktreeTabSchema).default([]),
  activeTabId: z.string().nullable().default(null),
});

export const ProjectSnapshotSchema = z.object({
  project: z.object({
    name: z.string(),
    mainBranch: z.string(),
  }),
  worktrees: z.array(ProjectWorktreeSnapshotSchema),
  notifications: z.array(AppNotificationSchema),
});

// Mirrors the Rust `WorktreeConversationProvider`. `codexAppServer`/`claudeCode` name a
// transport, from when more than one existed per agent; `grok` and `opencode` need no such
// distinction, so they use the bare agent id. opencode was missing here even though the
// server has emitted it since that agent shipped.
export const WorktreeConversationProviderSchema = z.enum([
  "codexAppServer",
  "claudeCode",
  "grok",
  "opencode",
]);

export const CodexWorktreeConversationRefSchema = z.object({
  provider: z.literal("codexAppServer"),
  conversationId: z.string(),
  cwd: z.string(),
  lastSeenAt: z.string(),
  threadId: z.string(),
});

export const ClaudeWorktreeConversationRefSchema = z.object({
  provider: z.literal("claudeCode"),
  conversationId: z.string(),
  cwd: z.string(),
  lastSeenAt: z.string(),
  sessionId: z.string(),
});

export const GrokWorktreeConversationRefSchema = z.object({
  provider: z.literal("grok"),
  conversationId: z.string(),
  cwd: z.string(),
  lastSeenAt: z.string(),
  sessionId: z.string(),
});

export const OpencodeWorktreeConversationRefSchema = z.object({
  provider: z.literal("opencode"),
  conversationId: z.string(),
  cwd: z.string(),
  lastSeenAt: z.string(),
  sessionId: z.string(),
});

export const WorktreeConversationRefSchema = z.discriminatedUnion("provider", [
  CodexWorktreeConversationRefSchema,
  ClaudeWorktreeConversationRefSchema,
  GrokWorktreeConversationRefSchema,
  OpencodeWorktreeConversationRefSchema,
]);

export const AgentsUiWorktreeSummarySchema = z.object({
  branch: z.string(),
  baseBranch: z.string().optional(),
  path: z.string(),
  archived: z.boolean(),
  profile: z.string().nullable(),
  agentName: AgentIdSchema.nullable(),
  agentLabel: z.string().nullable(),
  agentTerminalStale: z.boolean(),
  mux: z.boolean(),
  status: z.string(),
  dirty: z.boolean(),
  unpushed: z.boolean(),
  services: z.array(ServiceStatusSchema),
  prs: z.array(PrEntrySchema),
  creating: z.boolean(),
  creationPhase: WorktreeCreationPhaseSchema.nullable(),
  conversation: WorktreeConversationRefSchema.nullable(),
});

export const AgentsUiConversationMessageRoleSchema = z.enum([
  "user",
  "assistant",
]);
export const AgentsUiConversationMessageStatusSchema = z.enum([
  "completed",
  "inProgress",
  "failed",
]);
export const AgentsUiConversationMessageKindSchema = z.enum([
  "text",
  "thinking",
  "toolUse",
  "toolResult",
]);

export const AgentsUiConversationMessageSchema = z.object({
  id: z.string(),
  turnId: z.string(),
  order: z.number().int().nonnegative(),
  role: AgentsUiConversationMessageRoleSchema,
  text: z.string(),
  status: AgentsUiConversationMessageStatusSchema,
  createdAt: z.string().nullable(),
  kind: AgentsUiConversationMessageKindSchema,
  phase: z.string().optional(),
  toolName: z.string().optional(),
  toolCallId: z.string().optional(),
  command: z.string().optional(),
  cwd: z.string().optional(),
  exitCode: z.number().nullable().optional(),
  durationMs: z.number().nullable().optional(),
});

export const AgentsUiConversationStateSchema = z.object({
  provider: WorktreeConversationProviderSchema,
  conversationId: z.string(),
  cwd: z.string(),
  running: z.boolean(),
  activeTurnId: z.string().nullable(),
  messages: z.array(AgentsUiConversationMessageSchema),
});

export const AgentsUiWorktreeConversationResponseSchema = z.object({
  worktree: AgentsUiWorktreeSummarySchema,
  conversation: AgentsUiConversationStateSchema,
});

export const AgentsUiSendMessageResponseSchema = z.object({
  conversationId: z.string(),
  turnId: z.string(),
  running: z.literal(true),
  streaming: z.boolean(),
  /** Something to know about this turn, such as that its reply may be shared. */
  note: z.string().optional(),
});

export const AgentsUiInterruptResponseSchema = z.object({
  conversationId: z.string(),
  turnId: z.string(),
  interrupted: z.literal(true),
  streaming: z.boolean(),
});

export const AgentsUiConversationMessageDeltaEventSchema = z.object({
  type: z.literal("messageDelta"),
  revision: z.number().int().nonnegative(),
  conversationId: z.string(),
  turnId: z.string(),
  itemId: z.string(),
  /** Which kind of message the delta grows; older servers send none (text). */
  kind: AgentsUiConversationMessageKindSchema.optional(),
  order: z.number().int().nonnegative(),
  delta: z.string(),
});

export const AgentsUiConversationMessageUpsertEventSchema = z.object({
  type: z.literal("messageUpsert"),
  revision: z.number().int().nonnegative(),
  conversationId: z.string(),
  message: AgentsUiConversationMessageSchema,
});

export const AgentsUiConversationStatusEventSchema = z.object({
  type: z.literal("conversationStatus"),
  revision: z.number().int().nonnegative(),
  conversationId: z.string(),
  running: z.boolean(),
  activeTurnId: z.string().nullable(),
});

export const AgentsUiConversationErrorEventSchema = z.object({
  type: z.literal("error"),
  message: z.string(),
});

export const AgentsUiConversationEventSchema = z.discriminatedUnion("type", [
  AgentsUiConversationMessageDeltaEventSchema,
  AgentsUiConversationMessageUpsertEventSchema,
  AgentsUiConversationStatusEventSchema,
  AgentsUiConversationErrorEventSchema,
]);

export const WorktreeListResponseSchema = z.object({
  worktrees: z.array(ProjectWorktreeSnapshotSchema),
});

export const UnpushedCommitSchema = z.object({
  hash: z.string(),
  message: z.string(),
});

export const WorktreeDiffResponseSchema = z.object({
  uncommitted: z.string(),
  uncommittedTruncated: z.boolean(),
  gitStatus: z.string(),
  unpushedCommits: z.array(UnpushedCommitSchema),
});

// ── Sebenza tracks (kanban) ──────────────────────────────────────────────────
// These model external `sebenza-tracks-v1` files written by the sebenza plugin
// into `.ai/sebenza/` (snake_case, may evolve), so the schemas are lenient:
// `.passthrough()` keeps unknown keys and unexpected statuses fall back rather
// than failing response validation.
export const TrackStatusSchema = z
  .enum(["backlog", "doing", "blocked", "unblocked", "done"])
  .catch("backlog");

export const PhaseSummarySchema = z
  .object({
    id: z.string(),
    name: z.string(),
    status: TrackStatusSchema,
    blocked_reason: z.string().nullable().optional(),
  })
  .passthrough();

export const TrackProgressSchema = z
  .object({
    total_tasks: z.number(),
    completed_tasks: z.number(),
    percentage: z.number(),
  })
  .passthrough();

export const TrackSchema = z
  .object({
    track_id: z.string(),
    type: z.string().optional(),
    description: z.string(),
    status: TrackStatusSchema,
    blocked_reason: z.string().nullable().optional(),
    created_at: z.string().optional(),
    updated_at: z.string().optional(),
    design_path: z.string().optional(),
    spec_path: z.string().optional(),
    /// `test-plan.md`, from tracks.json `test_plan_path`. The server also fills
    /// this in when the file sits beside spec.md / design.md and the field was omitted.
    test_plan_path: z.string().optional(),
    /// The split architecture docs (`<domain>-architecture.md`) readable beside
    /// the track's other docs. Response-only: the server fills in only the
    /// files that exist.
    architecture_paths: z
      .object({
        business: z.string().optional(),
        application: z.string().optional(),
        data: z.string().optional(),
        security: z.string().optional(),
        technical: z.string().optional(),
      })
      .optional(),
    plan_path: z.string().optional(),
    phases_summary: z.array(PhaseSummarySchema).default([]),
    progress: TrackProgressSchema,
  })
  .passthrough();

export const TracksSchema = z
  .object({
    project: z.object({ name: z.string() }).passthrough().optional(),
    tracks: z.array(TrackSchema).default([]),
  })
  .passthrough();

export const TrackFileQuerySchema = z.object({ path: z.string() });
export const TrackFileResponseSchema = z.object({
  path: z.string(),
  content: z.string(),
  /** Body hash a later save must echo back as `expectedHash`. */
  hash: z.string().optional(),
});
export const SaveTrackFileRequestSchema = z.object({
  path: z.string(),
  expectedHash: z.string(),
  content: z.string(),
});
export const SaveTrackFileResponseSchema = z.object({
  path: z.string(),
  hash: z.string(),
});

// ── Sebenza registry portfolio (`~/.ai/sebenza/registry.json`) ───────────────
// Per the plugin's daemon spec a project whose path or tracks.json has gone
// missing is reported, not dropped — so `tracks` is nullable and `status`
// carries the reason.
export const RegistryProjectStatusSchema = z
  .enum(["ok", "missing_path", "missing_tracks", "invalid_tracks"])
  .catch("ok");

export const RegistryProjectSchema = z
  .object({
    name: z.string(),
    path: z.string(),
    tracks_file: z.string(),
    registered_at: z.string().optional(),
    last_synced: z.string().optional(),
    status: RegistryProjectStatusSchema,
    tracks: TracksSchema.nullable().default(null),
    error: z.string().nullable().optional(),
  })
  .passthrough();

export const PortfolioSchema = z.object({
  registry_path: z.string(),
  exists: z.boolean(),
  error: z.string().nullable().optional(),
  projects: z.array(RegistryProjectSchema).default([]),
});

export const RegistryFileQuerySchema = z.object({
  project: z.string(),
  path: z.string(),
});

export const ServiceConfigSchema = z.object({
  name: z.string(),
  portEnv: z.string(),
});

export const ProfileConfigSchema = z.object({
  name: z.string(),
  systemPrompt: z.string().optional(),
  /** Where this profile runs its agent: host, lxc or apple. */
  runtime: z.string().optional(),
});

export const LinkedRepoInfoSchema = z.object({
  alias: z.string(),
  dir: z.string().optional(),
});

/** A configured external launcher (editor/tool) shown in the "Open in…" menu. */
export const LauncherViewSchema = z.object({
  id: z.string(),
  label: z.string(),
});

export const AppConfigSchema = z.object({
  name: z.string(),
  services: z.array(ServiceConfigSchema),
  profiles: z.array(ProfileConfigSchema),
  agents: z.array(AgentSummarySchema),
  launchers: z.array(LauncherViewSchema),
  defaultProfileName: z.string(),
  defaultAgentId: BuiltInAgentIdSchema,
  autoName: z.boolean(),
  startupEnvs: z.record(z.union([z.string(), z.boolean()])),
  linkedRepos: z.array(LinkedRepoInfoSchema),
  autoRemoveOnMerge: z.boolean(),
  projectDir: z.string(),
  mainBranch: z.string(),
});

export const CiLogsResponseSchema = z.object({
  logs: z.string(),
});

export const WorktreeNameParamsSchema = z.object({
  name: z.string(),
});

export const WorktreeTabParamsSchema = z.object({
  name: z.string(),
  tabId: z.string(),
});

export const CreateTabResponseSchema = z.object({
  tab: WorktreeTabSchema,
});

export const NotificationIdParamsSchema = z.object({
  id: NumberLikePathParamSchema,
});

export const AgentIdParamsSchema = z.object({
  id: AgentIdSchema,
});

export const RunIdParamsSchema = z.object({
  runId: NumberLikePathParamSchema,
});

/** Another Sebenza server running on this machine (migration sensor). Surfaced
 *  by `/api/instances` so the dashboard can prompt the user to consolidate
 *  leftover single-project instances with `sebenza-cli project migrate`. */
export const InstanceSummarySchema = z.object({
  port: z.number(),
  projectDir: z.string(),
});

export const InstancesResponseSchema = z.object({
  instances: z.array(InstanceSummarySchema),
});

export type InstanceSummary = z.infer<typeof InstanceSummarySchema>;
export type InstancesResponse = z.infer<typeof InstancesResponseSchema>;

export const ProjectSummarySchema = z.object({
  prefix: z.string(),
  name: z.string(),
  path: z.string(),
  /** True while at least one client has a terminal/agent WebSocket open on this
   *  project (i.e. it is currently being viewed). */
  active: z.boolean(),
});

/** One project's slice of the cross-project ticker feed.
 *
 *  `worktrees` reuses the per-project snapshot shape so the same `deriveTickerItems`
 *  runs over it — eligibility is defined once, on the client, and cannot drift between
 *  the single-project and cross-project paths. */
export const ActiveWorktreeProjectSchema = z.object({
  prefix: z.string(),
  name: z.string(),
  worktrees: z.array(ProjectWorktreeSnapshotSchema).default([]),
});

export const ActiveWorktreesResponseSchema = z.object({
  projects: z.array(ActiveWorktreeProjectSchema).default([]),
});

export const ProjectsResponseSchema = z.object({
  projects: z.array(ProjectSummarySchema),
});

export const AddProjectRequestSchema = z.object({
  path: z.string().min(1),
});

/** Adding a repo that has no .ai/sebenza.yaml kicks off an async setup job
 *  (scaffold config → analyze with Claude → register); the response says the
 *  job started and the client polls `projectInits`. When the repo already has
 *  config it's registered immediately and `project` is returned. */
export const AddProjectResponseSchema = z.object({
  initializing: z.boolean(),
  path: z.string(),
  project: ProjectSummarySchema.nullable(),
});

/** Phases of the on-add project setup, surfaced so the UI and CLI can show
 *  progress: scaffold the .ai/sebenza.yaml → analyze the repo with Claude → ready
 *  (registered). `failed` means setup errored before the project was usable. */
export const ProjectInitPhaseSchema = z.enum([
  "creating_config",
  "analyzing",
  "ready",
  "failed",
]);

export const ProjectInitStateSchema = z.object({
  path: z.string(),
  phase: ProjectInitPhaseSchema,
  /** Set once the project is registered (phase "ready") so the client can open it. */
  prefix: z.string().nullable(),
  name: z.string().nullable(),
  /** Set when phase is "failed". */
  error: z.string().nullable(),
});

export const ProjectInitsResponseSchema = z.object({
  inits: z.array(ProjectInitStateSchema),
});

export const ProjectPrefixParamsSchema = z.object({
  prefix: z.string(),
});

/** Fold the repos served by leftover single-project instances into this server.
 *  The CLI sends each other instance's projectDir; the server adds + persists
 *  them so this one dashboard serves them going forward. */
export const MigrateProjectsRequestSchema = z.object({
  paths: z.array(z.string().min(1)),
});

export const MigrateProjectsResponseSchema = z.object({
  migrated: z.array(ProjectSummarySchema),
  failed: z.array(z.object({ path: z.string(), error: z.string() })),
});

export type ProjectSummary = z.infer<typeof ProjectSummarySchema>;
export type ProjectsResponse = z.infer<typeof ProjectsResponseSchema>;
export type AddProjectRequest = z.infer<typeof AddProjectRequestSchema>;
export type AddProjectResponse = z.infer<typeof AddProjectResponseSchema>;
export type ProjectInitPhase = z.infer<typeof ProjectInitPhaseSchema>;
export type ProjectInitState = z.infer<typeof ProjectInitStateSchema>;
export type ProjectInitsResponse = z.infer<typeof ProjectInitsResponseSchema>;
export type MigrateProjectsRequest = z.infer<
  typeof MigrateProjectsRequestSchema
>;
export type MigrateProjectsResponse = z.infer<
  typeof MigrateProjectsResponseSchema
>;

export type BuiltInAgentId = z.infer<typeof BuiltInAgentIdSchema>;
export type AgentId = z.infer<typeof AgentIdSchema>;
export type AgentKind = z.infer<typeof AgentKindSchema>;
export type AgentCapabilities = z.infer<typeof AgentCapabilitiesSchema>;
export type AgentSummary = z.infer<typeof AgentSummarySchema>;
export type AgentDetails = z.infer<typeof AgentDetailsSchema>;
export type AgentListResponse = z.infer<typeof AgentListResponseSchema>;
export type UpsertCustomAgentRequest = z.infer<
  typeof UpsertCustomAgentRequestSchema
>;
export type AgentResponse = z.infer<typeof AgentResponseSchema>;
export type ValidateCustomAgentResponse = z.infer<
  typeof ValidateCustomAgentResponseSchema
>;
export type WorktreeCreateMode = z.infer<typeof WorktreeCreateModeSchema>;
export type OneshotConfig = z.infer<typeof OneshotConfigSchema>;
export type WorktreeCreationPhase = z.infer<typeof WorktreeCreationPhaseSchema>;
export type AvailableBranch = z.infer<typeof AvailableBranchSchema>;
// Keep this manual so frontend callers pass booleans instead of raw `"true"`/`"false"` query literals.
export type AvailableBranchesQuery = { includeRemote?: boolean };
export type BranchListResponse = z.infer<typeof BranchListResponseSchema>;
export type CreateWorktreeRequest = z.infer<typeof CreateWorktreeRequestSchema>;
export type OpenWorktreeRequest = z.infer<typeof OpenWorktreeRequestSchema>;
export type LaunchWorktreeRequest = z.infer<typeof LaunchWorktreeRequestSchema>;
export type WorktreeSource = z.infer<typeof WorktreeSourceSchema>;
export type WorktreeKind = z.infer<typeof WorktreeKindSchema>;
export type WorktreeFeedbackState = z.infer<typeof WorktreeFeedbackStateSchema>;
export type ActiveWorktreeProject = z.infer<typeof ActiveWorktreeProjectSchema>;
export type ActiveWorktreesResponse = z.infer<
  typeof ActiveWorktreesResponseSchema
>;
export type CreateWorktreeResponse = z.infer<
  typeof CreateWorktreeResponseSchema
>;
export type SetWorktreeArchivedRequest = z.infer<
  typeof SetWorktreeArchivedRequestSchema
>;
export type SetWorktreeArchivedResponse = z.infer<
  typeof SetWorktreeArchivedResponseSchema
>;
export type SetWorktreeLabelRequest = z.infer<
  typeof SetWorktreeLabelRequestSchema
>;
export type SetWorktreeLabelResponse = z.infer<
  typeof SetWorktreeLabelResponseSchema
>;
export type ToggleEnabledRequest = z.infer<typeof ToggleEnabledRequestSchema>;
export type SendWorktreePromptRequest = z.infer<
  typeof SendWorktreePromptRequestSchema
>;
export type AgentsSendMessageRequest = z.infer<
  typeof AgentsSendMessageRequestSchema
>;
export type PullMainRequest = z.infer<typeof PullMainRequestSchema>;
export type PullMainResult = z.infer<typeof PullMainResponseSchema>;
export type ServiceStatus = z.infer<typeof ServiceStatusSchema>;
export type PrComment = z.infer<typeof PrCommentSchema>;
export type CiCheck = z.infer<typeof CiCheckSchema>;
export type PrEntry = z.infer<typeof PrEntrySchema>;
export type AutoNameConfigResponse = z.infer<
  typeof AutoNameConfigResponseSchema
>;
export type WorktreeCreationState = z.infer<typeof WorktreeCreationStateSchema>;
export type AppNotification = z.infer<typeof AppNotificationSchema>;
export type ProjectWorktreeSnapshot = z.infer<
  typeof ProjectWorktreeSnapshotSchema
>;
export type WorktreeTab = z.infer<typeof WorktreeTabSchema>;
export type WorktreeTabParams = z.infer<typeof WorktreeTabParamsSchema>;
export type CreateTabResponse = z.infer<typeof CreateTabResponseSchema>;
export type ProjectSnapshot = z.infer<typeof ProjectSnapshotSchema>;
export type WorktreeConversationProvider = z.infer<
  typeof WorktreeConversationProviderSchema
>;
export type CodexWorktreeConversationRef = z.infer<
  typeof CodexWorktreeConversationRefSchema
>;
export type ClaudeWorktreeConversationRef = z.infer<
  typeof ClaudeWorktreeConversationRefSchema
>;
export type WorktreeConversationRef = z.infer<
  typeof WorktreeConversationRefSchema
>;
export type AgentsUiWorktreeSummary = z.infer<
  typeof AgentsUiWorktreeSummarySchema
>;
export type AgentsUiConversationMessageRole = z.infer<
  typeof AgentsUiConversationMessageRoleSchema
>;
export type AgentsUiConversationMessageStatus = z.infer<
  typeof AgentsUiConversationMessageStatusSchema
>;
export type AgentsUiConversationMessageKind = z.infer<
  typeof AgentsUiConversationMessageKindSchema
>;
export type AgentsUiConversationMessage = z.infer<
  typeof AgentsUiConversationMessageSchema
>;
export type AgentsUiConversationState = z.infer<
  typeof AgentsUiConversationStateSchema
>;
export type AgentsUiWorktreeConversationResponse = z.infer<
  typeof AgentsUiWorktreeConversationResponseSchema
>;
export type AgentsUiSendMessageResponse = z.infer<
  typeof AgentsUiSendMessageResponseSchema
>;
export type AgentsUiInterruptResponse = z.infer<
  typeof AgentsUiInterruptResponseSchema
>;
export type AgentsUiConversationMessageDeltaEvent = z.infer<
  typeof AgentsUiConversationMessageDeltaEventSchema
>;
export type AgentsUiConversationMessageUpsertEvent = z.infer<
  typeof AgentsUiConversationMessageUpsertEventSchema
>;
export type AgentsUiConversationStatusEvent = z.infer<
  typeof AgentsUiConversationStatusEventSchema
>;
export type AgentsUiConversationErrorEvent = z.infer<
  typeof AgentsUiConversationErrorEventSchema
>;
export type AgentsUiConversationEvent = z.infer<
  typeof AgentsUiConversationEventSchema
>;
export type WorktreeListResponse = z.infer<typeof WorktreeListResponseSchema>;
export type UnpushedCommit = z.infer<typeof UnpushedCommitSchema>;
export type WorktreeDiffResponse = z.infer<typeof WorktreeDiffResponseSchema>;
export type TrackStatus = z.infer<typeof TrackStatusSchema>;
export type PhaseSummary = z.infer<typeof PhaseSummarySchema>;
export type Track = z.infer<typeof TrackSchema>;
export type Tracks = z.infer<typeof TracksSchema>;
export type TrackFileResponse = z.infer<typeof TrackFileResponseSchema>;
export type SaveTrackFileResponse = z.infer<typeof SaveTrackFileResponseSchema>;
export type RegistryProjectStatus = z.infer<typeof RegistryProjectStatusSchema>;
export type RegistryProject = z.infer<typeof RegistryProjectSchema>;
export type Portfolio = z.infer<typeof PortfolioSchema>;
export type ServiceConfig = z.infer<typeof ServiceConfigSchema>;
export type ProfileConfig = z.infer<typeof ProfileConfigSchema>;
export type LinkedRepoInfo = z.infer<typeof LinkedRepoInfoSchema>;
export type LauncherView = z.infer<typeof LauncherViewSchema>;
export type AppConfig = z.infer<typeof AppConfigSchema>;
export type CiLogsResponse = z.infer<typeof CiLogsResponseSchema>;
export type ErrorResponse = z.infer<typeof ErrorResponseSchema>;
export type OkResponse = z.infer<typeof OkResponseSchema>;
export type EnabledResponse = z.infer<typeof EnabledResponseSchema>;

/** A draft's project link. `resolved` is false when the stored path no longer
 *  matches a registered project — the draft still works, the link just cannot
 *  be followed. */
export const InboxProjectLinkSchema = z.object({
  path: z.string(),
  name: z.string().nullable(),
  resolved: z.boolean(),
});

export const DraftStatusSchema = z.enum(["Draft", "Promoted", "Dropped"]);

/** `P0` is most urgent; the inbox lists by priority, then newest. */
export const InboxPrioritySchema = z.enum(["P0", "P1", "P2", "P3"]);
/** `operator` while an override stands; the system agent may not move it. */
export const InboxPrioritySourceSchema = z.enum(["agent", "operator"]);

export const InboxDraftSummarySchema = z.object({
  id: z.string(),
  title: z.string(),
  status: DraftStatusSchema,
  /** Empty for an unparseable draft. The list orders by priority, then this. */
  createdAt: z.string().default(""),
  updatedAt: z.string(),
  project: InboxProjectLinkSchema.nullable(),
  priority: InboxPrioritySchema.default("P2"),
  prioritySource: InboxPrioritySourceSchema.default("agent"),
  /** A request needs the operator: triage or delivery failed. */
  flagged: z.boolean().default(false),
  /** Requests a worktree agent is waiting on the operator for. */
  openRequestCount: z.number().int().nonnegative().default(0),
  isRaw: z.boolean(),
  /** Set while the item is a closed solution; it then counts no requests. */
  closedAt: z.string().optional(),
});

/** Inbox-wide counts for the navigation badge. */
export const InboxSummarySchema = z.object({
  openRequests: z.number().int().nonnegative(),
});

export const InboxDraftListSchema = z.object({
  drafts: z.array(InboxDraftSummarySchema),
});

export const ConversionOutcomeSchema = z.object({
  projectPath: z.string(),
  branch: z.string(),
  baseBranch: z.string().optional(),
  agentId: z.string().nullish(),
  prompt: z.string(),
  /** The system instruction the launch carried, when there was one. */
  systemInstruction: z.string().optional(),
  /** Launched architect-first; false for a direct or operator-only launch. */
  architectFirst: z.boolean().default(false),
  outcome: z.string(),
  worktreePath: z.string().optional(),
  error: z.string().optional(),
  at: z.string(),
  /** The notes this worktree was sent (list hash and types). */
  notesListHash: z.string().optional(),
  noteTypes: z.array(z.string()).optional(),
});

/** `bodyHash` is what a save must echo back; it is the only thing that gates a
 *  write, so a conversion job touching frontmatter cannot provoke a conflict. */
export const InboxDraftSchema = z.object({
  id: z.string(),
  title: z.string(),
  status: DraftStatusSchema,
  createdAt: z.string(),
  updatedAt: z.string(),
  body: z.string(),
  bodyHash: z.string(),
  project: InboxProjectLinkSchema.nullable(),
  priority: InboxPrioritySchema.default("P2"),
  prioritySource: InboxPrioritySourceSchema.default("agent"),
  conversions: z.array(ConversionOutcomeSchema).default([]),
  /** The item's notes in operator order (schema v3). */
  notes: z.array(z.lazy(() => InboxNoteSchema)).default([]),
  /** Token for adding, deleting or reordering notes. */
  listHash: z.string().default(""),
  raw: z.object({ text: z.string(), error: z.string() }).nullable(),
  /** `solution` for a software-factory item; absent for a note. */
  kind: z.enum(["note", "solution"]).optional().catch(undefined),
  /** Set while the item is a closed solution; only a read of the item sends it. */
  closedAt: z.string().optional(),
});

export const CreateInboxDraftRequestSchema = z.object({
  title: z.string(),
  kind: z.enum(["note", "solution"]).optional(),
});

export const SaveInboxDraftBodyRequestSchema = z.object({
  expectedHash: z.string(),
  body: z.string(),
});

export const PatchInboxDraftRequestSchema = z.object({
  title: z.string().optional(),
  projectPath: z.string().nullable().optional(),
  status: DraftStatusSchema.optional(),
});

/** `null` clears the override and hands priority back to the agent. The key
 *  is required: an empty body is refused rather than read as a clear. */
export const SetInboxPriorityRequestSchema = z.object({
  priority: InboxPrioritySchema.nullable(),
});

export const InboxWorktreeKeySchema = z.object({
  project: z.string(),
  branch: z.string(),
});

export const InboxAuthorKindSchema = z.enum([
  "operator",
  "worktree_agent",
  "system_agent",
]);

/** One thread row. Bodies are untrusted text: render as plain text or
 *  sanitised markdown only. `caller` is self-declared, never authenticated. */
export const InboxCommentSchema = z.object({
  eventId: z.string(),
  ts: z.string(),
  author: InboxAuthorKindSchema,
  caller: z.string().nullable(),
  kind: z.enum(["note", "request", "advice", "proposal", "resolution"]),
  body: z.string(),
  title: z.string().nullable(),
  requestId: z.string().nullable(),
  parentEventId: z.string().nullable(),
  warnings: z.array(z.string()).default([]),
  redacted: z.boolean(),
  /** An operator's worktree comment sent to the agent: the latest paste
   *  outcome. Absent or null when it was kept as a note. */
  delivery: z.enum(["delivered", "failed"]).nullish(),
  /** Why the latest paste failed. */
  deliveryError: z.string().nullish(),
});

export const InboxCommentGroupsSchema = z.object({
  overall: z.array(InboxCommentSchema),
  worktrees: z.array(
    InboxWorktreeKeySchema.extend({ comments: z.array(InboxCommentSchema) }),
  ),
});

/** `worktree` absent posts to the overall thread. */
export const PostInboxCommentRequestSchema = z.object({
  body: z.string(),
  worktree: InboxWorktreeKeySchema.optional(),
  /** Paste a worktree-thread comment into the agent pane. Default true. */
  deliver: z.boolean().optional(),
});

export const RedeliverInboxCommentResponseSchema = z.object({
  comment: InboxCommentSchema.nullable(),
});

export const PostInboxCommentResponseSchema = z.object({
  comment: InboxCommentSchema,
});

export const InboxRequestStatusSchema = z.enum([
  "open",
  "proposed",
  "confirmed",
  "resolved",
  "delivery_failed",
  "dismissed",
]);

/** Requests-tab filters (FR-05). There is no Archived filter in v1. */
export const InboxRequestFilterSchema = z.enum([
  "unanswered",
  "answered",
  "dismissed",
  "all",
]);
export type InboxRequestFilter = z.infer<typeof InboxRequestFilterSchema>;

/** The dismissal notice's outbox state. `failed` shows the badge + Retry. */
export const InboxNoticeSchema = z.object({
  key: z.string(),
  state: z.enum(["pending", "sent", "failed"]),
  failures: z.number(),
  lastAttempt: z.number(),
  lastAttemptAt: z.string().nullable(),
  lastError: z.string().nullable(),
});

/** Template summaries: title only, and a fixed result line per status. */
export const InboxRequestSummarySchema = z.object({
  request: z.string(),
  result: z.string().nullable(),
});

/** Where a request came from; absent on servers that predate it. */
export const InboxRequestOriginSchema = z.enum([
  "worktree",
  "approval",
  "verification",
  "solution_problem",
]);

export const InboxRequestSchema = z.object({
  requestId: z.string(),
  /** Absent for a solution problem, which no worktree pane receives. */
  worktree: InboxWorktreeKeySchema.optional(),
  /** Absent means "worktree"; an unknown value is read as absent. */
  origin: InboxRequestOriginSchema.optional().catch(undefined),
  problemId: z.string().optional(),
  title: z.string(),
  body: z.string(),
  status: InboxRequestStatusSchema,
  flagged: z.boolean(),
  proposalId: z.string().nullable(),
  proposal: z.string().nullable(),
  /** `content_hash` of `proposal`: what confirming it must quote. */
  proposalHash: z.string().nullable().default(null),
  /** Secret/PHI scan hits on the proposal; shown before confirm. */
  proposalWarnings: z.array(z.string()).default([]),
  contentHash: z.string().nullable(),
  confirmedText: z.string().nullable(),
  lastReason: z.string().nullable(),
  lastError: z.string().nullable(),
  attempts: z.number(),
  warnings: z.array(z.string()).default([]),
  openedAt: z.string(),
  archivedAt: z.string().nullable().default(null),
  archivedBy: z.string().nullable().default(null),
  dismissedAt: z.string().nullable().default(null),
  dismissedBy: z.string().nullable().default(null),
  summary: InboxRequestSummarySchema.default({ request: "", result: null }),
  notice: InboxNoticeSchema.nullable().default(null),
});

/** One row of a request's history: what happened, who did it, when. */
export const InboxRequestHistoryEntrySchema = z.object({
  kind: z.string(),
  from: InboxRequestStatusSchema.nullable(),
  to: InboxRequestStatusSchema.nullable(),
  actor: z.string(),
  at: z.string(),
  detail: z.string().optional(),
});

export const InboxRequestHistorySchema = z.object({
  history: z.object({
    request: z.lazy(() => InboxRequestSchema),
    answers: z.array(
      z.object({ kind: z.string(), text: z.string(), at: z.string() }),
    ),
    events: z.array(InboxRequestHistoryEntrySchema),
  }),
});
export type InboxRequestHistory = z.infer<
  typeof InboxRequestHistorySchema
>["history"];

export type InboxComment = z.infer<typeof InboxCommentSchema>;
export type InboxCommentGroups = z.infer<typeof InboxCommentGroupsSchema>;
export type InboxRequest = z.infer<typeof InboxRequestSchema>;

export const InboxRequestListSchema = z.object({
  requests: z.array(InboxRequestSchema),
});

/** `contentHash` is the hash of the text the operator was shown: the
 *  proposal, or `body` itself when there is no proposal (an authored
 *  resolution). `body` alongside a proposal is an edit. A stale hash is a
 *  409 and nothing is delivered. */
export const ConfirmInboxRequestSchema = z.object({
  contentHash: z.string(),
  body: z.string().optional(),
});

export const RejectInboxRequestSchema = z.object({
  reason: z.string(),
});

export const InboxRequestResponseSchema = z.object({
  request: InboxRequestSchema,
});

export const RetryInboxTriageResponseSchema = z.object({
  jobId: z.string(),
});

/** A system-agent job (triage, draft-help, convert). `output` is the
 *  validated result, tagged by `jobKind`; `error` never holds agent text. */
export const InboxAgentJobSchema = z.object({
  jobId: z.string(),
  draftId: z.string(),
  kind: z.enum(["triage", "draft_help", "convert"]),
  requestId: z.string().nullable(),
  attempt: z.number(),
  status: z.enum(["queued", "running", "succeeded", "failed"]),
  output: z.record(z.string(), z.unknown()).nullable(),
  error: z.string().nullable(),
  reseeded: z.boolean(),
  enqueuedAt: z.string(),
  startedAt: z.string().nullable(),
  finishedAt: z.string().nullable(),
});

export type InboxAgentJob = z.infer<typeof InboxAgentJobSchema>;

/** One frame of `/api/inbox/:id/agent/stream`. */
export const InboxJobEventSchema = z.object({
  type: z.literal("inbox.job"),
  job: InboxAgentJobSchema,
});

/** `POST /api/inbox/:id/agent/draft-help`. `instruction` optionally steers
 *  the proposal. */
export const InboxDraftHelpRequestSchema = z.object({
  instruction: z.string().optional(),
  /** Improve this note only; absent means the whole item. */
  noteId: z.string().optional(),
});

/** The queued job. Its result arrives on the job (GET or the `inbox.job`
 *  stream) as {@link InboxDraftHelpOutputSchema}; it is never written to the
 *  draft. Applying it is the hash-gated `PUT …/body`, a 409 when stale. */
export const InboxDraftHelpResponseSchema = z.object({
  jobId: z.string(),
});

/** A succeeded draft-help job's `output`. */
export const InboxDraftHelpOutputSchema = z.object({
  jobKind: z.literal("draft_help"),
  proposed_body: z.string(),
  summary: z.string(),
});

export type InboxDraftHelpOutput = z.infer<typeof InboxDraftHelpOutputSchema>;

export const RedactInboxCommentResponseSchema = z.object({
  eventId: z.string(),
  targetEventId: z.string(),
});

/** `POST /api/tracks/:id/complete` — the worktree asking, by the id the
 *  daemon wrote into its control.env. */
export const CompleteTrackRequestSchema = z.object({
  worktreeId: z.string(),
});

/** The review job a completion enqueued: unique on these four values. */
export const ReviewJobKeySchema = z.object({
  trackId: z.string(),
  headSha: z.string(),
  baseSha: z.string(),
  standardsRev: z.string(),
});

export const CompleteTrackResponseSchema = z.object({
  ok: z.literal(true),
  /** False when this job key was already completed (idempotent repeat). */
  appended: z.boolean(),
  projected: z.enum(["applied", "already_done"]),
  job: ReviewJobKeySchema,
});

/** `POST /api/tracks/:id/plan/approve` — the plan as committed at the
 *  branch head and each task's edit boundary (`files` globs). */
export const ApproveTrackPlanResponseSchema = z.object({
  ok: z.literal(true),
  trackId: z.string(),
  headSha: z.string(),
  planSha256: z.string(),
  planContentSha256: z.string(),
  tasks: z.array(z.object({ taskId: z.string(), files: z.array(z.string()) })),
});

/** The kind of a standards-review run; attempts are counted per kind. */
export const ReviewRunKindSchema = z.enum(["first", "second"]);

/** `POST /api/review-runs/claim` — the bearer is the run's single-use token. */
export const ClaimReviewRunRequestSchema = z.object({
  kind: ReviewRunKindSchema,
});

export const ReviewAnchorSchema = z.object({
  path: z.string(),
  line: z.number(),
  side: z.enum(["base", "head"]),
  sha: z.string(),
});

export const ReviewRuleSchema = z.object({
  ruleId: z.string(),
  category: z.string(),
  sourceDoc: z.string(),
  line: z.number(),
  maxLines: z.number().optional(),
});

export const ReviewHunkSchema = z.object({
  oldStart: z.number(),
  oldLines: z.number(),
  newStart: z.number(),
  newLines: z.number(),
  anchor: ReviewAnchorSchema,
});

export const ReviewFileSchema = z.object({
  path: z.string(),
  oldPath: z.string().optional(),
  status: z.string(),
  hunks: z.array(ReviewHunkSchema),
});

/** What a run reads: the merge-base manifest, the in-scope hunks and the
 *  open prior findings it must disposition (none for a second run). */
export const ReviewRunClaimSchema = z.object({
  runId: z.string(),
  jobId: z.string(),
  trackId: z.string(),
  kind: ReviewRunKindSchema,
  attempt: z.number(),
  leaseUntil: z.number(),
  headSha: z.string(),
  baseSha: z.string(),
  standardsRev: z.string(),
  manifest: z.array(ReviewRuleSchema),
  files: z.array(ReviewFileSchema),
  priorFindings: z.array(
    z.object({
      findingId: z.string(),
      ruleId: z.string(),
      path: z.string(),
      line: z.number(),
      description: z.string(),
    }),
  ),
});

const ReviewSpanSchema = z
  .object({ startLine: z.number(), endLine: z.number() })
  .strict();
const ReviewOutcomeSchema = z.enum(["finding", "clean"]);

/** `POST /api/review-runs/:id/submit` — closed like the daemon's schema: no
 *  verdict, scope or status field is accepted anywhere. */
export const SubmitReviewRunRequestSchema = z
  .object({
    dispositions: z.array(
      z
        .object({
          ruleId: z.string(),
          path: z.string(),
          outcome: ReviewOutcomeSchema,
          span: ReviewSpanSchema.optional(),
        })
        .strict(),
    ),
    priorFindings: z
      .array(
        z
          .object({
            findingId: z.string(),
            outcome: ReviewOutcomeSchema,
            span: ReviewSpanSchema.optional(),
          })
          .strict(),
      )
      .optional(),
    findings: z
      .array(
        z
          .object({
            ruleId: z.string(),
            path: z.string(),
            line: z.number(),
            description: z.string().max(500),
          })
          .strict(),
      )
      .optional(),
  })
  .strict();

export type SubmitReviewRunRequest = z.infer<
  typeof SubmitReviewRunRequestSchema
>;

/** The daemon-derived verdict: `reasons` is empty when it passes. */
export const ReviewVerdictSchema = z.object({
  passing: z.boolean(),
  reasons: z.array(z.string()),
});

/** One existing sebenza-review check's result. */
export const ExistingCheckSchema = z
  .object({
    check: z.enum(["requirements", "test_plan", "coverage", "architecture"]),
    status: z.enum(["pass", "fail", "not_applicable"]),
  })
  .strict();

export type ExistingCheck = z.infer<typeof ExistingCheckSchema>;

/** `POST /api/review/tracks/:id/existing-checks` — the worktree asking and
 *  each of the four existing checks exactly once (the daemon checks that). */
export const RecordExistingChecksRequestSchema = z
  .object({
    worktreeId: z.string(),
    checks: z.array(ExistingCheckSchema),
  })
  .strict();

export const RecordExistingChecksResponseSchema = z.object({
  ok: z.literal(true),
  trackId: z.string(),
  jobId: z.string(),
  failed: z.array(z.string()),
  /** Re-derived once a run of the job was accepted; null before that. */
  verdict: ReviewVerdictSchema.nullable(),
});

export const SubmitReviewRunResponseSchema = z.object({
  ok: z.literal(true),
  runId: z.string(),
  jobId: z.string(),
  findingsOpened: z.number(),
  verdict: ReviewVerdictSchema,
});

export const ReviewJobStatusSchema = z.object({
  trackId: z.string(),
  jobId: z.string(),
  headSha: z.string(),
  baseSha: z.string(),
  standardsRev: z.string(),
  state: z.enum([
    "queued",
    "running",
    "verdict",
    "standards-unavailable",
    "scope-unproven",
    "review-failed",
  ]),
  attempts: z.object({ first: z.number(), second: z.number() }),
  blockers: z.array(
    z.object({
      code: z.string(),
      reason: z.string(),
      path: z.string().nullish(),
      line: z.number().nullish(),
      commit: z.string().nullish(),
    }),
  ),
  openRun: z
    .object({
      runId: z.string(),
      kind: ReviewRunKindSchema,
      attempt: z.number(),
      leaseUntil: z.number(),
    })
    .nullable(),
  verdict: ReviewVerdictSchema.nullable(),
  existingChecksRecorded: z.boolean(),
  secondRunPending: z.boolean(),
  /** The operator signed this job off through the gate. */
  signedOff: z.boolean(),
  /** Informational only: never a finding, never a verdict input. */
  notes: z.array(
    z.object({ code: z.string(), category: z.string(), message: z.string() }),
  ),
  /** Why a queued job is not dispatched, e.g. `cli-not-conformant`. */
  queuedReason: z.string().optional(),
});

/** `GET /api/review/tracks/:id` — the track's latest review job, if any. */
export const TrackReviewStatusSchema = z.object({
  trackId: z.string(),
  job: ReviewJobStatusSchema.nullable(),
});

export const ReviewFindingSchema = z.object({
  findingId: z.string(),
  jobId: z.string(),
  ruleId: z.string(),
  status: z.enum([
    "open",
    "needs-operator-decision",
    "resolved",
    "resolved-out-of-scope",
    "rule-withdrawn",
  ]),
  origin: z.enum(["agent", "standards-change", "measured", "boundary"]),
  anchor: ReviewAnchorSchema,
  description: z.string(),
});

/** `POST /api/findings/:id/decision` — the operator settles a finding the
 *  two runs disagree on: confirm keeps it open, reject resolves it. */
export const DecideFindingRequestSchema = z
  .object({ decision: z.enum(["confirm", "reject"]) })
  .strict();

export const DecideFindingResponseSchema = z.object({
  ok: z.literal(true),
  findingId: z.string(),
  from: ReviewFindingSchema.shape.status,
  status: ReviewFindingSchema.shape.status,
  verdict: ReviewVerdictSchema,
});

/** `POST /api/tracks/:id/signoff` — the operator's compare-and-swap gate:
 *  it signs off the latest job only while its verdict passes and the track
 *  ref and merge-base are the reviewed ones. `appended` is false when the
 *  job was already signed off. */
export const SignOffTrackResponseSchema = z.object({
  ok: z.literal(true),
  appended: z.boolean(),
  trackId: z.string(),
  jobId: z.string(),
  headSha: z.string(),
  baseSha: z.string(),
  findingIds: z.array(z.string()),
});

export type SignOffTrackResponse = z.infer<typeof SignOffTrackResponseSchema>;

/** `GET /api/review/tracks/:id/findings` — every finding with its status. */
export const TrackReviewFindingsSchema = z.object({
  trackId: z.string(),
  findings: z.array(ReviewFindingSchema),
});

export const AdvisorySchema = z.object({
  kind: z.string(),
  message: z.string(),
});

/** `systemInstruction` is the reviewed (perhaps edited) instruction from
 *  `convert/instructions`; omit it to launch with `prompt` alone (UC-07a).
 *  `architectFirst` defaults to true and applies only when the project has a
 *  Sebenza workspace; false asks for a direct instruction (UC-07b). */
export const ConversionTargetSchema = z.object({
  projectPath: z.string(),
  branch: z.string(),
  baseBranch: z.string().nullish(),
  agentId: z.string().nullish(),
  /** The work agent's model; unset uses the agent's default. */
  agentModel: z.string().nullish(),
  /** The reviewer/test agent paired with the work agent. */
  reviewer: WorktreeAgentProfileSchema.nullish(),
  prompt: z.string(),
  systemInstruction: z.string().nullish(),
  architectFirst: z.boolean().optional(),
});

/** `POST /api/inbox/:id/convert/instructions`. `project` is the registered
 *  project's path; `prompt` may still be empty. */
export const ConvertInstructionsRequestSchema = z.object({
  targets: z.array(
    z.object({
      project: z.string(),
      branch: z.string(),
      prompt: z.string().optional(),
    }),
  ),
});

export const ConvertInstructionTargetSchema = z.object({
  project: z.string(),
  branch: z.string(),
  /** How the agent named this target (`<project dir>/<branch>`); the key in
   *  a convert job's `output.targets[].project`. */
  key: z.string(),
  /** Null when no instruction is coming: convert with the prompt alone. */
  systemInstruction: z.string().nullable(),
  /** `.ai/sebenza/index.md` exists, so an architect-first launch can run. */
  sebenzaWorkspace: z.boolean(),
});

/** The route waits for the job (bounded by the agent timeout plus slack).
 *  `succeeded`: instructions filled in. `unavailable` / `failed`: `fallback`
 *  is true, every instruction is null; convert with the operator prompt.
 *  `pending`: the wait elapsed first; follow `jobId` on the agent job route
 *  or stream. Always a 200 apart from validation and guard errors. */
export const ConvertInstructionsResponseSchema = z.object({
  jobId: z.string().nullable(),
  status: z.enum(["succeeded", "failed", "unavailable", "pending"]),
  fallback: z.boolean(),
  error: z.string().nullable(),
  targets: z.array(ConvertInstructionTargetSchema),
  advisories: z.array(AdvisorySchema).default([]),
});

export type ConvertInstructionsResponse = z.infer<
  typeof ConvertInstructionsResponseSchema
>;

export const ConvertDraftRequestSchema = z.object({
  targets: z.array(ConversionTargetSchema),
});

/** Advisories are warnings, never refusals — the fan-out has already started
 *  by the time they are read. */
export const ConvertDraftResponseSchema = z.object({
  jobId: z.string(),
  advisories: z.array(AdvisorySchema).default([]),
});

export const ConversionJobSchema = z.object({
  id: z.string(),
  draftId: z.string(),
  total: z.number(),
  outcomes: z.array(ConversionOutcomeSchema),
  finished: z.boolean(),
  error: z.string().optional(),
});

/** One note of an inbox item. `type` is a slug (`general`,
 *  `acceptance_criteria`, ...); `hash` is the token an edit must echo. */
export const InboxNoteSchema = z.object({
  id: z.string(),
  type: z.string(),
  title: z.string(),
  body: z.string(),
  hash: z.string(),
});

export const InboxNotesSchema = z.object({
  notes: z.array(InboxNoteSchema),
  listHash: z.string(),
});

export const InboxNoteWriteSchema = InboxNotesSchema.extend({
  note: InboxNoteSchema,
});

/** A 409 from a note write: the note as it now is (null for a structural
 *  change), and the list hash to retry against. */
export const InboxNoteConflictSchema = z.object({
  error: z.string(),
  current: InboxNoteSchema.nullable(),
  listHash: z.string(),
});

export const AddInboxNoteRequestSchema = z.object({
  type: z.string(),
  title: z.string(),
  body: z.string(),
  afterId: z.string().optional(),
  expectedListHash: z.string(),
  /** Save despite a sensitive-content hit; needs the operator token (Q7). */
  confirmSensitive: z.boolean().optional(),
});

export const UpdateInboxNoteRequestSchema = z.object({
  type: z.string().optional(),
  title: z.string().optional(),
  body: z.string().optional(),
  expectedHash: z.string(),
  /** Save despite a sensitive-content hit; needs the operator token (Q7). */
  confirmSensitive: z.boolean().optional(),
});

/** A refused note write or dry-run: `code` names the one reason.
 *  `schema_invalid` carries `reasons`; `sensitive_content` carries the first
 *  hit's `category` and `location` and every hit's kind, never the text. */
export const NoteRefusalSchema = ErrorResponseSchema.extend({
  code: z.string().optional(),
  reasons: z.array(z.string()).optional(),
  category: z.string().optional(),
  location: z.string().optional(),
  findings: z
    .array(z.object({ category: z.string(), kind: z.string(), location: z.string() }))
    .optional(),
  /** The note a whole-body save was refused on. */
  noteId: z.string().optional(),
});

/** A reusable diagram component. `revision` guards an edit or delete;
 *  `valuesRevision` covers only what a diagram copies. */
export const LibraryComponentSchema = z.object({
  id: z.string(),
  umlType: z.string(),
  name: z.string(),
  stereotype: z.string(),
  description: z.string(),
  tags: z.array(z.string()),
  properties: z.record(z.string(), z.string()),
  createdAt: z.string(),
  updatedAt: z.string(),
  revision: z.string(),
  valuesRevision: z.string(),
  /** Another entry of this type has the same name, from a hand edit. */
  duplicateName: z.boolean().optional(),
});

export const DiagramLibrarySchema = z.object({
  entries: z.array(LibraryComponentSchema),
  /** Files the daemon could not use; it never changes them. */
  unreadable: z.array(z.object({ id: z.string(), reason: z.string() })),
});

export const CreateLibraryComponentRequestSchema = z.object({
  umlType: z.string(),
  name: z.string(),
  stereotype: z.string().optional(),
  description: z.string().optional(),
  tags: z.array(z.string()).optional(),
  properties: z.record(z.string(), z.string()).optional(),
  confirmSensitive: z.boolean().optional(),
});

export const UpdateLibraryComponentRequestSchema = CreateLibraryComponentRequestSchema.extend({
  expectedRevision: z.string(),
});

/** A refused library write: `current` comes with `stale_revision`, `existing` with `name_taken`. */
export const LibraryRefusalSchema = NoteRefusalSchema.extend({
  current: LibraryComponentSchema.optional(),
  existing: LibraryComponentSchema.optional(),
});

/** A shared diagram as the list sends it: no body and no revision. */
export const SharedDiagramSummarySchema = z.object({
  id: z.string(),
  /** The note type an import becomes. */
  type: z.enum(["uml", "diagram"]),
  title: z.string(),
  description: z.string(),
  tags: z.array(z.string()),
  createdAt: z.string(),
  updatedAt: z.string(),
});

/** A whole shared diagram. `revision` guards an edit or delete. */
export const SharedDiagramSchema = SharedDiagramSummarySchema.extend({
  body: z.string(),
  revision: z.string(),
});

export const SharedDiagramsSchema = z.object({
  entries: z.array(SharedDiagramSummarySchema),
  /** Files the daemon could not use; it never changes them. */
  unreadable: z.array(z.object({ id: z.string(), reason: z.string() })),
});

export const CreateSharedDiagramRequestSchema = SharedDiagramSchema.pick({ type: true, title: true, body: true }).extend({
  description: z.string().optional(),
  tags: z.array(z.string()).optional(),
  confirmSensitive: z.boolean().optional(),
});

export const UpdateSharedDiagramRequestSchema = CreateSharedDiagramRequestSchema.extend({
  expectedRevision: z.string(),
});

/** A refused shared-diagram write: `current` comes with `stale_revision`. */
export const SharedDiagramRefusalSchema = NoteRefusalSchema.extend({
  current: SharedDiagramSchema.optional(),
  field: z.string().optional(),
});

/** `GET /api/remote-diagrams/status`. `reason` is an error code. */
export const RemoteDiagramStatusSchema = z.object({
  configured: z.boolean(),
  enabled: z.boolean(),
  reason: z.string().optional(),
  message: z.string().optional(),
  bucket: z.string().optional(),
  /** Sent back when creating or copying, to prove which bucket was meant. */
  space: z.string().optional(),
});

/** A remote diagram's lock. The other `lock…` fields come only with `locked`. */
const remoteLock = {
  lockState: z.enum(["unlocked", "locked", "malformed"]),
  /** Names damaged lock data when force unlocking it. */
  lockVersion: z.string(),
  lockId: z.string().optional(),
  lockHolder: z.string().optional(),
  lockStartedAt: z.string().optional(),
};

export const RemoteDiagramSummarySchema = SharedDiagramSummarySchema.extend(remoteLock);
export const RemoteDiagramSchema = SharedDiagramSchema.extend(remoteLock);

export const RemoteDiagramsSchema = z.object({
  entries: z.array(RemoteDiagramSummarySchema),
  unreadable: z.array(z.object({ id: z.string(), reason: z.string() })),
  /** There are more objects than the listing looked at. */
  truncated: z.boolean(),
});

export const CopyDiagramRequestSchema = z
  .object({ id: z.string(), confirmSensitive: z.boolean().optional() })
  .strict();

/** The only answer that ever carries a lock token. */
export const AcquiredRemoteLockSchema = z.object({ lockId: z.string(), token: z.string() });

/** `gone` means only that the diagram no longer exists. */
export const DeletedRemoteDiagramSchema = z.object({ result: z.enum(["deleted", "gone"]) });

/** The lock the user was shown, or the version of damaged lock data. */
export const ForceUnlockRequestSchema = z.union([
  z.object({ lockId: z.string() }).strict(),
  z.object({ lockVersion: z.string() }).strict(),
]);
export const ForceUnlockedSchema = z.object({ operationId: z.string() });

/** A refused remote call. The lock fields come with `diagram_locked`. */
export const RemoteDiagramRefusalSchema = SharedDiagramRefusalSchema.extend({
  lockId: z.string().optional(),
  lockHolder: z.string().optional(),
  lockStartedAt: z.string().optional(),
});

const WithheldItemSchema = z.object({
  kind: z.enum(["diagram", "component", "message"]),
  /** Null for the message being sent. */
  id: z.string().nullable(),
  title: z.string(),
  revision: z.string(),
  provider: z.string(),
});

const ChatMessageSchema = z.object({
  id: z.string(),
  author: z.enum(["operator", "helper", "error"]),
  text: z.string(),
  createdAt: z.string(),
  /** Where it was sent or came from; empty when it was never sent. */
  provider: z.string(),
  grantsUsed: z.array(z.string()),
  selectedId: z.string().nullable(),
  targetIds: z.array(z.string()),
  componentIds: z.array(z.string()),
  allowChanges: z.string().nullable(),
});

/** One difference a proposal makes. */
const ChangePartSchema = z.object({
  id: z.string(),
  action: z.enum(["added", "changed", "removed"]),
  kind: z.string(),
  name: z.string(),
  before: z.string().optional(),
  after: z.string().optional(),
  needsApproval: z.boolean(),
});

export const DiagramProposalSchema = z.object({
  id: z.string(),
  messageId: z.string(),
  diagramId: z.string().nullable(),
  isNew: z.boolean(),
  title: z.string(),
  /** Empty when it was refused before its diagram was known. */
  type: z.string(),
  state: z.enum(["pending", "applying", "applied", "ignored", "refused", "stale"]),
  reason: z.string().nullable(),
  createdAt: z.string(),
  /** Only while it is pending. */
  body: z.string().nullable(),
  bodyHash: z.string(),
  parts: z.array(ChangePartSchema),
  /** The operator did not pick this diagram. */
  isUnrequested: z.boolean(),
  /** A BPMN diagram that needs positions with Apply. */
  needsLayout: z.boolean(),
  /** Kinds of sensitive-looking text in it. */
  sensitive: z.array(z.string()),
});

export const ChatGrantSchema = z.object({
  id: z.string(),
  kind: WithheldItemSchema.shape.kind,
  itemId: z.string().nullable(),
  revision: z.string(),
  provider: z.string(),
  createdAt: z.string(),
  endedAt: z.string().nullable(),
  endedWhy: z.enum(["revoked", "changed", "provider"]).nullable(),
});

/** `GET /api/diagram-chat`: the diagram helper's conversation. */
export const DiagramChatSchema = z.object({
  messages: z.array(ChatMessageSchema),
  proposals: z.array(DiagramProposalSchema),
  turn: z.object({ messageId: z.string(), startedAt: z.string(), isWaiting: z.boolean() }).nullable(),
  /** Where the next message would go; null when the helper cannot run. */
  provider: z.string().nullable(),
  providerProblem: z.string().nullable(),
  withheld: z.array(WithheldItemSchema),
  grants: z.array(ChatGrantSchema),
});

export const SendChatMessageRequestSchema = z.object({
  text: z.string(),
  selectedId: z.string().optional(),
  targetIds: z.array(z.string()).optional(),
  componentIds: z.array(z.string()).optional(),
  /** The one picked diagram whose changes need no tick. Never removals. */
  allowChanges: z.string().optional(),
});

export const GrantRequestSchema = z.object({
  kind: WithheldItemSchema.shape.kind,
  id: z.string().optional(),
  revision: z.string(),
  provider: z.string(),
});

const PointSchema = z.object({ x: z.number(), y: z.number() });

export const ApplyProposalRequestSchema = z.object({
  bodyHash: z.string(),
  approvedChangeIds: z.array(z.string()),
  confirmSensitive: z.boolean().optional(),
  confirmUnrequested: z.boolean().optional(),
  positions: z
    .object({
      shapes: z.array(
        PointSchema.extend({
          elementId: z.string(),
          width: z.number(),
          height: z.number(),
          expanded: z.boolean().optional(),
        }),
      ),
      edges: z.array(z.object({ elementId: z.string(), points: z.array(PointSchema) })),
    })
    .optional(),
});

export const AppliedProposalSchema = z.object({ diagramId: z.string(), revision: z.string() });

/** A refused chat call: `items` comes with `needs_grant`, `changeIds` with
 *  `approval_required`. */
export const DiagramChatRefusalSchema = NoteRefusalSchema.extend({
  items: z.array(WithheldItemSchema).optional(),
  changeIds: z.array(z.string()).optional(),
});

/** `POST /api/diagrams/validate`: exactly this field. */
export const ValidateSharedDiagramRequestSchema = z.object({ xml: z.string() }).strict();

/** `POST /api/inbox/:id/notes/diagram/validate`: exactly these fields; the
 *  daemon refuses any other. */
export const ValidateDiagramRequestSchema = z
  .object({
    xml: z.string(),
    replaces_note_id: z.string().optional(),
  })
  .strict();

/** One committed version of a note, metadata only (snake_case, as the
 *  history routes emit it). */
export const NoteVersionSchema = z.object({
  version: z.number(),
  generation: z.number(),
  /** SHA-1 over type, title and body: the note's hash before the write. */
  note_hash: z.string(),
  sha256: z.string(),
  /** When the superseding write happened. */
  at: z.string(),
  author: z.enum(["operator", "worktree_agent", "system_agent"]),
  /** Self-declared, never trusted. */
  caller: z.string().nullable(),
  bytes: z.number(),
  kind: z.enum(["replaced", "deleted"]),
  duplicate: z.boolean(),
  /** The body hit the sensitive-content scan and was not kept. */
  withheld: z.boolean(),
});

export const NoteVersionsSchema = z.array(NoteVersionSchema);

/** One earlier body with its metadata; `body` is null when withheld. */
export const NoteVersionBodySchema = NoteVersionSchema.extend({
  note_id: z.string(),
  note_type: z.string(),
  title: z.string(),
  body: z.string().nullable(),
});

/** A note generation that ended in a delete. Read-only: no restore in v1. */
export const DeletedNoteSchema = z.object({
  note_id: z.string(),
  generation: z.number(),
  title: z.string(),
  deleted_at: z.string(),
});

export const DeletedNotesSchema = z.array(DeletedNoteSchema);

export const ReorderInboxNotesRequestSchema = z.object({
  order: z.array(z.string()),
  expectedListHash: z.string(),
});

/** `.ai/sebenza/inbox-notes.json` as the daemon writes it into a converted
 *  worktree (`sebenza-inbox-notes-v1`). Additive: unknown fields pass. */
export const InboxNotesManifestSchema = z.object({
  schema: z.literal("sebenza-inbox-notes-v1"),
  draft_id: z.string(),
  title: z.string(),
  notes: z.array(
    z.object({
      id: z.string(),
      type: z.string(),
      title: z.string(),
      body: z.string(),
    }),
  ),
  siblings: z
    .array(z.object({ branch: z.string(), project_path: z.string() }))
    .default([]),
});

// --- Inbox item graph (GET /api/inbox/:id/graph) ---------------------------

export const GraphProgressSchema = z.object({
  done: z.number(),
  total: z.number(),
});

export const GraphTaskSchema = z.object({
  id: z.string(),
  taskId: z.string(),
  name: z.string(),
  status: z.string(),
  dependsOn: z.array(z.string()).default([]),
  request: z
    .object({
      requestId: z.string().nullable(),
      status: z.string(),
      source: z.enum(["inbox", "plan"]),
    })
    .nullable()
    .default(null),
});

export const GraphPhaseSchema = z.object({
  id: z.string(),
  phaseId: z.string(),
  name: z.string(),
  status: z.string(),
  progress: GraphProgressSchema,
  tasks: z.array(GraphTaskSchema),
});

export const GraphTrackSchema = z.object({
  id: z.string(),
  trackId: z.string(),
  description: z.string(),
  status: z.string(),
  currentPhase: z.string().nullable(),
  designing: z.boolean(),
  errorCode: z.string().nullable(),
  progress: GraphProgressSchema,
  phases: z.array(GraphPhaseSchema),
});

export const GraphWorktreeSchema = z.object({
  id: z.string(),
  branch: z.string(),
  projectPath: z.string(),
  state: z.enum(["ok", "unavailable", "failed", "no_workspace"]),
  errorCode: z.string().nullable(),
  progress: GraphProgressSchema,
  agent: z
    .object({
      status: z.string(),
      feedbackState: z.string(),
      agent: z.string().nullable(),
    })
    .nullable(),
  tracks: z.array(GraphTrackSchema),
});

export const GraphEdgeSchema = z.object({
  from: z.string(),
  to: z.string(),
  kind: z.enum(["contains", "depends_on"]),
  dangling: z.boolean(),
  flag: z.string().nullable(),
});

export const TaskGraphSchema = z.object({
  draftId: z.string(),
  generatedAt: z.string(),
  etag: z.string(),
  truncated: z.boolean(),
  progress: GraphProgressSchema,
  failed: z.number(),
  unavailable: z.number(),
  worktrees: z.array(GraphWorktreeSchema),
  edges: z.array(GraphEdgeSchema),
});
