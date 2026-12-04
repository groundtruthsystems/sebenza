import { describe, expect, it } from "vitest";
import { pairProblem } from "./agentPair";

describe("pairProblem", () => {
  it("accepts a reviewer on another agent", () => {
    expect(pairProblem({ agent: "claude" }, { agent: "codex" })).toBeNull();
  });

  it("needs a reviewer model on the same agent", () => {
    expect(pairProblem({ agent: "claude", model: "a" }, { agent: "Claude" })).toMatch(/model/);
  });

  it("refuses the same model and leaves capability to the daemon", () => {
    expect(pairProblem({ agent: "claude", model: "opus" }, { agent: "claude", model: "OPUS" })).toMatch(
      /both run/,
    );
    expect(pairProblem({ agent: "claude", model: "opus" }, { agent: "claude", model: "fable" })).toBeNull();
  });

  it("defers to the daemon when the work model is unknown", () => {
    expect(pairProblem({ agent: "claude" }, { agent: "claude", model: "fable" })).toBeNull();
    expect(pairProblem({ agent: "claude", model: null }, { agent: "claude", model: "fable" })).toMatch(
      /model/,
    );
  });
});
