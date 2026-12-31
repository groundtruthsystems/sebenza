import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import AgentStatusIcon, { agentIconVisible } from "./AgentStatusIcon";

describe("agentIconVisible", () => {
  it("is visible for working, waiting and error regardless of unread", () => {
    expect(agentIconVisible("working", false)).toBe(true);
    expect(agentIconVisible("waiting", false)).toBe(true);
    expect(agentIconVisible("error", false)).toBe(true);
  });

  it("is visible for done only when unread", () => {
    expect(agentIconVisible("done", true)).toBe(true);
    expect(agentIconVisible("done", false)).toBe(false);
  });

  it("labels a status Sebenza cannot read", () => {
    expect(agentIconVisible("unknown", false)).toBe(true);
    render(<AgentStatusIcon status="unknown" pill />);
    expect(screen.getByText("status unknown")).toBeTruthy();
  });

  it("is hidden for idle and unrecognised statuses", () => {
    expect(agentIconVisible("idle", true)).toBe(false);
    expect(agentIconVisible("", false)).toBe(false);
  });
});
