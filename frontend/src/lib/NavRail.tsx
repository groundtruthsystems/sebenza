/**
 * The icon-only vertical rail down the left edge.
 *
 * The inbox leads: it is where work starts, before a worktree exists. Below it
 * sits the project's worktrees, and the registry sits at the foot as the
 * cross-project view.
 *
 * Tracks is deliberately absent — it is a view *of* a worktree, reached from
 * the top bar's toggle, not a top-level destination.
 */

import { useEffect, useState } from "react";
import { fetchInboxSummary } from "./api";
import { fetchSolutions, type SolutionSummary } from "./solutionApi";

export type NavDestination = "inbox" | "worktrees" | "registry" | "solutions" | "diagrams";

/** How often the rail re-reads the active solutions. */
export const SOLUTIONS_POLL_MS = 15_000;

/** Accepted, open solutions, polled while the rail is mounted and re-read at
 *  once when a workspace closes or reopens one. A failed read keeps the last
 *  list. */
function useActiveSolutions(): SolutionSummary[] {
  const [list, setList] = useState<SolutionSummary[]>([]);
  useEffect(() => {
    let alive = true;
    const read = async () => {
      try {
        const next = await fetchSolutions("active");
        if (alive) setList(next);
      } catch {
        // Keep the last known list; the next tick retries.
      }
    };
    void read();
    // A hidden or backgrounded tab sends nothing; it catches up on return.
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") void read();
    }, SOLUTIONS_POLL_MS);
    const onChange = () => void read();
    const onVisible = () => {
      if (document.visibilityState === "visible") void read();
    };
    window.addEventListener("sebenza:solutions-changed", onChange);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      alive = false;
      clearInterval(timer);
      window.removeEventListener("sebenza:solutions-changed", onChange);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, []);
  return list;
}

/** Two letters for a solution's rail icon. */
export function initials(title: string): string {
  const words = title.trim().split(/\s+/).filter(Boolean);
  if (words.length === 0) return "?";
  const letters = words.length === 1 ? words[0].slice(0, 2) : words[0][0] + words[1][0];
  return letters.toUpperCase();
}

/** How often the Inbox badge re-reads the open-request count. */
export const INBOX_SUMMARY_POLL_MS = 15_000;

/** Requests worktree agents are waiting on the operator for, polled while the
 *  rail is mounted. A failed read keeps the last count rather than flashing
 *  the badge away. */
