import type { AgentSummary, WorktreeInfo } from "./types";

export type CapabilityKey =
  | "fork"
  | "inAppChat"
  | "conversationHistory"
  | "interrupt"
  | "resume"
  | "pinnableSessionId"
  | "permissionInterception";

/**
 * What the built-in agents can do, used when the server's response doesn't say.
 *
 * Needed because API responses are not validated at runtime, so a Zod
 * `.default()` on a new capability field would claim a value an older server
 * never sent. Falling back on the agent id instead keeps one table of literals
 * here rather than scattering `agentName === "claude" || ...` checks through the
 * components.
 */
const BUILTIN_FALLBACK: Record<string, Partial<Record<CapabilityKey, boolean>>> = {
  claude: {
    fork: true,
    inAppChat: true,
    conversationHistory: true,
    interrupt: true,
    resume: true,
    // Accepts `--session-id`, so Sebenza can choose the id at launch.
    pinnableSessionId: true,
  },
  // grok's flag surface matches claude's almost exactly: `--resume <id> --fork-session`,
  // `-s/--session-id`, `--always-approve`, and a `streaming-messages-json` output that IS
  // the Messages stream-json wire format, so it shares claude's stream parser.
  grok: {
    fork: true,
    inAppChat: true,
    conversationHistory: true,
    interrupt: true,
    resume: true,
    pinnableSessionId: true,
  },
  codex: {
    fork: true,
    inAppChat: true,
    conversationHistory: true,
    interrupt: true,
    resume: true,
    // Codex assigns its own session id; it must be discovered by polling.
    pinnableSessionId: false,
  },
  // Through OpenCode's own service, on the host only; the snapshot says where that is.
  opencode: {
    fork: true,
    inAppChat: true,
    conversationHistory: true,
    interrupt: true,
    resume: true,
    // The service creates the session before the launch.
    pinnableSessionId: false,
  },
};

// No agent gates a tool call yet, so `permissionInterception` is left out of the table
// entirely and resolves false for everyone. claude's and codex's hooks observe only, and
// opencode's `permission.ask` was verified not to fire on 1.18.9. grok is the first that
// COULD claim it - its PreToolUse hook can return a deny decision - but answering a
// permission prompt from the dashboard needs a UI, not just a flag. See TODO.md.

/**
 * Whether `agentId` supports `key`, per the server's advertised capabilities.
 *
 * Unknown agents and unknown capabilities are `false` — an affordance the server
 * would reject should not be offered.
 */
export function agentCan(
  agents: AgentSummary[],
  agentId: string | null | undefined,
  key: CapabilityKey,
): boolean {
  if (!agentId) return false;
  const advertised = agents.find((agent) => agent.id === agentId)?.capabilities[key];
  return advertised ?? BUILTIN_FALLBACK[agentId]?.[key] ?? false;
}

/**
 * Whether the worktree's agent supports `key` where it runs.
 *
 * The snapshot's own capabilities win, because they take the runtime into account: in a
 * container no agent has chat, interrupt or fork. An older server does not send them.
 */
export function worktreeCan(
  agents: AgentSummary[],
  worktree: Pick<WorktreeInfo, "agentName" | "capabilities"> | undefined,
  key: CapabilityKey,
): boolean {
  return worktree?.capabilities?.[key] ?? agentCan(agents, worktree?.agentName, key);
}

/** What the fork button does: which tab's conversation it copies, and its label. */
export interface ForkChoice {
  label: string;
  /** Sent only for an OpenCode tab; every other fork copies the root. */
  sourceTabId?: string;
}

/**
 * The fork offered for a worktree, or null for none.
 *
 * An OpenCode tab on show is the one forked, whatever agent runs the worktree. Otherwise
 * the root is. With OpenCode the label names the tab, since it may be either.
 */
export function forkChoice(
  agents: AgentSummary[],
  worktree:
    | Pick<WorktreeInfo, "agentName" | "capabilities" | "tabs" | "activeTabId">
    | undefined,
): ForkChoice | null {
  if (!worktree) return null;
  const selected = worktree.tabs.find((tab) => tab.tabId === worktree.activeTabId);
  // Fork and agent tabs exist only on the host; the others say so by the worktree's own
  // capability.
  const forkable = worktreeCan(agents, worktree, "fork");
  if (
    selected &&
    selected.kind !== "shell" &&
    (selected.agent ?? worktree.agentName) === "opencode" &&
    (forkable || selected.kind === "fork" || selected.kind === "agent")
  ) {
    return { label: `Fork ${selected.label}`, sourceTabId: selected.tabId };
  }
  if (!forkable) return null;
  if (worktree.agentName !== "opencode") return { label: "Fork" };
  const root = worktree.tabs.find((tab) => tab.kind === "root");
  return { label: `Fork ${root?.label ?? "Work"}` };
}
