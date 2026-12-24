import { describe, expect, it } from "vitest";
import { awaitsOperator, panelStatus, type PanelInput } from "./solutionStatus";
import type { WorkspaceEntry } from "./solutionApi";

function status(entry: Partial<WorkspaceEntry>, over: Partial<PanelInput> = {}) {
  return panelStatus({
    entry: { state: "live", agentStatus: "running", handover: "converted", ...entry },
    closed: false,
    waiting: 0,
    progress: { done: 1, total: 4 },
    ...over,
  });
}
const DONE = { done: 4, total: 4 };

describe("panelStatus", () => {
  it.each(["starting", "running"])("is working while the agent is %s", (agentStatus) => {
    expect(status({ agentStatus }).tone).toBe("working");
  });

  it.each([
    ["the agent awaits permission", { agentStatus: "awaiting_permission" }, {}],
    ["the agent has an error", { agentStatus: "error" }, {}],
    ["a request waits on the operator", {}, { waiting: 1 }],
    ["creation failed", { state: "failed", agentStatus: null }, {}],
    ["the worktree is missing", { state: "missing", agentStatus: null }, {}],
    ["the handover awaits review", { state: "pending", handover: "drafted", agentStatus: null }, {}],
    ["the agent is idle with tasks left", { agentStatus: "idle" }, {}],
    ["the agent stopped with tasks left", { agentStatus: "stopped" }, {}],
  ] as const)("needs the operator when %s", (_, entry, over) => {
    expect(status(entry, over).tone).toBe("needs_you");
  });

  it.each(["idle", "stopped", "closed"])("is done when every task is done and the agent is %s", (agentStatus) => {
    expect(status({ agentStatus }, { progress: DONE }).tone).toBe("done");
  });

  it.each([
    ["the agent session is closed with tasks left", { agentStatus: "closed" }, {}],
    ["the worktree is unavailable", { state: "unavailable", agentStatus: null }, {}],
    ["the worktree is being created", { state: "creating", agentStatus: null }, {}],
    ["nothing is planned and the agent is idle", { agentStatus: "idle" }, { progress: { done: 0, total: 0 } }],
    ["progress could not be read", { agentStatus: "idle" }, { progress: null }],
  ] as const)("is inactive when %s", (_, entry, over) => {
    expect(status(entry, over).tone).toBe("inactive");
  });

  it("applies closed, then waiting, then working, then done", () => {
    expect(status({ agentStatus: "error" }, { closed: true, waiting: 2 }).tone).toBe("closed");
    expect(status({ agentStatus: "running" }, { waiting: 1, progress: DONE }).tone).toBe("needs_you");
    expect(status({ agentStatus: "running" }, { progress: DONE }).tone).toBe("working");
    expect(status({ state: "unavailable", agentStatus: null }, { waiting: 1 }).tone).toBe("needs_you");
  });

  it("says why in words", () => {
    expect(status({}, { waiting: 2 }).label).toBe("2 requests waiting on you");
    expect(status({ agentStatus: "idle" }, { progress: null }).label).toBe("Progress unknown");
    expect(status({ agentStatus: "idle" }, { progress: { done: 0, total: 0 } }).label).toBe("No tasks planned");
  });
});

describe("awaitsOperator", () => {
  // The same rule as the rail badge (`awaits_operator` in inbox_service.rs).
  it("counts open, proposed and failed deliveries only", () => {
    const all = ["open", "proposed", "confirmed", "resolved", "delivery_failed", "dismissed"] as const;
    expect(all.filter(awaitsOperator)).toEqual(["open", "proposed", "delivery_failed"]);
  });
});
