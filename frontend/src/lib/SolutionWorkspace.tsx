/**
 * One accepted solution in one place (UC-02, UC-03): its Dashboard, its pages
 * (Coordinator, Design, Requests, Graph) and every worktree it produced, across
 * projects, each opening an embedded {@link WorktreePane}. The header closes
 * it as complete (UC-04) or, once archived, reopens it (UC-06).
 *
 * Routes: `/inbox/solutions/<id>?page=…&wt=<prefix>:<branch>`, and the
 * archive at `/inbox/solutions`.
 */

import { Suspense, lazy, useCallback, useEffect, useMemo, useState } from "react";
import Btn from "./Btn";
import NavRail from "./NavRail";
import DesignTab from "./DesignTab";
import CoordinatorTab from "./CoordinatorTab";
import GraphTab from "./GraphTab";
import InboxActivity from "./InboxActivity";
import WorktreePane from "./WorktreePane";
import SolutionCloseDialog from "./SolutionCloseDialog";
import OperatorSignInDialog from "./OperatorSignInDialog";
import { operatorToken } from "./operator";
import { ROUTE_EVENT } from "./fullscreenRoute";
import { createProjectClient } from "./projectClient";
import { fetchInboxDraft, fetchProjects } from "./api";
import {
  fetchSolutionWorkspace,
  fetchSolutions,
  reopenSolution,
  solutionApi,
  type SolutionSummary,
  type SolutionWorkspaceView,
  type WorkspaceEntry,
  type WorkspaceEntryState,
} from "./solutionApi";
import type { WorktreeRef } from "./inbox-collab";
import { errorMessage } from "./utils";
import { useInboxAgentJobs } from "./useInboxItem";
import type { InboxNote } from "./api";

/** Loaded on demand: it brings the canvas library. */
const SolutionDashboard = lazy(() => import("./SolutionDashboard"));

/** How often the workspace re-reads its entries while visible. */
export const WORKSPACE_POLL_MS = 5_000;

export type WorkspacePage = "dashboard" | "coordinator" | "design" | "requests" | "graph";

interface PageLink {
  id: WorkspacePage;
  label: string;
}

const MENU: { section: string; pages: PageLink[] }[] = [
  { section: "Overview", pages: [{ id: "dashboard", label: "Dashboard" }] },
  {
    section: "Pages",
    pages: [
      { id: "coordinator", label: "Coordinator" },
      { id: "design", label: "Design" },
      { id: "requests", label: "Requests" },
      { id: "graph", label: "Graph" },
    ],
  },
];
const PAGES = MENU.flatMap((m) => m.pages);

/** Where the browser is: a workspace (`id`) or the archive list. */
export function parseSolutionRoute(loc: { pathname: string; search: string }): {
  id: string | null;
  page: WorkspacePage;
  worktree: string | null;
} {
  const m = /^\/inbox\/solutions\/([^/]+)\/?$/.exec(loc.pathname);
  const q = new URLSearchParams(loc.search);
  const page = PAGES.some((p) => p.id === q.get("page"))
    ? (q.get("page") as WorkspacePage)
    : // Full-screen design links saved while Design was the default name no page.
      q.get("view") === "full" && !q.get("request")
      ? "design"
      : "dashboard";
  return { id: m ? decodeURIComponent(m[1]) : null, page, worktree: q.get("wt") };
}

export function workspaceHref(id: string, page?: WorkspacePage, worktree?: string): string {
  const q = new URLSearchParams();
  if (worktree) q.set("wt", worktree);
  else if (page && page !== "dashboard") q.set("page", page);
  const s = q.toString();
  return `/inbox/solutions/${encodeURIComponent(id)}${s ? `?${s}` : ""}`;
}

const entryKey = (e: WorkspaceEntry) => `${e.prefix ?? e.project}:${e.branch}`;

export default function SolutionsPage() {
  const [route, setRoute] = useState(() => parseSolutionRoute(window.location));
  useEffect(() => {
    const onPop = () => setRoute(parseSolutionRoute(window.location));
    window.addEventListener("popstate", onPop);
    // Full screen moves the URL in-app; leaving it must land back here.
    window.addEventListener(ROUTE_EVENT, onPop);
    return () => {
      window.removeEventListener("popstate", onPop);
      window.removeEventListener(ROUTE_EVENT, onPop);
    };
  }, []);
  const navigate = useCallback((href: string) => {
    window.history.pushState(null, "", href);
    setRoute(parseSolutionRoute(window.location));
  }, []);

  // As in the inbox: Worktrees points at the first registered project.
  const [projectBase, setProjectBase] = useState("");
  useEffect(() => {
    void fetchProjects()
      .then((list) => setProjectBase(list[0]?.prefix ? `/${list[0].prefix}` : ""))
      .catch(() => setProjectBase(""));
  }, []);

  return (
    <div className="h-dvh flex bg-surface text-primary">
      <NavRail
        active="solutions"
        projectBase={projectBase}
        activeSolutionId={route.id ?? undefined}
      />
      <main className="flex-1 min-w-0 flex flex-col overflow-hidden">
        {route.id ? (
          <SolutionWorkspace
            key={route.id}
            id={route.id}
            page={route.page}
            worktree={route.worktree}
            navigate={navigate}
          />
        ) : (
          <ArchivedSolutions />
        )}
      </main>
    </div>
  );
}

