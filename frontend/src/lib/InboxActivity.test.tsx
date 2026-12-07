import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { InboxRequest } from "./api-contract";
import { OperatorRequired } from "./operator";

const req = (requestId: string, status: InboxRequest["status"], over: Partial<InboxRequest> = {}): InboxRequest => ({
  requestId,
  worktree: { project: "/code/acme", branch: "fix-x" },
  title: `Title ${requestId}`,
  body: "body",
  status,
  flagged: false,
  proposalId: null,
  proposal: null,
  proposalHash: null,
  proposalWarnings: [],
  contentHash: null,
  confirmedText: null,
  lastReason: null,
  lastError: null,
  attempts: 0,
  warnings: [],
  openedAt: "2026-09-30T10:00:00Z",
  archivedAt: null,
  archivedBy: null,
  dismissedAt: null,
  dismissedBy: null,
  summary: { request: `fix-x: Title ${requestId}`, result: null },
  notice: null,
  ...over,
});

// The server applies the filter; this fake applies the same mapping (FR-05).
const ALL = [
  req("R-open", "open"),
  req("R-failed", "delivery_failed"),
  req("R-resolved", "resolved", { archivedAt: "2026-10-01T00:00:00Z" }),
  req("R-dismissed", "dismissed"),
];
const MAP: Record<string, InboxRequest["status"][]> = {
  unanswered: ["open", "proposed", "delivery_failed"],
  answered: ["confirmed", "resolved"],
  dismissed: ["dismissed"],
};

const api = vi.hoisted(() => ({
  fetchInboxRequests: vi.fn(),
  fetchInboxComments: vi.fn(),
  confirmInboxRequest: vi.fn(),
  dismissInboxRequest: vi.fn(),
  archiveInboxRequest: vi.fn(),
  retryInboxNotice: vi.fn(),
  fetchInboxRequestHistory: vi.fn(),
}));
vi.mock("./api", async (orig) => ({ ...(await orig<object>()), ...api }));

import InboxActivity from "./InboxActivity";

beforeEach(() => {
  vi.clearAllMocks();
  window.history.replaceState(null, "", "/inbox?item=01D");
  api.fetchInboxComments.mockResolvedValue({ overall: [], worktrees: [] });
  api.fetchInboxRequests.mockImplementation(async (_id: string, filter?: string) => ({
    requests: !filter || filter === "all" ? ALL : ALL.filter((r) => MAP[filter].includes(r.status)),
  }));
  api.confirmInboxRequest.mockResolvedValue({});
  api.dismissInboxRequest.mockResolvedValue({});
  api.archiveInboxRequest.mockResolvedValue({});
});

function setup() {
  render(<InboxActivity draftId="01D" worktrees={[]} lastJob={null} onchanged={() => {}} />);
}

const shown = () =>
  screen.queryAllByRole("article").map((a) => a.getAttribute("aria-label"));

describe("InboxActivity filters (TS-36)", () => {
  it("offers exactly Unanswered, Answered, Dismissed and All", async () => {
    setup();
    const bar = await screen.findByRole("group", { name: "Filter requests" });
    const names = within(bar).getAllByRole("button").map((b) => b.textContent);
    expect(names).toEqual(["Unanswered", "Answered", "Dismissed", "All"]);
  });

  it("shows only the mapped statuses for each filter", async () => {
    const user = userEvent.setup();
    setup();
    await screen.findByRole("article", { name: "Request: Title R-open" });
    expect(shown()).toHaveLength(4);
    const bar = screen.getByRole("group", { name: "Filter requests" });

    await user.click(within(bar).getByRole("button", { name: "Unanswered" }));
    expect(api.fetchInboxRequests).toHaveBeenLastCalledWith("01D", "unanswered");
    await screen.findByRole("article", { name: "Request: Title R-failed" });
    expect(shown()).toEqual(["Request: Title R-open", "Request: Title R-failed"]);
    expect(within(bar).getByRole("button", { name: "Unanswered" })).toHaveAttribute("aria-pressed", "true");

    await user.click(within(bar).getByRole("button", { name: "Answered" }));
    await screen.findByRole("article", { name: "Request: Title R-resolved" });
    expect(shown()).toEqual(["Request: Title R-resolved"]);

    await user.click(within(bar).getByRole("button", { name: "Dismissed" }));
    await screen.findByRole("article", { name: "Request: Title R-dismissed" });
    expect(shown()).toEqual(["Request: Title R-dismissed"]);

    await user.click(within(bar).getByRole("button", { name: "All" }));
    await screen.findByRole("article", { name: "Request: Title R-open" });
    expect(shown()).toHaveLength(4);
  });

  it("dismisses through the operator route and reloads", async () => {
    const user = userEvent.setup();
    setup();
    const card = await screen.findByRole("article", { name: "Request: Title R-open" });
    await user.click(within(card).getByRole("button", { name: "Dismiss" }));
    expect(api.dismissInboxRequest).toHaveBeenCalledWith("01D", "R-open");
  });
});

