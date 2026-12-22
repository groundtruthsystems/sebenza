/**
 * One worktree's working surface — tabs, terminal, Tracks and Open Session —
 * bound to a project through its {@link ProjectClient}, so a solution
 * workspace can host worktrees from several projects (UC-03).
 *
 * It polls only its own worktree, keyed by (project, branch), pauses while
 * the page is hidden, and never reads the dashboard's selected branch.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import TabBar from "./TabBar";
import Terminal from "./Terminal";
import TracksBoard from "./TracksBoard";
import { getTheme } from "./themes";
import { useStore } from "../store";
import { errorMessage } from "./utils";
import type { ProjectClient } from "./projectClient";
import type { WorktreeInfo } from "./types";

/** How often the pane re-reads its worktree (agent state, tabs). */
export const PANE_POLL_MS = 5_000;

export interface WorktreePaneProps {
  client: ProjectClient;
  branch: string;
}

export default function WorktreePane({ client, branch }: WorktreePaneProps) {
  const theme = useStore((s) => s.theme);
  const terminalTheme = useMemo(() => getTheme(theme).terminal, [theme]);
  const [worktree, setWorktree] = useState<WorktreeInfo | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [view, setView] = useState<"terminal" | "tracks">("terminal");
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(0);
  const inFlight = useRef(false);

  const refresh = useCallback(async () => {
    // A slow project must not stack polls.
    if (inFlight.current) return;
    inFlight.current = true;
    try {
      const all = await client.fetchWorktrees();
      setWorktree(all.find((w) => w.branch === branch) ?? null);
      setError("");
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      inFlight.current = false;
      setLoaded(true);
    }
  }, [client, branch]);

  useEffect(() => {
    setWorktree(null);
    setLoaded(false);
    setView("terminal");
    void refresh();
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") void refresh();
    }, PANE_POLL_MS);
    return () => clearInterval(timer);
  }, [refresh]);

  async function run(what: string, action: () => Promise<void>): Promise<void> {
    if (busy) return;
    setBusy(true);
    try {
      await action();
      await refresh();
    } catch (err) {
      setError(`Failed to ${what}: ${errorMessage(err)}`);
    } finally {
      setBusy(false);
    }
  }

  if (!loaded) return <Centered>Loading worktree…</Centered>;
  if (!worktree) {
    return (
      <Centered>
        {error || `The worktree ${branch} is not in this project's list.`}
      </Centered>
    );
  }

  const canConnect = worktree.mux === "✓" && !worktree.creating;
  return (
    <div className="flex-1 min-h-0 flex flex-col" data-testid="worktree-pane">
      {error && (
        <div role="alert" className="px-3 py-1 text-xs text-danger border-b border-edge">
          {error}
        </div>
      )}
      {!worktree.creating && (
        <TabBar
          tabs={canConnect ? worktree.tabs : []}
          activeTabId={worktree.activeTabId}
          clientTabs={[{ id: "tracks", label: "Tracks" }]}
          activeClientTabId={view === "tracks" ? "tracks" : null}
          busy={busy}
          canAdd={canConnect}
          oncreate={() => void run("create tab", () => client.createTab(branch))}
          oncreateshell={() => void run("open shell", () => client.createShellTab(branch))}
          oncreateagent={(agent) =>
            void run("start session", () => client.createAgentTab(branch, agent))
          }
          onselect={(tabId) => {
            setView("terminal");
            if (worktree.activeTabId === tabId) return;
            void run("switch tab", () => client.selectTab(branch, tabId));
          }}
          ondelete={(tabId) => void run("delete tab", () => client.deleteTab(branch, tabId))}
          onselectclient={(id) => setView(id === "tracks" ? "tracks" : "terminal")}
        />
      )}
      {view === "tracks" && <TracksBoard key={branch} worktree={worktree} client={client} />}
      {canConnect ? (
        <div className={view === "tracks" ? "hidden" : "contents"}>
          <Terminal
            key={`${client.base}:${branch}:${revision}`}
            worktree={branch}
            base={client.base}
            terminalTheme={terminalTheme}
            agentTerminalStale={worktree.agentTerminalStale}
            onrefreshagentterminal={() => setRevision((r) => r + 1)}
          />
        </div>
      ) : view === "terminal" ? (
        <Centered>
          {worktree.creating ? (
            <span>Creating the worktree…</span>
          ) : (
            <button
              type="button"
              className="px-5 py-2 rounded-md bg-accent text-white text-sm font-medium cursor-pointer border-none hover:opacity-90 disabled:opacity-50"
              disabled={busy}
              onClick={() => void run("open worktree", () => client.openWorktree(branch))}
            >
              {busy ? "Opening…" : "Open Session"}
            </button>
          )}
        </Centered>
      ) : null}
    </div>
  );
}

function Centered({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex-1 flex items-center justify-center px-6 text-sm text-muted text-center">
      {children}
    </div>
  );
}