function SolutionWorkspace({
  id,
  page,
  worktree,
  navigate,
}: {
  id: string;
  page: WorkspacePage;
  worktree: string | null;
  navigate: (href: string) => void;
}) {
  const [view, setView] = useState<SolutionWorkspaceView | null>(null);
  const [error, setError] = useState("");
  const [closing, setClosing] = useState(false);
  const [reopening, setReopening] = useState(false);
  /** The operator action waiting on a sign-in, if any. */
  const [signIn, setSignIn] = useState<"close" | "reopen" | null>(null);

  const load = useCallback(async () => {
    try {
      setView(await fetchSolutionWorkspace(id));
      setError("");
    } catch (err) {
      setError(errorMessage(err));
    }
  }, [id]);

  useEffect(() => {
    void load();
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") void load();
    }, WORKSPACE_POLL_MS);
    return () => clearInterval(timer);
  }, [load]);

  const openWorktree = useCallback(
    (e: WorkspaceEntry) => navigate(workspaceHref(id, undefined, entryKey(e))),
    [id, navigate],
  );
  const openRequests = useCallback(() => navigate(workspaceHref(id, "requests")), [id, navigate]);

  if (!view) {
    return <Centered>{error || "Loading solution…"}</Centered>;
  }
  const closed = view.closure !== null;
  const selected = worktree ? view.entries.find((e) => entryKey(e) === worktree) ?? null : null;
  const byProject = groupByProject(view.entries);

  /** Close and reopen need the operator: with no session, sign in first, so
   *  nothing is sent (not even the closure check) until there is one. */
  async function asOperator(action: "close" | "reopen") {
    if (!(await operatorToken())) {
      setSignIn(action);
      return;
    }
    if (action === "close") setClosing(true);
    else await reopen();
  }

  async function reopen() {
    setReopening(true);
    try {
      await reopenSolution(id);
      await load();
      window.dispatchEvent(new Event("sebenza:solutions-changed"));
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setReopening(false);
    }
  }

  return (
    <>
      <header className="flex items-center gap-3 px-4 py-2 border-b border-edge bg-sidebar">
        <div className="min-w-0 flex-1">
          <h1 className="text-sm font-semibold truncate">{view.title || "Untitled solution"}</h1>
          <p className="text-[11px] text-muted truncate">
            {view.phase} · {view.projects.join(", ") || "no projects yet"}
          </p>
        </div>
        {closed ? (
          <>
            <span className="text-xs text-muted" data-testid="closed-badge">
              Closed {formatDate(view.closure!.at)}
            </span>
            <Btn type="button" disabled={reopening} onClick={() => void asOperator("reopen")}>
              {reopening ? "Reopening…" : "Reopen"}
            </Btn>
          </>
        ) : (
          <Btn type="button" variant="cta" onClick={() => void asOperator("close")}>
            Close as complete
          </Btn>
        )}
      </header>
      {closed && (
        <div role="note" className="px-4 py-1.5 text-xs border-b border-edge bg-surface text-muted">
          Archived and read-only: edits, agent work and terminals are unavailable until it is reopened.
          {view.closure!.note && <span className="block text-primary mt-0.5">“{view.closure!.note}”</span>}
        </div>
      )}
      {error && (
        <div role="alert" className="px-4 py-1 text-xs text-danger border-b border-edge">
          {error}
        </div>
      )}
      <div className="flex-1 min-h-0 flex">
        <aside className="w-56 shrink-0 border-r border-edge overflow-y-auto py-2" aria-label="Solution parts">
          {MENU.map((m) => (
            <div key={m.section}>
              <SectionLabel>{m.section}</SectionLabel>
              {m.pages.map((p) => (
                <SideLink
                  key={p.id}
                  active={!selected && page === p.id}
                  onClick={() => navigate(workspaceHref(id, p.id))}
                >
                  {p.label}
                </SideLink>
              ))}
            </div>
          ))}
          <SectionLabel>Worktrees</SectionLabel>
          {view.entries.length === 0 && (
            <p className="px-4 py-1 text-xs text-muted">No handovers yet.</p>
          )}
          {byProject.map(([project, entries]) => (
            <div key={project}>
              <p className="px-4 pt-1 text-[11px] text-muted">{project}</p>
              {entries.map((e) => (
                <SideLink
                  key={entryKey(e)}
                  active={selected !== null && entryKey(selected) === entryKey(e)}
                  onClick={() => navigate(workspaceHref(id, undefined, entryKey(e)))}
                >
                  <span className="truncate flex-1">{e.branch}</span>
                  <StateBadge state={e.state} agent={e.agentStatus} />
                </SideLink>
              ))}
            </div>
          ))}
        </aside>
        <section className="flex-1 min-w-0 flex flex-col overflow-hidden">
          {selected ? (
            <EntryView entry={selected} closed={closed} onOpenHandover={() => navigate(workspaceHref(id, "design"))} />
          ) : (
            <PageView
              id={id}
              title={view.title}
              page={page}
              entries={view.entries}
              closed={closed}
              onOpenWorktree={openWorktree}
              onOpenRequests={openRequests}
            />
          )}
        </section>
      </div>
      {signIn && (
        <OperatorSignInDialog
          onclose={() => setSignIn(null)}
          onsignedin={async () => {
            const action = signIn;
            setSignIn(null);
            if (action === "close") setClosing(true);
            else await reopen();
          }}
        />
      )}
      {closing && (
        <SolutionCloseDialog
          id={id}
          title={view.title}
          onCancel={() => setClosing(false)}
          onClosed={() => {
            setClosing(false);
            void load();
            window.dispatchEvent(new Event("sebenza:solutions-changed"));
          }}
        />
      )}
    </>
  );
}