describe("InboxActivity request full screen", () => {
  const proposed = req("R-prop", "proposed", {
    proposalId: "P1",
    proposal: "Use the new loader.",
    proposalHash: "ph",
    summary: { request: "fix-x: Title R-prop", result: "Answer proposed" },
  });

  const region = () => screen.queryByRole("region", { name: /Full-screen request/ });

  beforeEach(() => {
    api.fetchInboxRequests.mockResolvedValue({ requests: [proposed] });
  });

  it("opens from the card, confirms there, and Close returns to the item", async () => {
    const user = userEvent.setup();
    setup();
    const card = await screen.findByRole("article", { name: "Request: Title R-prop" });
    await user.click(within(card).getByRole("button", { name: "Open Title R-prop full screen" }));
    expect(window.location.search).toBe("?item=01D&request=R-prop&view=full");
    const full = await screen.findByRole("region", { name: "Full-screen request Title R-prop" });
    expect(within(full).getByText("Use the new loader.")).toBeInTheDocument();
    expect(within(full).queryByRole("button", { name: "Open Title R-prop full screen" })).toBeNull();
    await user.click(within(full).getByRole("button", { name: "Confirm" }));
    expect(api.confirmInboxRequest).toHaveBeenCalledWith("01D", "R-prop", { contentHash: "ph" });
    await user.click(within(full).getByRole("button", { name: "Close full screen" }));
    await waitFor(() => expect(region()).toBeNull());
    expect(window.location.search).toBe("?item=01D");
    expect(screen.getByRole("article", { name: "Request: Title R-prop" })).toBeInTheDocument();
  });

  it("closes on Esc", async () => {
    const user = userEvent.setup();
    setup();
    const card = await screen.findByRole("article", { name: "Request: Title R-prop" });
    await user.click(within(card).getByRole("button", { name: "Open Title R-prop full screen" }));
    expect(await screen.findByRole("region", { name: "Full-screen request Title R-prop" })).toBeInTheDocument();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(region()).toBeNull());
    expect(window.location.search).toBe("?item=01D");
  });

  it("opens straight from its URL", async () => {
    window.history.replaceState(null, "", "/inbox?item=01D&request=R-prop&view=full");
    setup();
    const full = await screen.findByRole("region", { name: "Full-screen request Title R-prop" });
    expect(within(full).getByText(proposed.body)).toBeInTheDocument();
  });

  it("shows not-found for an unknown request", async () => {
    window.history.replaceState(null, "", "/inbox?item=01D&request=missing&view=full");
    setup();
    const full = await screen.findByRole("region", { name: "Full-screen request" });
    expect(await within(full).findByRole("alert")).toHaveTextContent(/not found/i);
    expect(within(full).getByRole("button", { name: "Close full screen" })).toBeInTheDocument();
  });
});

