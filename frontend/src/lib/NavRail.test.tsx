import { afterEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import NavRail, { INBOX_SUMMARY_POLL_MS, SOLUTIONS_POLL_MS, initials } from "./NavRail";
import { fetchInboxSummary } from "./api";
import { fetchSolutions } from "./solutionApi";

vi.mock("./api", () => ({
  fetchInboxSummary: vi.fn(async () => ({ openRequests: 0 })),
}));

vi.mock("./solutionApi", () => ({
  fetchSolutions: vi.fn(async () => []),
}));

const solutions = vi.mocked(fetchSolutions);

function sol(id: string, title: string, openRequests: number) {
  return {
    id,
    title,
    phase: "approved",
    projects: ["acme"],
    openRequests,
    updatedAt: "2026-12-22T00:00:00Z",
    closedAt: null,
  };
}

const summary = vi.mocked(fetchInboxSummary);

describe("NavRail", () => {
  it("marks the active destination", () => {
    render(<NavRail active="inbox" projectBase="/demo" />);
    expect(screen.getByLabelText("Inbox")).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(screen.getByLabelText("Registry")).not.toHaveAttribute(
      "aria-current",
    );
  });

  it("returns to the terminal view in place when the dashboard owns it", async () => {
    const onSelectView = vi.fn();
    const user = userEvent.setup();
    render(<NavRail active="worktrees" onSelectView={onSelectView} />);

    await user.click(screen.getByLabelText("Worktrees"));
    expect(onSelectView).toHaveBeenCalledWith("terminal");
  });

  it("navigates into the project when it cannot flip view state", () => {
    render(<NavRail active="inbox" projectBase="/demo" />);
    expect(screen.getByLabelText("Worktrees")).toHaveAttribute("href", "/demo/");
  });

  it("hides worktrees rather than linking nowhere", () => {
    // With no project registered there is nothing to switch to; a dead link
    // would be worse than an absent one.
    render(<NavRail active="inbox" projectBase="" />);
    expect(screen.queryByLabelText("Worktrees")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Inbox")).toBeInTheDocument();
    expect(screen.getByLabelText("Registry")).toBeInTheDocument();
  });

  it("leads with the diagrams, then the inbox", () => {
    render(<NavRail active="inbox" projectBase="/demo" />);
    const labels = [...document.querySelectorAll(".nav-rail-btn")].map((b) =>
      b.getAttribute("aria-label"),
    );
    expect(labels).toEqual(["Diagrams", "Inbox", "Worktrees", "Archived solutions", "Registry"]);
  });

  it("links to the shared diagrams and marks them when open", () => {
    render(<NavRail active="diagrams" projectBase="/demo" />);
    expect(screen.getByLabelText("Diagrams")).toHaveAttribute("href", "/inbox/diagrams");
    expect(screen.getByLabelText("Diagrams")).toHaveAttribute("aria-current", "page");
    expect(screen.getByLabelText("Inbox")).not.toHaveAttribute("aria-current");
  });

  // UC-01 / TS-06 / TS-08: accepted solutions sit under Worktrees, one
  // initials button each with a hover title and a request badge; the archive
  // is always reachable from the group.
  // TS-11: the rail entry links to its workspace.
  it("lists active solutions under worktrees, then the archive", async () => {
    solutions.mockResolvedValueOnce([
      {
        id: "01A",
        title: "Billing invoices",
        phase: "approved",
        projects: ["acme"],
        openRequests: 2,
        updatedAt: "2026-12-22T00:00:00Z",
        closedAt: null,
      },
    ]);
    render(<NavRail active="solutions" projectBase="/demo" activeSolutionId="01A" />);
    const link = await screen.findByTestId("rail-solution");
    expect(solutions).toHaveBeenCalledWith("active");
    expect(link).toHaveAttribute("href", "/inbox/solutions/01A");
    expect(link).toHaveAttribute("title", "Billing invoices");
    expect(link).toHaveAttribute("aria-current", "page");
    expect(link).toHaveTextContent("BI");
    expect(screen.getByLabelText("2 open requests")).toBeInTheDocument();
    expect(screen.getByLabelText("Archived solutions")).toHaveAttribute("href", "/inbox/solutions");
    expect(screen.getByLabelText("Archived solutions")).not.toHaveAttribute("aria-current");
  });

  // TS-06: two active solutions, each named for hover (title) and for focus
  // and screen readers (accessible name), with its own badge.
  it("shows every active solution with its name and badge", async () => {
    solutions.mockResolvedValueOnce([sol("01A", "Billing invoices", 1), sol("01B", "Partner portal", 0)]);
    render(<NavRail active="inbox" projectBase="/demo" />);
    const group = await screen.findByRole("group", { name: "Solutions" });
    const links = await within(group).findAllByTestId("rail-solution");
    expect(links.map((l) => l.getAttribute("title"))).toEqual(["Billing invoices", "Partner portal"]);
    expect(screen.getByRole("link", { name: "Solution: Partner portal" })).toBeInTheDocument();
    expect(within(links[0]).getByLabelText("1 open request")).toBeInTheDocument();
    expect(within(links[1]).queryByRole("status")).toBeNull();
    // Under Worktrees: the group follows it in the rail.
    const worktrees = screen.getByLabelText("Worktrees");
    expect(worktrees.compareDocumentPosition(group) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  // TS-09: approved or closed elsewhere shows on the next poll; a hidden tab
  // sends nothing until it is visible again.
  it("follows the list on its poll, and only while visible", async () => {
    vi.useFakeTimers();
    try {
      solutions.mockResolvedValueOnce([]).mockResolvedValueOnce([sol("01A", "Billing", 0)]);
      render(<NavRail active="inbox" />);
      await act(async () => {});
      expect(screen.queryByTestId("rail-solution")).toBeNull();
      await act(async () => vi.advanceTimersByTimeAsync(SOLUTIONS_POLL_MS));
      expect(screen.getByTestId("rail-solution")).toHaveAttribute("title", "Billing");

      solutions.mockResolvedValue([]);
      await act(async () => vi.advanceTimersByTimeAsync(SOLUTIONS_POLL_MS));
      expect(screen.queryByTestId("rail-solution")).toBeNull();

      const calls = solutions.mock.calls.length;
      const visibility = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
      await act(async () => vi.advanceTimersByTimeAsync(SOLUTIONS_POLL_MS * 3));
      expect(solutions.mock.calls.length).toBe(calls);
      visibility.mockReturnValue("visible");
      await act(async () => {
        document.dispatchEvent(new Event("visibilitychange"));
      });
      expect(solutions.mock.calls.length).toBe(calls + 1);
      visibility.mockRestore();
    } finally {
      vi.useRealTimers();
    }
  });

  it("keeps the archive link with no active solutions (TS-53)", async () => {
    render(<NavRail active="solutions" />);
    expect(await screen.findByLabelText("Archived solutions")).toHaveAttribute(
      "aria-current",
      "page",
    );
    expect(screen.queryByTestId("rail-solution")).not.toBeInTheDocument();
  });

  // TS-39, TS-59: closing or reopening re-reads the rail, so the entry
  // leaves or returns at once.
  it("re-reads solutions when a workspace closes one", async () => {
    render(<NavRail active="inbox" />);
    await act(async () => {});
    const before = solutions.mock.calls.length;
    await act(async () => {
      window.dispatchEvent(new Event("sebenza:solutions-changed"));
    });
    expect(solutions.mock.calls.length).toBe(before + 1);
  });

  it("derives two-letter initials", () => {
    expect(initials("Billing invoices")).toBe("BI");
    expect(initials("portal")).toBe("PO");
    expect(initials("  ")).toBe("?");
  });

  it("offers no tracks destination — tracks is a view of a worktree", () => {
    render(<NavRail active="worktrees" projectBase="/demo" />);
    expect(screen.queryByLabelText("Tracks")).not.toBeInTheDocument();
  });
});

describe("NavRail inbox badge", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  // Nervous-system bug TS-08: the Inbox icon shows how many requests are
  // waiting on the operator, and hides the badge once none are.
  it("shows open requests and clears the badge when none remain", async () => {
    vi.useFakeTimers();
    summary
      .mockResolvedValueOnce({ openRequests: 3 })
      .mockResolvedValueOnce({ openRequests: 0 });

    render(<NavRail active="worktrees" />);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByTestId("inbox-badge")).toHaveTextContent("3");
    expect(screen.getByLabelText("3 open requests")).toBeInTheDocument();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(INBOX_SUMMARY_POLL_MS);
    });
    expect(screen.queryByTestId("inbox-badge")).toBeNull();
  });
});