function PageView({
  id,
  title,
  page,
  entries,
  closed,
  onOpenWorktree,
  onOpenRequests,
}: {
  id: string;
  title: string;
  page: WorkspacePage;
  entries: WorkspaceEntry[];
  closed: boolean;
  onOpenWorktree: (entry: WorkspaceEntry) => void;
  onOpenRequests: () => void;
}) {
  const worktrees = useMemo(
    () =>
      entries
        .filter((e) => e.state === "live" || e.state === "missing" || e.state === "unavailable")
        .map((e) => ({ project: e.project, branch: e.branch })),
    [entries],
  );
  switch (page) {
    case "dashboard":
      return (
        <Suspense fallback={<Centered>Loading…</Centered>}>
          <SolutionDashboard
            key={id}
            id={id}
            title={title}
            entries={entries}
            closed={closed}
            onOpenWorktree={onOpenWorktree}
            onOpenRequests={onOpenRequests}
          />
        </Suspense>
      );
    case "design":
      return (
        <div className="flex-1 overflow-y-auto">
          <DesignTab key={id} draftId={id} readOnly={closed} />
        </div>
      );
    case "coordinator":
      return <CoordinatorPage id={id} closed={closed} />;
    case "requests":
      return <RequestsPage key={id} id={id} worktrees={worktrees} closed={closed} />;
    case "graph":
      return (
        <div className="flex-1 overflow-y-auto">
          <GraphTab draftId={id} />
        </div>
      );
  }
}

const ignore = () => {};

/** Requests as an inbox: the list, and the selected request beside it. */
function RequestsPage({
  id,
  worktrees,
  closed,
}: {
  id: string;
  worktrees: WorktreeRef[];
  closed: boolean;
}) {
  // A closed solution runs no agent work, so there is nothing to stream.
  const { lastJob, streamDown } = useInboxAgentJobs(closed ? null : id, ignore);
  return (
    <>
      {streamDown && !closed && (
        <p role="status" className="m-0 px-4 py-1 text-xs text-muted border-b border-edge">
          Live updates stopped. Reload the page to see new activity.
        </p>
      )}
      <InboxActivity
        split
        draftId={id}
        worktrees={worktrees}
        lastJob={lastJob}
        onchanged={ignore}
        readOnly={closed}
      />
    </>
  );
}

/** The coordinator page needs the item's notes, which the workspace view omits. */
function CoordinatorPage({ id, closed }: { id: string; closed: boolean }) {
  const [notes, setNotes] = useState<{ notes: InboxNote[]; listHash: string } | null>(null);
  const [coordinatorNotes, setCoordinatorNotes] = useState<Record<string, string>>({});
  const [error, setError] = useState("");
  const reload = useCallback(async () => {
    try {
      const d = (await fetchInboxDraft(id)) as { notes?: InboxNote[]; listHash?: string };
      setNotes({ notes: d.notes ?? [], listHash: d.listHash ?? "" });
      const v = await solutionApi.view(id);
      setCoordinatorNotes(v.state.coordinatorNotes ?? {});
    } catch (err) {
      setError(errorMessage(err));
    }
  }, [id]);
  useEffect(() => {
    void reload();
  }, [reload]);
  if (!notes) return <Centered>{error || "Loading…"}</Centered>;
  return (
    <CoordinatorTab
      key={id}
      draftId={id}
      notes={notes.notes}
      listHash={notes.listHash}
      coordinatorNotes={coordinatorNotes}
      onNotesChanged={(n, h) => setNotes({ notes: n, listHash: h })}
      onStale={() => void reload()}
      readOnly={closed}
    />
  );
}

