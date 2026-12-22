import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import SolutionsPage, { parseSolutionRoute, workspaceHref } from "./SolutionWorkspace";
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
vi.mock("./GraphTab", () => ({ default: () => <div>graph page</div> }));
vi.mock("./CoordinatorTab", () => ({ default: () => <div>coordinator page</div> }));
vi.mock("./InboxActivity", () => ({
  default: ({ worktrees }: { worktrees: unknown[] }) => <div>requests for {worktrees.length}</div>,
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
vi.mock("./api", () => ({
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
      "design",
    );
    expect(workspaceHref("01S", "requests")).toBe("/inbox/solutions/01S?page=requests");
    expect(workspaceHref("01S", undefined, "acme:b")).toBe("/inbox/solutions/01S?wt=acme%3Ab");
  });
});

describe("SolutionWorkspace", () => {
  // TS-11, TS-12: header, pages, and worktrees grouped by project.
  it("shows the header, the pages and each project's worktrees", async () => {
    at("/inbox/solutions/01S");
    render(<SolutionsPage />);
    expect(await screen.findByRole("heading", { name: "Billing" })).toBeInTheDocument();
    expect(screen.getByText("handover · acme, portal")).toBeInTheDocument();
    expect(screen.getByText("design 01S")).toBeInTheDocument();
    const parts = screen.getByLabelText("Solution parts");
    for (const p of ["Design", "Coordinator", "Requests", "Graph"]) {
      expect(within(parts).getByRole("button", { name: p })).toBeInTheDocument();
    }
    expect(within(parts).getByText("acme")).toBeInTheDocument();
    expect(within(parts).getByText("portal")).toBeInTheDocument();

    await userEvent.click(within(parts).getByRole("button", { name: "Requests" }));
    expect(window.location.search).toBe("?page=requests");
    expect(screen.getByText("requests for 1")).toBeInTheDocument();
    await userEvent.click(within(parts).getByRole("button", { name: "Graph" }));
    expect(screen.getByText("graph page")).toBeInTheDocument();
  });

  // TS-20, TS-21: a live worktree embeds the pane bound to its own project.
  it("embeds a live worktree with its project's client", async () => {
    at("/inbox/solutions/01S?wt=acme%3Afactory%2Facme-1");
    render(<SolutionsPage />);
    expect(await screen.findByTestId("pane")).toHaveTextContent("/acme factory/acme-1");
    expect(vi.mocked(createProjectClient)).toHaveBeenCalledWith("/acme");
  });

  // TS-27..TS-31: non-live entries show a placeholder, never a terminal.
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

  // TS-41, TS-36: the dialog lists warnings, never blocks, and closes.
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
});
