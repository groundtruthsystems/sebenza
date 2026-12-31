import "./TabBar.css";
import { Fragment, useEffect, useRef, useState } from "react";
import type { AgentSummary, WorktreeTab } from "./types";

/** A tab the browser renders itself (Tracks, Chat): no tmux pane behind it. */
export interface ClientTab {
  id: string;
  label: string;
}

/** The fixed tabs every worktree keeps; they cannot be closed. */
export function isFixedTab(tab: WorktreeTab): boolean {
  return tab.kind === "root" || tab.kind === "reviewer" || tab.tabId === "terminal";
}

export default function TabBar({
  tabs,
  activeTabId,
  clientTabs = [],
  activeClientTabId = null,
  agents = [],
  busy = false,
  canFork = false,
  forkLabel = "Fork",
  canAdd = true,
  oncreate,
  oncreateshell,
  oncreateagent,
  onselect,
  ondelete,
  onselectclient,
  onsetreviewer,
}: {
  tabs: WorktreeTab[];
  activeTabId: string | null;
  /** Browser-rendered tabs shown before the worktree's own (Tracks first). */
  clientTabs?: ClientTab[];
  /** The client tab on show; while set, no worktree tab is highlighted. */
  activeClientTabId?: string | null;
  /** Configured agents, built-in and custom, offered under "New session". */
  agents?: AgentSummary[];
  busy?: boolean;
  canFork?: boolean;
  /** Says whose conversation is forked where that is not always the root's. */
  forkLabel?: string;
  /** Whether the "+" menu is offered (only for an open worktree). */
  canAdd?: boolean;
  oncreate: () => void;
  oncreateshell: () => void;
  oncreateagent: (agentId: string) => void;
  onselect: (tabId: string) => void;
  ondelete: (tabId: string) => void;
  onselectclient?: (id: string) => void;
  /** Set or change the reviewer/test agent. Absent where none can run (the
   *  main checkout). */
  onsetreviewer?: () => void;
}) {
  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const [sessionMenuOpen, setSessionMenuOpen] = useState(false);
  const addButtonRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!addMenuOpen) return;
    function handleClickOutside(e: MouseEvent): void {
      if (e.target instanceof Element && !e.target.closest(".tab-add-container")) {
        setAddMenuOpen(false);
      }
    }
    window.addEventListener("click", handleClickOutside);
    return () => window.removeEventListener("click", handleClickOutside);
  }, [addMenuOpen]);

  // Collapsing the outer menu must not leave the nested list expanded for the
  // next open.
  useEffect(() => {
    if (!addMenuOpen) setSessionMenuOpen(false);
  }, [addMenuOpen]);

  function closeMenu(): void {
    setAddMenuOpen(false);
    setSessionMenuOpen(false);
  }

  function chooseFork(): void {
    closeMenu();
    oncreate();
  }

  function chooseTerminal(): void {
    closeMenu();
    oncreateshell();
  }

  function chooseAgent(agentId: string): void {
    closeMenu();
    oncreateagent(agentId);
  }

  function handleMenuKeyDown(e: React.KeyboardEvent): void {
    if (e.key !== "Escape") return;
    e.stopPropagation();
    // Escape backs out one level at a time, then returns focus to the "+".
    if (sessionMenuOpen) {
      setSessionMenuOpen(false);
      return;
    }
    setAddMenuOpen(false);
    addButtonRef.current?.focus();
  }

  const hasReviewer = tabs.some((tab) => tab.kind === "reviewer");

  function chooseReviewer(): void {
    closeMenu();
    onsetreviewer?.();
  }

  const menuItemClass =
    "w-full px-3 py-2 text-left text-sm text-primary bg-transparent border-none cursor-pointer hover:bg-hover disabled:opacity-50 disabled:cursor-not-allowed";

  return (
    <nav className="flex items-stretch bg-topbar border-b border-edge tab-bar">
      {/* Tabs scroll within their own area so the "+" stays pinned + visible. */}
      <div className="flex items-stretch overflow-x-auto min-w-0 flex-1">
        {clientTabs.map((tab) => {
          const active = activeClientTabId === tab.id;
          return (
            <div
              key={`client-${tab.id}`}
              className={`flex items-center border-r border-edge ${active ? "tab-active" : ""}`}
            >
              <button
                type="button"
                aria-pressed={active}
                className={`px-3 py-2 text-sm font-medium whitespace-nowrap cursor-pointer border-none bg-transparent ${active ? "text-accent" : "text-muted hover:text-accent"}`}
                onClick={() => onselectclient?.(tab.id)}
              >
                {tab.label}
              </button>
            </div>
          );
        })}
        {tabs.map((tab, index) => {
          const active = activeClientTabId === null && activeTabId === tab.tabId;
          return (
            <Fragment key={tab.tabId}>
              <div className={`flex items-center border-r border-edge ${active ? "tab-active" : ""}`}>
                <button
                  type="button"
                  className={`px-3 py-2 text-sm font-medium whitespace-nowrap cursor-pointer border-none bg-transparent ${active ? "text-accent" : "text-muted hover:text-accent"}`}
                  onClick={() => onselect(tab.tabId)}
                >
                  {tab.label}
                </button>
                {/* The fixed tabs (Work, Reviewer, Terminal) stay; the rest close. */}
                {!isFixedTab(tab) && (
                  <button
                    type="button"
                    aria-label={`Close ${tab.label}`}
                    className="mr-1.5 flex items-center justify-center w-5 h-5 rounded text-muted cursor-pointer border-none bg-transparent hover:text-danger hover:bg-hover disabled:opacity-50 disabled:cursor-not-allowed"
                    disabled={busy}
                    onClick={() => ondelete(tab.tabId)}
                  >
                    ×
                  </button>
                )}
              </div>
              {/* No reviewer yet: offer to set one where its tab belongs. */}
              {index === 0 && tab.kind === "root" && !hasReviewer && onsetreviewer && (
                <div className="flex items-center border-r border-edge">
                  <button
                    type="button"
                    className="px-3 py-2 text-sm italic whitespace-nowrap cursor-pointer border-none bg-transparent text-muted hover:text-accent disabled:opacity-50"
                    disabled={busy}
                    title="Choose the reviewer/test agent that works with this worktree's agent"
                    onClick={onsetreviewer}
                  >
                    Reviewer (set…)
                  </button>
                </div>
              )}
            </Fragment>
          );
        })}
      </div>
      {canAdd && (
      <div
        className="tab-add-container relative flex items-center shrink-0 border-l border-edge"
        onKeyDown={handleMenuKeyDown}
      >
        <button
          ref={addButtonRef}
          type="button"
          aria-label="New tab"
          aria-expanded={addMenuOpen}
          title="New tab"
          className="px-3 py-2 text-sm text-muted cursor-pointer border-none bg-transparent hover:text-accent disabled:opacity-50 disabled:cursor-not-allowed"
          disabled={busy}
          onClick={() => setAddMenuOpen((open) => !open)}
        >
          +
        </button>
        {addMenuOpen && (
          <div className="absolute right-0 top-full z-20 min-w-[170px] bg-sidebar border border-edge rounded-md shadow-lg overflow-hidden">
            {/* Forking continues an earlier conversation, so it needs an agent
                whose sessions can be forked. */}
            {canFork && (
              <button type="button" className={menuItemClass} disabled={busy} onClick={chooseFork}>
                {forkLabel}
              </button>
            )}
            <button type="button" className={menuItemClass} disabled={busy} onClick={chooseTerminal}>
              Terminal
            </button>
            {onsetreviewer && hasReviewer && (
              <button type="button" className={menuItemClass} disabled={busy} onClick={chooseReviewer}>
                Change reviewer…
              </button>
            )}
            {agents.length > 0 && (
              <>
                <div className="h-px bg-edge" role="separator" />
                <button
                  type="button"
                  className={`${menuItemClass} flex items-center justify-between gap-2`}
                  aria-expanded={sessionMenuOpen}
                  disabled={busy}
                  onClick={() => setSessionMenuOpen((open) => !open)}
                >
                  <span>New session</span>
                  <span aria-hidden="true" className="text-muted text-xs">
                    {sessionMenuOpen ? "▾" : "▸"}
                  </span>
                </button>
                {sessionMenuOpen && (
                  <ul className="list-none m-0 p-0 max-h-64 overflow-y-auto border-t border-edge">
                    {agents.map((agent) => (
                      <li key={agent.id}>
                        <button
                          type="button"
                          className={`${menuItemClass} pl-6`}
                          disabled={busy}
                          onClick={() => chooseAgent(agent.id)}
                        >
                          {agent.label}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </>
            )}
          </div>
        )}
      </div>
      )}
    </nav>
  );
}