const STATE_TEXT: Record<WorkspaceEntryState, string> = {
  live: "",
  creating: "The worktree is being created…",
  failed: "Creating the worktree failed. Fix the cause, then approve the handover again to retry.",
  missing: "The worktree is gone from its project (removed, or its origin names another item).",
  unavailable: "The project is unregistered or still loading; this worktree cannot be shown yet.",
  pending: "No worktree yet: the handover is waiting for review.",
};

function EntryView({
  entry,
  closed,
  onOpenHandover,
}: {
  entry: WorkspaceEntry;
  closed: boolean;
  onOpenHandover: () => void;
}) {
  if (entry.state === "live" && entry.prefix && !closed) {
    return (
      <WorktreePane
        key={entryKey(entry)}
        client={createProjectClient(`/${entry.prefix}`)}
        branch={entry.branch}
      />
    );
  }
  return (
    <Centered>
      <div className="flex flex-col items-center gap-2 max-w-md" data-testid="entry-placeholder">
        <p className="text-primary font-medium">
          {entry.projectName} · {entry.branch}
        </p>
        <p>
          {entry.state === "live"
            ? "Terminals are closed while the solution is archived."
            : STATE_TEXT[entry.state]}
        </p>
        {entry.error && <p className="text-danger text-xs">{entry.error}</p>}
        {entry.state === "pending" && (
          <Btn type="button" onClick={onOpenHandover}>
            Review handover
          </Btn>
        )}
      </div>
    </Centered>
  );
}

function StateBadge({ state, agent }: { state: WorkspaceEntryState; agent: string | null }) {
  // "closed" from the agent means no session is open, not that the solution
  // is closed; on this page that would read as the latter.
  const label = state === "live" && agent && agent !== "closed" ? agent : state;
  return (
    <span
      className={`ws-state ws-state-${state}`}
      data-state={state}
      title={agent ? `Agent: ${agent}` : undefined}
    >
      {label.replace("_", " ")}
    </span>
  );
}

/** The archive (UC-05): closed solutions, newest first, opening read-only. */
function ArchivedSolutions() {
  const [list, setList] = useState<SolutionSummary[] | null>(null);
  const [error, setError] = useState("");
  useEffect(() => {
    fetchSolutions("closed")
      .then(setList)
      .catch((err: unknown) => setError(errorMessage(err)));
  }, []);
  return (
    <div className="flex-1 overflow-y-auto">
      <header className="px-4 py-3 border-b border-edge bg-sidebar">
        <h1 className="text-sm font-semibold">Archived solutions</h1>
        <p className="text-[11px] text-muted">Closed as complete. Open one to read it or reopen it.</p>
      </header>
      {error && <p role="alert" className="px-4 py-2 text-xs text-danger">{error}</p>}
      {list && list.length === 0 && <p className="px-4 py-3 text-sm text-muted">No archived solutions.</p>}
      <ul>
        {list?.map((s) => (
          <li key={s.id} className="border-b border-edge">
            <a href={workspaceHref(s.id)} className="block px-4 py-2 hover:bg-hover">
              <span className="text-sm">{s.title || "Untitled solution"}</span>
              <span className="block text-[11px] text-muted">
                Closed {s.closedAt ? formatDate(s.closedAt) : ""} · {s.projects.join(", ")}
              </span>
            </a>
          </li>
        ))}
      </ul>
    </div>
  );
}

function groupByProject(entries: WorkspaceEntry[]): [string, WorkspaceEntry[]][] {
  const groups = new Map<string, WorkspaceEntry[]>();
  for (const e of entries) groups.set(e.projectName, [...(groups.get(e.projectName) ?? []), e]);
  return [...groups.entries()];
}

function formatDate(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleDateString();
}

function SectionLabel({ children }: { children: React.ReactNode }) {
  return <p className="px-4 pt-3 pb-1 text-[10px] uppercase tracking-wide text-muted">{children}</p>;
}

function SideLink({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-current={active ? "page" : undefined}
      className={`w-full flex items-center gap-2 px-4 py-1 text-left text-sm cursor-pointer border-none bg-transparent ${
        active ? "bg-hover text-primary" : "text-muted hover:bg-hover"
      }`}
    >
      {children}
    </button>
  );
}

function Centered({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex-1 flex items-center justify-center px-6 text-sm text-muted text-center">
      {children}
    </div>
  );
}
