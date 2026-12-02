import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import CreateWorktreeDialog, { type ReviewerChoices } from "./CreateWorktreeDialog";
import { builtinAgentCapabilities } from "./api-contract/test-fixtures";
import type { AgentSummary } from "./types";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

const agents: AgentSummary[] = [
  { id: "claude", label: "Claude", kind: "builtin", capabilities: builtinAgentCapabilities() },
  { id: "codex", label: "Codex", kind: "builtin", capabilities: builtinAgentCapabilities() },
];

const choices = (projectReviewer: ReviewerChoices["projectReviewer"]) => async (): Promise<ReviewerChoices> => ({
  agents: [
    { agent: "claude", installed: true, enforcement: "verified", canReview: true },
    { agent: "codex", installed: true, enforcement: "verified", canReview: true },
  ],
  projectReviewer,
});

function setup(projectReviewer: ReviewerChoices["projectReviewer"]) {
  const oncreate = vi.fn();
  render(
    <CreateWorktreeDialog
      profiles={[{ name: "default" } as never]}
      agents={agents}
      defaultAgentId="claude"
      includeRemoteBranches={false}
      reviewerChoices={choices(projectReviewer)}
      oncreate={oncreate}
      oncancel={vi.fn()}
    />,
  );
  return { oncreate };
}

describe("CreateWorktreeDialog work/reviewer pair", () => {
  it("starts from the project reviewer and sends the pair", async () => {
    const user = userEvent.setup();
    const { oncreate } = setup({ agent: "codex" });
    const reviewer = screen.getByLabelText("Reviewer / test agent agent");
    await waitFor(() => expect(reviewer).toHaveValue("codex"));
    await user.type(screen.getByLabelText(/Work agent model/), "claude-opus-5-5");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(oncreate).toHaveBeenCalledWith(
      expect.objectContaining({
        agents: ["claude"],
        agentModel: "claude-opus-5-5",
        reviewer: { agent: "codex" },
      }),
    );
  });

  it("refuses a reviewer that is not independent of the work agent", async () => {
    const user = userEvent.setup();
    const { oncreate } = setup(null);
    await waitFor(() =>
      expect(screen.getByRole("option", { name: "Codex" })).toBeInTheDocument(),
    );
    await user.selectOptions(screen.getByLabelText("Reviewer / test agent agent"), "claude");
    expect(screen.getByText(/both need a model set/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Create" })).toBeDisabled();
    expect(oncreate).not.toHaveBeenCalled();
  });

  it("sends no reviewer when none is chosen or configured", async () => {
    const user = userEvent.setup();
    const { oncreate } = setup(null);
    await user.click(screen.getByRole("button", { name: "Create" }));
    const request = oncreate.mock.calls[0][0];
    expect(request.reviewer).toBeUndefined();
    expect(request.agentModel).toBeUndefined();
  });
});
