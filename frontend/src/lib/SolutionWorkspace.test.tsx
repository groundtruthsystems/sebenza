import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import SolutionsPage, { WORKSPACE_POLL_MS, parseSolutionRoute, workspaceHref } from "./SolutionWorkspace";
import {
  ApiRefusal,
  closeSolution,
  fetchClosureCheck,
  fetchSolutionWorkspace,
  fetchSolutions,
  reopenSolution,
  type SolutionWorkspaceView,
  type WorkspaceEntry,
} from "./solutionApi";
import { createProjectClient } from "./projectClient";

vi.mock("./NavRail", () => ({ default: () => <nav data-testid="rail" /> }));
vi.mock("./DesignTab", () => ({
  default: ({ draftId, readOnly }: { draftId: string; readOnly?: boolean }) => (
    <div>
      design {draftId}
      {readOnly ? " read-only" : ""}
    </div>
  ),
}));
vi.mock("./SolutionDashboard", () => ({
  default: ({
    title,
    closed,
    onOpenRequests,
    onOpenWorktree,
    entries,
  }: {
    title: string;
    closed: boolean;
    entries: WorkspaceEntry[];
    onOpenRequests: () => void;
    onOpenWorktree: (e: WorkspaceEntry) => void;
  }) => (
    <div>
      dashboard {title}
      {closed ? " closed" : ""}
      <button onClick={onOpenRequests}>dash requests</button>
      <button onClick={() => onOpenWorktree(entries[0])}>dash worktree</button>
    </div>
  ),
}));
vi.mock("./GraphTab", () => ({ default: () => <div>graph page</div> }));
vi.mock("./CoordinatorTab", () => ({
  default: ({ readOnly }: { readOnly?: boolean }) => (
    <div>coordinator page{readOnly ? " read-only" : ""}</div>
  ),
}));
vi.mock("./InboxActivity", () => ({
  default: ({
    worktrees,
    readOnly,
    split,
    lastJob,
  }: {
    worktrees: unknown[];
    readOnly?: boolean;
    split?: boolean;
    lastJob: { jobId: string } | null;
  }) => (
    <div>
      <div>
        requests for {worktrees.length}
        {readOnly ? " read-only" : ""}
      </div>
      {split && <div>split layout</div>}
      {lastJob && <div>job {lastJob.jobId}</div>}
    </div>
  ),
}));
const { token } = vi.hoisted(() => ({ token: { value: "op-token" as string | null } }));
vi.mock("./operator", () => ({
  operatorToken: vi.fn(async () => token.value),
  clearOperatorToken: vi.fn(),
}));
vi.mock("./WorktreePane", () => ({
  default: ({ client, branch }: { client: { base: string }; branch: string }) => (
    <div data-testid="pane">
      {client.base} {branch}
    </div>
  ),
}));
vi.mock("./projectClient", () => ({
  createProjectClient: vi.fn((base: string) => ({ base })),
}));
const stream = vi.hoisted(() => ({ connect: vi.fn() }));
vi.mock("./api", () => ({
  connectInboxAgentStream: stream.connect,
  fetchInboxDraft: vi.fn(async () => ({ notes: [], listHash: "" })),
  fetchProjects: vi.fn(async () => []),
}));
vi.mock("./solutionApi", async () => {
  class ApiRefusal extends Error {
    constructor(
      public status: number,
      public code: string | undefined,
      message: string,
    ) {
      super(message);
    }
  }
  return {
    ApiRefusal,
    fetchSolutionWorkspace: vi.fn(),
    fetchSolutions: vi.fn(async () => []),
    fetchClosureCheck: vi.fn(async () => []),
    closeSolution: vi.fn(async () => ({ recorded: true, closure: null })),
    reopenSolution: vi.fn(async () => ({ recorded: true, phase: "approved" })),
    solutionApi: { view: vi.fn(async () => ({ state: { coordinatorNotes: {} } })) },
  };
});

const workspace = vi.mocked(fetchSolutionWorkspace);

