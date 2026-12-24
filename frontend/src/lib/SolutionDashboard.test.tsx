import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import SolutionDashboard, { DASHBOARD_POLL_MS } from "./SolutionDashboard";
import { fetchInboxGraph, fetchInboxRequests } from "./api";
import { solutionApi, type WorkspaceEntry } from "./solutionApi";

vi.mock("./api", () => ({ fetchInboxGraph: vi.fn(), fetchInboxRequests: vi.fn() }));
vi.mock("./solutionApi", () => ({ solutionApi: { view: vi.fn(), doc: vi.fn() } }));
vi.mock("./inboxMarkdown", () => ({ renderDraftMarkdown: vi.fn(async (s: string) => `<p>${s}</p>`) }));

const graph = vi.mocked(fetchInboxGraph);
const requests = vi.mocked(fetchInboxRequests);

function entry(over: Partial<WorkspaceEntry> = {}): WorkspaceEntry {
  return {
    project: "/code/acme",
    projectName: "acme",
    prefix: "acme",
    branch: "factory/acme-1",
    state: "live",
    worktreePath: "/wt/acme",
    handover: "converted",
    error: null,
    agentStatus: "running",
    dirty: false,
    unpushed: false,
    openPrs: 0,
    ...over,
  };
}
const portal = entry({ project: "/code/portal", projectName: "portal", prefix: "portal", branch: "factory/portal-1", agentStatus: "idle" });

function graphOf(progress: { done: number; total: number }) {
  return {
    kind: "graph",
    graph: {
      etag: "e1",
      worktrees: [{ projectPath: "/code/portal", branch: "factory/portal-1", state: "ok", progress }],
    },
  } as never;
}
function reqs(...rows: { status: string; project?: string; branch?: string }[]) {
  return {
    requests: rows.map((r, i) => ({
      requestId: `R${i}`,
      status: r.status,
      worktree: r.project ? { project: r.project, branch: r.branch } : undefined,
    })),
  } as never;
}

function show(over: Partial<Parameters<typeof SolutionDashboard>[0]> = {}) {
  const props = {
    id: "01S",
    title: "Billing",
    entries: [entry(), portal],
    closed: false,
    onOpenWorktree: vi.fn(),
    onOpenRequests: vi.fn(),
    ...over,
  };
  render(<SolutionDashboard {...props} />);
  return props;
}

beforeEach(() => {
  graph.mockResolvedValue(graphOf({ done: 3, total: 3 }));
  requests.mockResolvedValue(reqs());
  vi.mocked(solutionApi.view).mockResolvedValue({
    handovers: [{ project: "/code/acme", slug: "acme", copyStale: false }],
  } as never);
  vi.mocked(solutionApi.doc).mockResolvedValue({ name: "h", content: "Build the thing", hash: "x" });
});
afterEach(() => vi.clearAllMocks());

describe("SolutionDashboard", () => {
  it("shows the solution and a panel per worktree with project, branch and state", async () => {
    const props = show();
    expect(screen.getByRole("heading", { name: "Billing" })).toBeInTheDocument();
    const acme = screen.getByRole("button", { name: /^Open acme/ });
    expect(acme).toHaveTextContent("factory/acme-1");
    expect(acme).toHaveTextContent("Working");
    expect(acme).toHaveAttribute("data-tone", "working");
    const other = screen.getByRole("button", { name: /^Open portal/ });
    await waitFor(() => expect(other).toHaveAttribute("data-tone", "done"));
    expect(other).toHaveTextContent("3/3 tasks");
    await userEvent.click(other);
    expect(props.onOpenWorktree).toHaveBeenCalledWith(portal);
  });

  it("counts requests waiting on the operator and opens Requests", async () => {
    requests.mockResolvedValue(
      reqs(
        { status: "open", project: "/code/acme", branch: "factory/acme-1" },
        { status: "delivery_failed" },
        { status: "resolved" },
      ),
    );
    const props = show();
    const count = await screen.findByRole("button", { name: "2 requests waiting on you" });
    expect(screen.getByRole("button", { name: /^Open acme/ })).toHaveAttribute("data-tone", "needs_you");
    await userEvent.click(count);
    expect(props.onOpenRequests).toHaveBeenCalled();
  });

  it("opens the handover from a connection without leaving, and returns focus", async () => {
    show();
    const link = screen.getByRole("button", { name: "Handover for acme factory/acme-1" });
    await userEvent.click(link);
    const panel = await screen.findByRole("complementary", { name: "Handover" });
    expect(await within(panel).findByText("Build the thing")).toBeInTheDocument();
    expect(panel).toHaveTextContent("may have been edited");
    expect(solutionApi.doc).toHaveBeenCalledWith("01S", "handover/acme.md");
    await userEvent.click(within(panel).getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("complementary", { name: "Handover" })).toBeNull();
    expect(link).toHaveFocus();
  });

  it("says when the handover changed after it was sent, or there is none", async () => {
    vi.mocked(solutionApi.view).mockResolvedValue({
      handovers: [{ project: "/code/acme", slug: "acme", copyStale: true }],
    } as never);
    show();
    await userEvent.click(screen.getByRole("button", { name: "Handover for acme factory/acme-1" }));
    expect(await screen.findByText(/changed since it was sent/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Handover for portal factory/portal-1" }));
    expect(await screen.findByText("This worktree has no handover document.")).toBeInTheDocument();
  });

  it("is gray and quiet when closed", async () => {
    show({ closed: true });
    for (const name of [/^Open acme/, /^Open portal/])
      expect(screen.getByRole("button", { name })).toHaveAttribute("data-tone", "closed");
    expect(requests).not.toHaveBeenCalled();
  });

  it("says when there are no worktrees", () => {
    show({ entries: [] });
    expect(screen.getByRole("heading", { name: "Billing" })).toBeInTheDocument();
    expect(screen.getByText(/No worktrees yet/)).toBeInTheDocument();
  });

  it("re-reads within five seconds, and flags a failed read instead of guessing", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      show();
      const other = screen.getByRole("button", { name: /^Open portal/ });
      await waitFor(() => expect(other).toHaveAttribute("data-tone", "done"));
      graph.mockResolvedValue(graphOf({ done: 3, total: 5 }));
      await act(async () => vi.advanceTimersByTimeAsync(DASHBOARD_POLL_MS));
      await waitFor(() => expect(other).toHaveAttribute("data-tone", "needs_you"));
      requests.mockRejectedValue(new Error("down"));
      await act(async () => vi.advanceTimersByTimeAsync(DASHBOARD_POLL_MS));
      expect(await screen.findByRole("status")).toHaveTextContent("may be out of date");
      expect(DASHBOARD_POLL_MS).toBeLessThanOrEqual(5000);
    } finally {
      vi.useRealTimers();
    }
  });
});