function useOpenRequestCount(): number {
  const [count, setCount] = useState(0);
  useEffect(() => {
    let alive = true;
    const read = async () => {
      try {
        const res = await fetchInboxSummary();
        if (alive) setCount(res.openRequests);
      } catch {
        // Keep the last known count; the next tick retries.
      }
    };
    void read();
    const timer = setInterval(() => void read(), INBOX_SUMMARY_POLL_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);
  return count;
}

interface NavRailProps {
  active: NavDestination;
  /** Where the project-scoped destinations live, e.g. `/my-app`. Empty when
   *  no project is open, which hides them rather than linking nowhere. */
  projectBase?: string;
  /** Return to the terminal view in place. Provided only by the project
   *  dashboard, which owns that state; elsewhere the rail navigates instead. */
  onSelectView?: (view: "terminal") => void;
  /** The solution whose workspace is open, highlighted in the group. */
  activeSolutionId?: string;
}

function Icon({ name }: { name: NavDestination }) {
  const common = {
    width: 20,
    height: 20,
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    strokeWidth: 1.7,
    strokeLinecap: "round" as const,
    strokeLinejoin: "round" as const,
    "aria-hidden": true,
  };
  switch (name) {
    case "inbox":
      return (
        <svg {...common}>
          <path d="M3 13h4l1.5 3h7L17 13h4" />
          <path d="M4.5 5.5 3 13v5a1 1 0 0 0 1 1h16a1 1 0 0 0 1-1v-5l-1.5-7.5A1 1 0 0 0 18.5 5h-13a1 1 0 0 0-1 .5z" />
        </svg>
      );
    case "worktrees":
      return (
        <svg {...common}>
          <rect x="3" y="4" width="18" height="16" rx="2" />
          <path d="M7 9h4M7 13h7" />
        </svg>
      );
    case "solutions":
      return (
        <svg {...common}>
          <path d="M4 7h16M4 12h10M4 17h7" />
          <path d="m15 16 2 2 4-4" />
        </svg>
      );
    case "diagrams":
      return (
        <svg {...common}>
          <rect x="3" y="4" width="7" height="5" rx="1" />
          <rect x="14" y="4" width="7" height="5" rx="1" />
          <rect x="8.5" y="15" width="7" height="5" rx="1" />
          <path d="M6.5 9v3h11V9M12 12v3" />
        </svg>
      );
    case "registry":
      return (
        <svg {...common}>
          <circle cx="12" cy="12" r="9" />
          <path d="M3 12h18M12 3c2.5 2.7 2.5 15.3 0 18M12 3c-2.5 2.7-2.5 15.3 0 18" />
        </svg>
      );
  }
}

const LABELS: Record<NavDestination, string> = {
  inbox: "Inbox",
  worktrees: "Worktrees",
  registry: "Registry",
  solutions: "Archived solutions",
  diagrams: "Diagrams",
};

export default function NavRail({
  active,
  projectBase = "",
  onSelectView,
  activeSolutionId,
}: NavRailProps) {
  const openRequests = useOpenRequestCount();
  const solutions = useActiveSolutions();
  const cls = (dest: NavDestination) =>
    [
      "nav-rail-btn",
      active === dest ? "nav-rail-active" : "",
    ]
      .filter(Boolean)
      .join(" ");

  // In the dashboard this returns to the terminal view; from another page it
  // has to navigate into the project first.
  const worktreesItem = () => {
    if (onSelectView) {
      return (
        <button
          type="button"
          className={cls("worktrees")}
          title={LABELS.worktrees}
          aria-label={LABELS.worktrees}
          aria-current={active === "worktrees" ? "page" : undefined}
          onClick={() => onSelectView("terminal")}
        >
          <Icon name="worktrees" />
        </button>
      );
    }
    if (!projectBase) return null;
    return (
      <a
        href={`${projectBase}/`}
        className={cls("worktrees")}
        title={LABELS.worktrees}
        aria-label={LABELS.worktrees}
      >
        <Icon name="worktrees" />
      </a>
    );
  };

  return (
    <nav className="nav-rail" aria-label="Sections">
      <a
        href="/inbox/diagrams"
        className={cls("diagrams")}
        title={LABELS.diagrams}
        aria-label={LABELS.diagrams}
        aria-current={active === "diagrams" ? "page" : undefined}
      >
        <Icon name="diagrams" />
      </a>
      <a
        href="/inbox"
        className={cls("inbox")}
        title={LABELS.inbox}
        aria-label={LABELS.inbox}
        aria-current={active === "inbox" ? "page" : undefined}
      >
        <Icon name="inbox" />
        {openRequests > 0 && (
          <span
            className="nav-rail-badge"
            data-testid="inbox-badge"
            role="status"
            aria-label={`${openRequests} open request${openRequests === 1 ? "" : "s"}`}
          >
            {openRequests > 99 ? "99+" : openRequests}
          </span>
        )}
      </a>
      {worktreesItem()}
      <div className="nav-rail-group" role="group" aria-label="Solutions">
        {solutions.map((s) => (
          <a
            key={s.id}
            href={`/inbox/solutions/${encodeURIComponent(s.id)}`}
            className={[
              "nav-rail-btn nav-rail-solution",
              activeSolutionId === s.id ? "nav-rail-active" : "",
            ]
              .filter(Boolean)
              .join(" ")}
            title={s.title || "Untitled solution"}
            aria-label={`Solution: ${s.title || "Untitled solution"}`}
            aria-current={activeSolutionId === s.id ? "page" : undefined}
            data-testid="rail-solution"
          >
            <span aria-hidden="true">{initials(s.title || "?")}</span>
            {s.openRequests > 0 && (
              <span
                className="nav-rail-badge"
                role="status"
                aria-label={`${s.openRequests} open request${s.openRequests === 1 ? "" : "s"}`}
              >
                {s.openRequests > 99 ? "99+" : s.openRequests}
              </span>
            )}
          </a>
        ))}
        <a
          href="/inbox/solutions"
          className={
            active === "solutions" && !activeSolutionId
              ? "nav-rail-btn nav-rail-active"
              : "nav-rail-btn"
          }
          title={LABELS.solutions}
          aria-label={LABELS.solutions}
          aria-current={active === "solutions" && !activeSolutionId ? "page" : undefined}
        >
          <Icon name="solutions" />
        </a>
      </div>
      <div className="nav-rail-spacer" />
      <a
        href="/registry"
        className={cls("registry")}
        title={LABELS.registry}
        aria-label={LABELS.registry}
        aria-current={active === "registry" ? "page" : undefined}
      >
        <Icon name="registry" />
      </a>
    </nav>
  );
}