function entry(over: Partial<WorkspaceEntry>): WorkspaceEntry {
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

function view(over: Partial<SolutionWorkspaceView> = {}): SolutionWorkspaceView {
  return {
    id: "01S",
    title: "Billing",
    phase: "handover",
    accepted: true,
    projects: ["acme", "portal"],
    closure: null,
    entries: [
      entry({}),
      entry({
        project: "/code/portal",
        projectName: "portal",
        prefix: "portal",
        branch: "factory/portal-1",
        state: "pending",
        handover: "drafted",
        agentStatus: null,
      }),
      entry({
        project: "/code/old",
        projectName: "old",
        prefix: null,
        branch: "factory/old-1",
        state: "failed",
        error: "git failed",
        agentStatus: null,
      }),
    ],
    ...over,
  };
}

function at(path: string) {
  window.history.pushState(null, "", path);
}

beforeEach(() => {
  token.value = "op-token";
  stream.connect.mockReturnValue(() => {});
  workspace.mockResolvedValue(view());
});

afterEach(() => {
  vi.clearAllMocks();
  at("/");
});

describe("solution routes", () => {
  it("parses workspace, page and worktree, and builds hrefs", () => {
    expect(parseSolutionRoute({ pathname: "/inbox/solutions/01S", search: "?page=graph" })).toEqual({
      id: "01S",
      page: "graph",
      worktree: null,
    });
    expect(parseSolutionRoute({ pathname: "/inbox/solutions", search: "" }).id).toBeNull();
    expect(parseSolutionRoute({ pathname: "/inbox/solutions/01S", search: "?page=x" }).page).toBe(
      "dashboard",
    );
    expect(parseSolutionRoute({ pathname: "/inbox/solutions/01S", search: "" }).page).toBe("dashboard");
    // Saved full-screen design links carry no page; they still open Design.
    for (const search of ["?item=01S&handover=acme&view=full", "?item=01S&view=full&doc=brief", "?item=01S&view=full"])
      expect(parseSolutionRoute({ pathname: "/inbox/solutions/01S", search }).page).toBe("design");
    expect(workspaceHref("01S")).toBe("/inbox/solutions/01S");
    expect(workspaceHref("01S", "dashboard")).toBe("/inbox/solutions/01S");
    expect(workspaceHref("01S", "design")).toBe("/inbox/solutions/01S?page=design");
    expect(workspaceHref("01S", "requests")).toBe("/inbox/solutions/01S?page=requests");
    expect(workspaceHref("01S", undefined, "acme:b")).toBe("/inbox/solutions/01S?wt=acme%3Ab");
  });
});

describe("SolutionWorkspace", () => {
  // TS-11, TS-12: header, pages, and worktrees grouped by project.
  // TS-11: the rail's link lands here with title, phase and projects.
  it("shows the header, the pages and each project's worktrees", async () => {
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    expect(await screen.findByRole("heading", { name: "Billing" })).toBeInTheDocument();
    expect(screen.getByText("handover · acme, portal")).toBeInTheDocument();
    expect(await screen.findByText("dashboard Billing")).toBeInTheDocument();
    const parts = screen.getByLabelText("Solution parts");
    const order = [...parts.querySelectorAll("p, button")].map((n) => n.textContent);
    expect(order.slice(0, 8)).toEqual([
      "Overview",
      "Dashboard",
      "Pages",
      "Coordinator",
      "Design",
      "Requests",
      "Graph",
      "Worktrees",
    ]);
    expect(within(parts).getByText("acme")).toBeInTheDocument();
    expect(within(parts).getByText("portal")).toBeInTheDocument();

    await userEvent.click(within(parts).getByRole("button", { name: "Requests" }));
    expect(window.location.search).toBe("?page=requests");
    expect(screen.getByText("requests for 1")).toBeInTheDocument();
    await userEvent.click(within(parts).getByRole("button", { name: "Graph" }));
    expect(screen.getByText("graph page")).toBeInTheDocument();
  });

  it("opens requests and worktrees from the dashboard", async () => {
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "dash requests" }));
    expect(window.location.search).toBe("?page=requests");
    await userEvent.click(screen.getByRole("button", { name: "Dashboard" }));
    expect(window.location.search).toBe("");
    await userEvent.click(screen.getByRole("button", { name: "dash worktree" }));
    expect(screen.getByTestId("pane")).toHaveTextContent("/acme factory/acme-1");
  });

  // TS-20, TS-22: a live worktree embeds the pane bound to its own project.
  it("embeds a live worktree with its project's client", async () => {
    at("/inbox/solutions/01S?wt=acme%3Afactory%2Facme-1");
    render(<SolutionsPage />);
    expect(await screen.findByTestId("pane")).toHaveTextContent("/acme factory/acme-1");
    expect(vi.mocked(createProjectClient)).toHaveBeenCalledWith("/acme");
  });

  // TS-30, TS-31: a pending entry opens its review; a failed one shows its
  // error; neither gets a terminal.
  it("shows placeholders for pending and failed entries", async () => {
    at("/inbox/solutions/01S?wt=portal%3Afactory%2Fportal-1");
    render(<SolutionsPage />);
    const ph = await screen.findByTestId("entry-placeholder");
    expect(ph).toHaveTextContent("waiting for review");
    await userEvent.click(within(ph).getByRole("button", { name: "Review handover" }));
    expect(screen.getByText("design 01S")).toBeInTheDocument();

    at("/inbox/solutions/01S?wt=%2Fcode%2Fold%3Afactory%2Fold-1");
    await act(async () => window.dispatchEvent(new PopStateEvent("popstate")));
    expect(screen.getByTestId("entry-placeholder")).toHaveTextContent("git failed");
    expect(screen.queryByTestId("pane")).not.toBeInTheDocument();
  });

  // TS-36: the dialog lists warnings, never blocks, and closes.
  it("closes as complete after showing the closure warnings", async () => {
    vi.mocked(fetchClosureCheck).mockResolvedValueOnce([
      { code: "dirty", project: "acme", branch: "factory/acme-1", detail: "The worktree has uncommitted changes." },
      { code: "open_request", project: null, branch: null, detail: "1 request(s) are waiting." },
    ]);
    const changed = vi.fn();
    window.addEventListener("sebenza:solutions-changed", changed);
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Close as complete" }));
    const list = await screen.findByTestId("closure-warnings");
    expect(within(list).getByText("Uncommitted changes")).toBeInTheDocument();
    expect(within(list).getByText("Requests waiting")).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText("Note (optional)"), "Shipped");
    const dialog = screen.getByRole("dialog", { hidden: true });
    await userEvent.click(within(dialog).getByRole("button", { name: "Close as complete", hidden: true }));
    expect(vi.mocked(closeSolution)).toHaveBeenCalledWith("01S", "Shipped", false);
    expect(changed).toHaveBeenCalled();
    window.removeEventListener("sebenza:solutions-changed", changed);
  });

  // TS-45: a scan hit asks once more, then closes with confirmWarnings.
  it("asks before keeping a note that looks sensitive", async () => {
    vi.mocked(closeSolution).mockRejectedValueOnce(new ApiRefusal(422, "scan_warning", "aws key"));
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Close as complete" }));
    await screen.findByText("Nothing outstanding.");
    const dialog = screen.getByRole("dialog", { hidden: true });
    await userEvent.click(within(dialog).getByRole("button", { name: "Close as complete", hidden: true }));
    expect(await screen.findByText(/looks like it holds something sensitive/)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Close anyway", hidden: true }));
    expect(vi.mocked(closeSolution)).toHaveBeenLastCalledWith("01S", "", true);
  });

  // TS-54, TS-56, TS-59: a closed solution is read-only, has no terminals,
  // and can be reopened.
  // TS-54: a closed solution has no terminal, no Close, and a read-only design.
  it("shows a closed solution read-only with Reopen", async () => {
    workspace.mockResolvedValue(
      view({ closure: { at: "2026-12-20T10:00:00Z", by: "operator_session", note: "Done", eventId: "e1" } }),
    );
    at("/inbox/solutions/01S?wt=acme%3Afactory%2Facme-1");
    render(<SolutionsPage />);
    expect(await screen.findByTestId("closed-badge")).toBeInTheDocument();
    expect(screen.getByRole("note")).toHaveTextContent("read-only");
    expect(screen.getByRole("note")).toHaveTextContent("“Done”");
    expect(screen.queryByTestId("pane")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Close as complete" })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Design" }));
    expect(screen.getByText("design 01S read-only")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Reopen" }));
    expect(vi.mocked(reopenSolution)).toHaveBeenCalledWith("01S");
  });

  // TS-53: the archive lists closed solutions with their dates.
  it("lists archived solutions", async () => {
    vi.mocked(fetchSolutions).mockResolvedValueOnce([
      {
        id: "01C",
        title: "Old work",
        phase: "handover",
        projects: ["acme"],
        openRequests: 0,
        updatedAt: "2026-12-01T00:00:00Z",
        closedAt: "2026-12-02T00:00:00Z",
      },
    ]);
    at("/inbox/solutions");
    render(<SolutionsPage />);
    expect(await screen.findByRole("heading", { name: "Archived solutions" })).toBeInTheDocument();
    expect(vi.mocked(fetchSolutions)).toHaveBeenCalledWith("closed");
    expect(screen.getByRole("link", { name: /Old work/ })).toHaveAttribute("href", "/inbox/solutions/01C");
  });

  // TS-08: the header follows the phase on each poll while it stays listed.
  it("shows each later phase in the header as it changes", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const phases = ["revising", "reviewing", "escalated", "agreed"];
      for (const phase of phases) workspace.mockResolvedValueOnce(view({ phase }));
      at("/inbox/solutions/01S");
      render(<SolutionsPage />);
      for (const phase of phases) {
        expect(await screen.findByText(`${phase} · acme, portal`)).toBeInTheDocument();
        await act(async () => vi.advanceTimersByTimeAsync(WORKSPACE_POLL_MS));
      }
    } finally {
      vi.useRealTimers();
    }
  });

  // TS-12: the page is in the URL, so a reload lands on it again.
  it("keeps the page across a reload", async () => {
    at("/inbox/solutions/01S?page=graph");
    const first = render(<SolutionsPage />);
    expect(await screen.findByText("graph page")).toBeInTheDocument();
    first.unmount();
    render(<SolutionsPage />);
    expect(await screen.findByText("graph page")).toBeInTheDocument();
  });

  // TS-14: an unknown id or a failed read shows the error and mounts no pane.
  it("shows an error and no terminal when the workspace cannot be read", async () => {
    const sockets = vi.fn();
    vi.stubGlobal("WebSocket", sockets);
    try {
      workspace.mockRejectedValue(new ApiRefusal(404, undefined, "Not found: 01X"));
      at("/inbox/solutions/01X?wt=acme%3Afactory%2Facme-1");
      render(<SolutionsPage />);
      expect(await screen.findByText("Not found: 01X")).toBeInTheDocument();
      expect(screen.queryByTestId("pane")).toBeNull();
      expect(sockets).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  // TS-16: full screen keeps the workspace path, and closing it lands here.
  it("returns to the workspace page after full screen", async () => {
    const { openFullscreen, closeFullscreen } = await import("./fullscreenRoute");
    at("/inbox/solutions/01S?page=requests");
    render(<SolutionsPage />);
    await screen.findByText("requests for 1");
    act(() => openFullscreen("01S", { request: "R1" }));
    expect(window.location.pathname).toBe("/inbox/solutions/01S");
    expect(new URLSearchParams(window.location.search).get("view")).toBe("full");
    // As after a reload: no in-app origin to go back to.
    window.history.replaceState(null, "", window.location.href);
    act(() => closeFullscreen("01S"));
    expect(window.location.pathname + window.location.search).toBe(
      "/inbox/solutions/01S?page=requests&request=R1",
    );
    expect(screen.getByText("requests for 1")).toBeInTheDocument();
  });

  it("shows requests in the split layout, fed by the item's job stream", async () => {
    at("/inbox/solutions/01S?page=requests");
    render(<SolutionsPage />);
    expect(await screen.findByText("split layout")).toBeInTheDocument();
    expect(stream.connect).toHaveBeenCalledWith("01S", expect.anything());
    const { onJob, onClose } = stream.connect.mock.calls[0][1];
    act(() => onJob({ jobId: "J1", status: "succeeded" }));
    expect(screen.getByText("job J1")).toBeInTheDocument();
    act(() => onClose());
    expect(screen.getByRole("status")).toHaveTextContent(/live updates stopped/i);
  });

  it("opens no job stream for a closed solution", async () => {
    workspace.mockResolvedValue(view({ closure: { at: "2026-12-01T00:00:00Z", note: null } as never }));
    at("/inbox/solutions/01S?page=requests");
    render(<SolutionsPage />);
    expect(await screen.findByText("requests for 1 read-only")).toBeInTheDocument();
    expect(stream.connect).not.toHaveBeenCalled();
  });

  // TS-20, TS-23: one pane at a time, keyed by (project, branch): picking
  // another worktree replaces the pane rather than adding one.
  it("mounts exactly one pane, replaced when another worktree is picked", async () => {
    workspace.mockResolvedValue(
      view({
        entries: [
          entry({}),
          entry({ project: "/code/portal", projectName: "portal", prefix: "portal", branch: "factory/acme-1" }),
        ],
      }),
    );
    at("/inbox/solutions/01S?wt=acme%3Afactory%2Facme-1");
    render(<SolutionsPage />);
    expect(await screen.findByTestId("pane")).toHaveTextContent("/acme factory/acme-1");
    const parts = screen.getByLabelText("Solution parts");
    const branches = within(parts).getAllByRole("button", { name: /factory\/acme-1/ });
    await userEvent.click(branches[1]);
    expect(screen.getAllByTestId("pane")).toHaveLength(1);
    expect(screen.getByTestId("pane")).toHaveTextContent("/portal factory/acme-1");
  });

  // TS-24: closed in another tab, the next poll takes the pane, the Close
  // button and every terminal control away.
  it("drops the pane when another tab closes the solution", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      workspace
        .mockResolvedValueOnce(view())
        .mockResolvedValue(view({ closure: { at: "2026-12-22T10:00:00Z", by: "operator_session", note: null, eventId: "e1" } }));
      at("/inbox/solutions/01S?wt=acme%3Afactory%2Facme-1");
      render(<SolutionsPage />);
      expect(await screen.findByTestId("pane")).toBeInTheDocument();
      await act(async () => vi.advanceTimersByTimeAsync(WORKSPACE_POLL_MS));
      expect(await screen.findByTestId("closed-badge")).toBeInTheDocument();
      expect(screen.queryByTestId("pane")).toBeNull();
      expect(screen.queryByRole("button", { name: "Open Session" })).toBeNull();
      expect(screen.queryByRole("button", { name: "Close as complete" })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  // TS-27, TS-30, TS-31, TS-32: creating, missing, pending and unavailable
  // entries are placeholders; only a pending one offers its review.
  it.each([
    ["creating", "being created", false],
    ["pending", "waiting for review", true],
    ["unavailable", "unregistered or still loading", false],
    ["missing", "gone from its project", false],
  ] as const)("shows %s as a placeholder without a terminal", async (state, text, review) => {
    workspace.mockResolvedValue(view({ entries: [entry({ state, agentStatus: null })] }));
    at("/inbox/solutions/01S?wt=acme%3Afactory%2Facme-1");
    render(<SolutionsPage />);
    const ph = await screen.findByTestId("entry-placeholder");
    expect(ph).toHaveTextContent(text);
    expect(screen.queryByTestId("pane")).toBeNull();
    expect(within(ph).queryByRole("button", { name: "Review handover" }) !== null).toBe(review);
  });

  // TS-35: every warning is listed with the request-channel notice; confirm
  // stays enabled, and Cancel sends no close.
  it("lists the warnings, never blocks, and cancels without closing", async () => {
    vi.mocked(fetchClosureCheck).mockResolvedValueOnce([
      { code: "busy", project: null, branch: null, detail: "A design job is running." },
      { code: "agent_running", project: "acme", branch: "factory/acme-1", detail: "The agent is working." },
      { code: "unpushed", project: "acme", branch: "factory/acme-1", detail: "Unpushed." },
      { code: "open_pr", project: "acme", branch: "factory/acme-1", detail: "PR #4 is open." },
      { code: "pending_handover", project: "portal", branch: "factory/portal-1", detail: "No worktree." },
      { code: "unknown", project: "old", branch: null, detail: "Could not be checked." },
    ]);
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Close as complete" }));
    const list = await screen.findByTestId("closure-warnings");
    expect(within(list).getAllByRole("listitem")).toHaveLength(6);
    const dialog = screen.getByRole("dialog", { hidden: true });
    expect(within(dialog).getByText(/can no longer raise requests through it/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Close as complete", hidden: true })).toBeEnabled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel", hidden: true }));
    expect(vi.mocked(closeSolution)).not.toHaveBeenCalled();
  });

  // TS-41: signed out, Close asks for sign-in before anything is read; cancel
  // sends nothing, signing in opens the dialog.
  it("asks a signed-out operator to sign in before the warnings", async () => {
    token.value = null;
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Close as complete" }));
    expect(await screen.findByText("Sign in as the operator")).toBeInTheDocument();
    expect(vi.mocked(fetchClosureCheck)).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Cancel", hidden: true }));
    expect(vi.mocked(fetchClosureCheck)).not.toHaveBeenCalled();
    expect(vi.mocked(closeSolution)).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "Close as complete" }));
    token.value = "op-token";
    await userEvent.click(await screen.findByRole("button", { name: /Sign in/, hidden: true }));
    expect(await screen.findByText("Nothing outstanding.")).toBeInTheDocument();
    expect(vi.mocked(fetchClosureCheck)).toHaveBeenCalledWith("01S");
  });

  // TS-42: a running job refuses the close with `busy`; once it ends the
  // same dialog closes.
  it("explains busy and closes once the job is done", async () => {
    vi.mocked(closeSolution).mockRejectedValueOnce(new ApiRefusal(409, "busy", "busy"));
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Close as complete" }));
    await screen.findByText("Nothing outstanding.");
    const dialog = screen.getByRole("dialog", { hidden: true });
    const confirm = within(dialog).getByRole("button", { name: "Close as complete", hidden: true });
    await userEvent.click(confirm);
    expect(await screen.findByText(/A solution job is running/)).toBeInTheDocument();
    await userEvent.click(confirm);
    expect(vi.mocked(closeSolution)).toHaveBeenCalledTimes(2);
  });

  // TS-45: editing the note after a scan hit withdraws the confirmation.
  it("only sends confirmWarnings for the note the operator confirmed", async () => {
    vi.mocked(closeSolution).mockRejectedValueOnce(new ApiRefusal(422, "scan_warning", "aws key"));
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Close as complete" }));
    await screen.findByText("Nothing outstanding.");
    const note = screen.getByLabelText("Note (optional)");
    await userEvent.type(note, "AKIA…");
    const dialog = screen.getByRole("dialog", { hidden: true });
    await userEvent.click(within(dialog).getByRole("button", { name: "Close as complete", hidden: true }));
    await screen.findByText(/looks like it holds something sensitive/);
    expect(note).toHaveValue("AKIA…");
    await userEvent.type(note, " fixed");
    expect(within(dialog).getByRole("button", { name: "Close as complete", hidden: true })).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole("button", { name: "Close as complete", hidden: true }));
    expect(vi.mocked(closeSolution)).toHaveBeenLastCalledWith("01S", "AKIA… fixed", false);
  });

  // TS-54: on a closed solution every page is read-only.
  it("hands the read-only flag to every page of a closed solution", async () => {
    workspace.mockResolvedValue(
      view({ closure: { at: "2026-12-20T10:00:00Z", by: "operator_session", note: null, eventId: "e1" } }),
    );
    at("/inbox/solutions/01S?page=coordinator");
    render(<SolutionsPage />);
    expect(await screen.findByText("coordinator page read-only")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Requests" }));
    expect(screen.getByText("requests for 1 read-only")).toBeInTheDocument();
  });

  // TS-56: hostile text in the title and the closure note renders as text.
  it("renders a hostile title and closure note inert", async () => {
    const hostile = `<img src=x onerror="window.__ws_pwned=1"><script>window.__ws_pwned=1</script>`;
    workspace.mockResolvedValue(
      view({
        title: hostile,
        closure: { at: "2026-12-20T10:00:00Z", by: "operator_session", note: hostile, eventId: "e1" },
      }),
    );
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    expect(await screen.findByRole("heading", { name: hostile })).toBeInTheDocument();
    expect(document.querySelector("img[onerror], script")).toBeNull();
    expect((window as unknown as { __ws_pwned?: number }).__ws_pwned).toBeUndefined();
  });

  // TS-59: Reopen returns it to the rail (the rail re-reads on the event).
  it("reopens and tells the rail", async () => {
    workspace
      .mockResolvedValueOnce(
        view({ closure: { at: "2026-12-20T10:00:00Z", by: "operator_session", note: null, eventId: "e1" } }),
      )
      .mockResolvedValue(view());
    const changed = vi.fn();
    window.addEventListener("sebenza:solutions-changed", changed);
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Reopen" }));
    expect(await screen.findByRole("button", { name: "Close as complete" })).toBeInTheDocument();
    expect(changed).toHaveBeenCalledTimes(1);
    window.removeEventListener("sebenza:solutions-changed", changed);
  });
});

