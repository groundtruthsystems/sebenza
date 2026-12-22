import { afterEach, describe, expect, it, vi } from "vitest";
import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import WorktreePane, { PANE_POLL_MS } from "./WorktreePane";
import type { ProjectClient } from "./projectClient";
import type { WorktreeInfo } from "./types";

vi.mock("./Terminal", () => ({
  default: ({ worktree, base }: { worktree: string; base: string }) => (
    <div data-testid="terminal">
      {base} {worktree}
    </div>
  ),
}));
vi.mock("./TracksBoard", () => ({ default: () => <div>tracks board</div> }));

function wt(over: Partial<WorktreeInfo> = {}): WorktreeInfo {
  return {
    branch: "factory/acme-1",
    kind: "linked",
    label: null,
    archived: false,
    agent: "working",
    mux: "✓",
    path: "/wt",
    dir: null,
    dirty: false,
    unpushed: false,
    status: "running",
    feedbackState: "none",
    elapsed: "",
    profile: null,
    agentName: null,
    agentLabel: null,
    agentTerminalStale: false,
    services: [],
    paneCount: 1,
    prs: [],
    creating: false,
    creationPhase: null,
    source: "user",
    oneshot: null,
    tabs: [],
    activeTabId: null,
    ...over,
  } as WorktreeInfo;
}

function client(list: WorktreeInfo[]): ProjectClient {
  return {
    base: "/acme",
    fetchWorktrees: vi.fn(async () => list),
    openWorktree: vi.fn(async () => {}),
    createTab: vi.fn(async () => {}),
    createShellTab: vi.fn(async () => {}),
    createAgentTab: vi.fn(async () => {}),
    selectTab: vi.fn(async () => {}),
    deleteTab: vi.fn(async () => {}),
    fetchTracks: vi.fn(async () => null),
    fetchTrackFile: vi.fn(),
    saveTrackFile: vi.fn(),
  } as unknown as ProjectClient;
}

describe("WorktreePane", () => {
  afterEach(() => vi.clearAllMocks());

  // TS-20: the terminal connects through the bound project's base.
  it("connects the terminal through its project's base", async () => {
    render(<WorktreePane client={client([wt()])} branch="factory/acme-1" />);
    expect(await screen.findByTestId("terminal")).toHaveTextContent("/acme factory/acme-1");
  });

  // TS-21: with no tmux session the pane offers Open Session.
  it("offers Open Session when no session runs", async () => {
    const c = client([wt({ mux: "" })]);
    render(<WorktreePane client={c} branch="factory/acme-1" />);
    await userEvent.click(await screen.findByRole("button", { name: "Open Session" }));
    expect(c.openWorktree).toHaveBeenCalledWith("factory/acme-1");
    expect(screen.queryByTestId("terminal")).not.toBeInTheDocument();
  });

  it("says when the worktree is not in its project's list", async () => {
    render(<WorktreePane client={client([])} branch="gone" />);
    expect(await screen.findByText(/not in this project's list/)).toBeInTheDocument();
  });

  it("switches to Tracks", async () => {
    render(<WorktreePane client={client([wt()])} branch="factory/acme-1" />);
    await userEvent.click(await screen.findByRole("button", { name: /Tracks/ }));
    expect(screen.getByText("tracks board")).toBeInTheDocument();
  });

  // TS-21: Open Session, then the next read shows a session and the pane
  // attaches a terminal.
  it("attaches a terminal once Open Session has started one", async () => {
    const c = client([]);
    vi.mocked(c.fetchWorktrees)
      .mockResolvedValueOnce([wt({ mux: "" })])
      .mockResolvedValue([wt({ mux: "\u2713" })]);
    render(<WorktreePane client={c} branch="factory/acme-1" />);
    await userEvent.click(await screen.findByRole("button", { name: "Open Session" }));
    expect(c.openWorktree).toHaveBeenCalledWith("factory/acme-1");
    expect(await screen.findByTestId("terminal")).toHaveTextContent("/acme factory/acme-1");
  });

  // TS-25: a slow project never stacks polls, and a hidden tab sends none.
  it("polls only while visible and never while a read is pending", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let release!: (v: WorktreeInfo[]) => void;
      const c = client([wt()]);
      render(<WorktreePane client={c} branch="factory/acme-1" />);
      await screen.findByTestId("terminal");
      expect(c.fetchWorktrees).toHaveBeenCalledTimes(1);

      vi.mocked(c.fetchWorktrees).mockImplementation(
        () => new Promise<WorktreeInfo[]>((r) => (release = r)),
      );
      await act(async () => vi.advanceTimersByTimeAsync(PANE_POLL_MS));
      expect(c.fetchWorktrees).toHaveBeenCalledTimes(2);
      await act(async () => vi.advanceTimersByTimeAsync(PANE_POLL_MS * 3));
      expect(c.fetchWorktrees).toHaveBeenCalledTimes(2);
      await act(async () => release([wt()]));

      const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
      await act(async () => vi.advanceTimersByTimeAsync(PANE_POLL_MS * 3));
      expect(c.fetchWorktrees).toHaveBeenCalledTimes(2);
      visibility.mockRestore();
    } finally {
      vi.useRealTimers();
    }
  });
});

