import { describe, expect, it } from "vitest";
import { agentCan, forkChoice, worktreeCan } from "./agent-capabilities";
import type { AgentSummary, WorktreeInfo, WorktreeTab } from "./types";

function agent(
  id: string,
  kind: "builtin" | "custom",
  overrides: Partial<AgentSummary["capabilities"]> = {},
): AgentSummary {
  return {
    id,
    label: id,
    kind,
    capabilities: {
      terminal: true,
      inAppChat: kind === "builtin",
      conversationHistory: kind === "builtin",
      interrupt: kind === "builtin",
      resume: kind === "builtin",
      fork: kind === "builtin",
      ...overrides,
      pinnableSessionId: kind === "builtin",
      permissionInterception: false,
    },
  };
}

describe("agentCan", () => {
  it("reads the capability from the agent summary when advertised", () => {
    const agents = [agent("claude", "builtin"), agent("goose", "custom")];
    expect(agentCan(agents, "claude", "fork")).toBe(true);
    expect(agentCan(agents, "goose", "fork")).toBe(false);
  });

  it("prefers the advertised value over the built-in fallback", () => {
    // A server that has disabled forking for claude must be believed.
    const agents = [agent("claude", "builtin", { fork: false })];
    expect(agentCan(agents, "claude", "fork")).toBe(false);
  });

  it("falls back to the built-in table when an older server omits the field", () => {
    // Responses are not validated at runtime, so `fork` can simply be absent.
    const stale = agent("claude", "builtin");
    delete (stale.capabilities as Record<string, unknown>).fork;
    expect(agentCan([stale], "claude", "fork")).toBe(true);
    expect(agentCan([stale], "codex", "fork")).toBe(true);
  });

  it("returns false for a custom agent missing from the fallback table", () => {
    const stale = agent("goose", "custom");
    delete (stale.capabilities as Record<string, unknown>).fork;
    expect(agentCan([stale], "goose", "fork")).toBe(false);
  });

  it("returns false for an unknown agent or a missing id", () => {
    const agents = [agent("claude", "builtin")];
    expect(agentCan(agents, "nope", "fork")).toBe(false);
    expect(agentCan(agents, null, "fork")).toBe(false);
    expect(agentCan(agents, undefined, "fork")).toBe(false);
  });

  it("falls back to the built-in table for grok across every capability it has", () => {
    // grok's flag surface matches claude's, so a stale server must not degrade it to
    // all-false while claude falls back to something sensible.
    const stale = agent("grok", "builtin");
    for (const key of Object.keys(stale.capabilities)) {
      delete (stale.capabilities as Record<string, unknown>)[key];
    }
    expect(agentCan([stale], "grok", "fork")).toBe(true);
    expect(agentCan([stale], "grok", "inAppChat")).toBe(true);
    expect(agentCan([stale], "grok", "conversationHistory")).toBe(true);
    expect(agentCan([stale], "grok", "interrupt")).toBe(true);
    expect(agentCan([stale], "grok", "resume")).toBe(true);
    // `-s/--session-id <uuid>` pins a new session, so the id never needs polling for.
    expect(agentCan([stale], "grok", "pinnableSessionId")).toBe(true);
    // grok's PreToolUse CAN deny, but there is no UI to answer a prompt from the
    // dashboard, so this must stay false until there is.
    expect(agentCan([stale], "grok", "permissionInterception")).toBe(false);
  });

  it("falls back to the design's table for opencode", () => {
    const stale = agent("opencode", "builtin");
    for (const key of Object.keys(stale.capabilities)) {
      delete (stale.capabilities as Record<string, unknown>)[key];
    }
    for (const key of ["fork", "inAppChat", "conversationHistory", "interrupt", "resume"] as const) {
      expect(agentCan([stale], "opencode", key)).toBe(true);
    }
    expect(agentCan([stale], "opencode", "pinnableSessionId")).toBe(false);
    expect(agentCan([stale], "opencode", "permissionInterception")).toBe(false);
  });

  it("resolves inAppChat the same way, so chat and fork share one table", () => {
    const agents = [agent("codex", "builtin"), agent("opencode", "custom")];
    expect(agentCan(agents, "codex", "inAppChat")).toBe(true);
    expect(agentCan(agents, "opencode", "inAppChat")).toBe(false);
  });
});

describe("worktreeCan", () => {
  const off = { inAppChat: false, fork: false } as never;

  it("prefers the worktree's own capabilities, which know the runtime", () => {
    expect(worktreeCan([], { agentName: "claude", capabilities: off }, "inAppChat")).toBe(false);
    expect(worktreeCan([], { agentName: "claude", capabilities: off }, "fork")).toBe(false);
  });

  it("falls back to the agent when an older server sends none", () => {
    expect(worktreeCan([], { agentName: "claude" }, "inAppChat")).toBe(true);
    expect(worktreeCan([], undefined, "inAppChat")).toBe(false);
  });
});

// TS-05, TS-34: which tab the fork button copies, and what it is called.
describe("forkChoice", () => {
  const agents = [
    agent("claude", "builtin"),
    agent("opencode", "builtin"),
    agent("goose", "custom"),
  ];
  const tab = (tabId: string, kind: WorktreeTab["kind"], owner?: string): WorktreeTab => ({
    tabId,
    kind,
    label: tabId === "root" ? "Work" : tabId,
    seq: null,
    sessionId: null,
    agent: owner,
    createdAt: "t",
  });
  const choice = (
    agentName: string,
    activeTabId: string,
    capabilities?: WorktreeInfo["capabilities"],
  ) =>
    forkChoice(agents, {
      agentName,
      activeTabId,
      capabilities,
      tabs: [
        tab("root", "root"),
        tab("OpenCode", "agent", "opencode"),
        tab("Claude", "agent", "claude"),
        tab("terminal", "shell"),
      ],
    });

  it("forks the OpenCode tab on show and names it", () => {
    expect(choice("opencode", "root")).toEqual({ label: "Fork Work", sourceTabId: "root" });
    for (const worktreeAgent of ["opencode", "claude", "goose"]) {
      expect(choice(worktreeAgent, "OpenCode")).toEqual({
        label: "Fork OpenCode",
        sourceTabId: "OpenCode",
      });
    }
  });

  it("forks the root from any other tab, and says so for OpenCode", () => {
    expect(choice("opencode", "terminal")).toEqual({ label: "Fork Work" });
    expect(choice("opencode", "Claude")).toEqual({ label: "Fork Work" });
    for (const active of ["root", "Claude", "terminal"]) {
      expect(choice("claude", active)).toEqual({ label: "Fork" });
    }
  });

  it("offers nothing where nothing can be forked", () => {
    const container = { ...agents[1].capabilities, fork: false };
    expect(choice("opencode", "root", container)).toBeNull();
    expect(choice("goose", "root")).toBeNull();
    expect(forkChoice(agents, undefined)).toBeNull();
  });
});