describe("solution problem sign-in", () => {
  const problem = req("R-prob", "proposed", {
    origin: "solution_problem",
    worktree: undefined,
    proposal: "Use OIDC.",
    proposalId: "01P",
    proposalHash: "ph",
  });

  beforeAll(() => {
    if (!HTMLDialogElement.prototype.showModal) {
      HTMLDialogElement.prototype.showModal = function showModal(this: HTMLDialogElement) {
        this.open = true;
      };
      HTMLDialogElement.prototype.close = function close(this: HTMLDialogElement) {
        this.open = false;
      };
    }
  });

  beforeEach(() => {
    cleanup();
    api.fetchInboxRequests.mockResolvedValue({ requests: [problem] });
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  async function confirmProblem() {
    const user = userEvent.setup();
    render(<InboxActivity draftId="01D" worktrees={[]} lastJob={null} onchanged={() => {}} />);
    const card = await screen.findByRole("article", { name: "Request: Title R-prob" });
    await user.click(within(card).getByRole("button", { name: "Confirm" }));
    return user;
  }

  it("opens a sign-in dialog and resubmits with the operator token", async () => {
    api.confirmInboxRequest
      .mockRejectedValueOnce(new OperatorRequired())
      .mockResolvedValueOnce({ request: problem });
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        new Response(JSON.stringify({ token: "op_fresh", expiresAt: 4_000_000_000 }), {
          status: 200,
          headers: { "content-type": "application/json" },
        }),
      ),
    );
    const user = await confirmProblem();

    expect(await screen.findByRole("heading", { name: "Sign in as the operator" })).toBeInTheDocument();
    expect(screen.queryByText(/sebenza-cli login/)).toBeNull();
    expect(within(screen.getByRole("article", { name: "Request: Title R-prob" })).getByRole("button", { name: "Confirm" })).toBeEnabled();
    expect(api.confirmInboxRequest).toHaveBeenCalledTimes(1);
    expect(api.confirmInboxRequest).toHaveBeenLastCalledWith(
      "01D",
      "R-prob",
      { contentHash: "ph" },
      { operator: true },
    );

    await user.click(screen.getByRole("button", { name: "Sign in" }));
    expect(api.confirmInboxRequest).toHaveBeenCalledTimes(2);
    expect(api.confirmInboxRequest).toHaveBeenLastCalledWith(
      "01D",
      "R-prob",
      { contentHash: "ph" },
      { operator: true },
    );
    expect(screen.queryByRole("heading", { name: "Sign in as the operator" })).toBeNull();
  });

  it("leaves the response in place when sign-in is cancelled", async () => {
    api.confirmInboxRequest.mockRejectedValue(new OperatorRequired());
    const user = await confirmProblem();
    expect(await screen.findByRole("heading", { name: "Sign in as the operator" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("heading", { name: "Sign in as the operator" })).toBeNull();
    expect(api.confirmInboxRequest).toHaveBeenCalledTimes(1);
    expect(screen.queryByText(/sebenza-cli login/)).toBeNull();
    expect(within(screen.getByRole("article", { name: "Request: Title R-prob" })).getByRole("button", { name: "Confirm" })).toBeEnabled();
  });

  it("stays open and explains when the dashboard cannot issue a session", async () => {
    api.confirmInboxRequest.mockRejectedValueOnce(new OperatorRequired());
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        new Response(JSON.stringify({ code: "same_origin_required", error: "refused" }), {
          status: 403,
          headers: { "content-type": "application/json" },
        }),
      ),
    );
    const user = await confirmProblem();
    await user.click(await screen.findByRole("button", { name: "Sign in" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(/sebenza-cli login/);
    expect(screen.getByRole("heading", { name: "Sign in as the operator" })).toBeInTheDocument();
    expect(api.confirmInboxRequest).toHaveBeenCalledTimes(1);
  });

  it("does not ask a worktree request to sign in", async () => {
    const worktree = req("R-wt", "proposed", {
      proposal: "Use the loader.",
      proposalId: "01P",
      proposalHash: "ph",
    });
    api.fetchInboxRequests.mockResolvedValue({ requests: [worktree] });
    api.confirmInboxRequest.mockResolvedValue({});
    const user = userEvent.setup();
    render(<InboxActivity draftId="01D" worktrees={[]} lastJob={null} onchanged={() => {}} />);
    const card = await screen.findByRole("article", { name: "Request: Title R-wt" });
    await user.click(within(card).getByRole("button", { name: "Confirm" }));

    expect(api.confirmInboxRequest).toHaveBeenCalledWith("01D", "R-wt", { contentHash: "ph" });
    expect(screen.queryByRole("heading", { name: "Sign in as the operator" })).toBeNull();
  });
});
