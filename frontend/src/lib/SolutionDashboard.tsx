/**
 * The solution at a glance: the solution in the centre, one floating panel per
 * worktree around it, and a connection to each. It only reads. A panel opens
 * its worktree, a connection opens the handover beside the picture, and the
 * count opens Requests.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  BaseEdge,
  Controls,
  EdgeLabelRenderer,
  Handle,
  Position,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  useStore,
  type Edge,
  type EdgeProps,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import Btn from "./Btn";
import { fetchInboxGraph, fetchInboxRequests } from "./api";
import { renderDraftMarkdown } from "./inboxMarkdown";
import { solutionApi, type WorkspaceEntry } from "./solutionApi";
import { awaitsOperator, panelStatus, waitingText, type PanelStatus, type Progress } from "./solutionStatus";
import { errorMessage } from "./utils";

/** How often requests and task progress are re-read while visible. */
export const DASHBOARD_POLL_MS = 5_000;

const PANEL = { w: 230, h: 116 };
const HUB = { w: 250, h: 130 };

/** Identifies a worktree across the workspace, the graph and its requests.
 *  Used in DOM attributes too; a branch name cannot hold a space. */
const keyOf = (project: string, branch: string) => `${project} ${branch}`;

interface Live {
  /** Requests waiting on the operator, in all and per worktree. */
  waiting: number;
  waitingBy: Map<string, number>;
  /** Planned tasks per worktree; one that could not be read is absent. */
  progress: Map<string, Progress>;
  stale: boolean;
}

/** Requests and progress for the item. A failed read keeps the last values
 *  and says so, rather than showing a guess as current. */
function useLive(id: string, closed: boolean): Live {
  const [live, setLive] = useState<Live>({
    waiting: 0,
    waitingBy: new Map(),
    progress: new Map(),
    stale: false,
  });
  useEffect(() => {
    // A closed solution is all gray and waits on nobody.
    if (closed) return;
    let alive = true;
    let busy = false;
    let etag: string | undefined;
    const read = async () => {
      if (busy) return;
      busy = true;
      const [reqs, graph] = await Promise.allSettled([fetchInboxRequests(id), fetchInboxGraph(id, etag)]);
      busy = false;
      if (!alive) return;
      setLive((prev) => {
        const next = { ...prev, stale: reqs.status === "rejected" || graph.status === "rejected" };
        if (reqs.status === "fulfilled") {
          const open = reqs.value.requests.filter((r) => awaitsOperator(r.status));
          next.waiting = open.length;
          next.waitingBy = new Map();
          for (const { worktree: w } of open) {
            if (!w) continue;
            const k = keyOf(w.project, w.branch);
            next.waitingBy.set(k, (next.waitingBy.get(k) ?? 0) + 1);
          }
        }
        if (graph.status === "fulfilled" && graph.value.kind === "graph") {
          next.progress = new Map(
            graph.value.graph.worktrees
              .filter((w) => w.state === "ok" || w.state === "no_workspace")
              .map((w) => [keyOf(w.projectPath, w.branch), w.progress]),
          );
        }
        return next;
      });
      if (graph.status === "fulfilled" && graph.value.kind === "graph") etag = graph.value.graph.etag;
    };
    const tick = () => {
      if (document.visibilityState === "visible") void read();
    };
    void read();
    const timer = setInterval(tick, DASHBOARD_POLL_MS);
    document.addEventListener("visibilitychange", tick);
    return () => {
      alive = false;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [id, closed]);
  return live;
}

type HubNode = Node<{ title: string; waiting: number; closed: boolean; onOpenRequests: () => void }, "hub">;
type PanelNode = Node<
  { entry: WorkspaceEntry; status: PanelStatus; progress: Progress | null; tilt: number; onOpen: () => void },
  "panel"
>;
type HandoverEdge = Edge<
  { from: XY; to: XY; label: string; tone: string; selected: boolean; onOpen: (opener: HTMLElement) => void },
  "handover"
>;
interface XY {
  x: number;
  y: number;
}

function Hub({ data }: NodeProps<HubNode>) {
  return (
    <div className="dash-hub" style={{ width: HUB.w, height: HUB.h }}>
      <Handle type="source" position={Position.Bottom} className="dash-handle" isConnectable={false} />
      <p className="m-0 text-[10px] uppercase tracking-wide text-muted">Solution</p>
      <h2 className="m-0 text-sm font-semibold dash-clamp">{data.title}</h2>
      {data.closed ? (
        <span className="text-xs text-muted">Closed</span>
      ) : (
        <button
          type="button"
          className="dash-count nopan"
          data-waiting={data.waiting > 0}
          aria-label={waitingText(data.waiting)}
          onClick={data.onOpenRequests}
        >
          <strong>{data.waiting}</strong> waiting on you
        </button>
      )}
    </div>
  );
}

function Panel({ data }: NodeProps<PanelNode>) {
  const { entry: e, status, progress } = data;
  return (
    <>
      <Handle type="target" position={Position.Top} className="dash-handle" isConnectable={false} />
      <button
        type="button"
        className="dash-panel nopan"
        data-tone={status.tone}
        style={{ width: PANEL.w, height: PANEL.h, ["--dash-tilt" as string]: `${data.tilt}deg` }}
        aria-label={`Open ${e.projectName} ${e.branch}: ${status.label}`}
        title={e.error ?? e.branch}
        onClick={data.onOpen}
      >
        <span className="font-semibold text-sm truncate">{e.projectName}</span>
        <span className="text-[11px] text-muted truncate">{e.branch}</span>
        <span className="dash-state">{status.label}</span>
        {progress && progress.total > 0 && (
          <span className="flex items-center gap-2 text-[11px] text-muted">
            <span className="dash-bar" aria-hidden="true">
              <span style={{ width: `${Math.round((100 * progress.done) / progress.total)}%` }} />
            </span>
            {progress.done}/{progress.total} tasks
          </span>
        )}
      </button>
    </>
  );
}

/** Drawn centre to centre, behind the panels, with the way in at its middle. */
function Connection({ id, data }: EdgeProps<HandoverEdge>) {
  if (!data) return null;
  const { from, to } = data;
  return (
    <>
      <BaseEdge
        id={id}
        path={`M ${from.x} ${from.y} L ${to.x} ${to.y}`}
        interactionWidth={24}
        className={`dash-edge dash-edge-${data.tone}`}
      />
      <EdgeLabelRenderer>
        <button
          type="button"
          className="dash-edge-label nodrag nopan"
          data-edge={id}
          aria-label={data.label}
          aria-expanded={data.selected}
          style={{
            transform: `translate(-50%, -50%) translate(${(from.x + to.x) / 2}px, ${(from.y + to.y) / 2}px)`,
          }}
          onClick={(ev) => data.onOpen(ev.currentTarget)}
        >
          Handover
        </button>
      </EdgeLabelRenderer>
    </>
  );
}

const NODE_TYPES = { hub: Hub, panel: Panel };
const EDGE_TYPES = { handover: Connection };

const FIT = { padding: 0.15, maxZoom: 1.1 };

/** Keeps every worktree in view when the space changes, as it does when a
 *  handover opens beside the picture. */
function RefitOnResize() {
  const { fitView } = useReactFlow();
  const width = useStore((s) => s.width);
  const height = useStore((s) => s.height);
  useEffect(() => {
    if (width > 0 && height > 0) void fitView(FIT);
  }, [fitView, width, height]);
  return null;
}

/** Panel centres on an ellipse around the origin, starting at the top and
 *  growing with their number so neighbours never overlap. */
function ring(n: number): XY[] {
  const rx = Math.max(400, (n * (PANEL.w + 50)) / 5);
  const ry = Math.max(230, (n * (PANEL.h + 60)) / 4);
  return Array.from({ length: n }, (_, i) => {
    // Two worktrees read best side by side.
    const a = (2 * Math.PI * i) / n - (n === 2 ? Math.PI : Math.PI / 2);
    return { x: Math.round(rx * Math.cos(a)), y: Math.round(ry * Math.sin(a)) };
  });
}

export default function SolutionDashboard({
  id,
  title,
  entries,
  closed,
  onOpenWorktree,
  onOpenRequests,
}: {
  id: string;
  title: string;
  entries: WorkspaceEntry[];
  closed: boolean;
  onOpenWorktree: (entry: WorkspaceEntry) => void;
  onOpenRequests: () => void;
}) {
  const live = useLive(id, closed);
  const [handover, setHandover] = useState<string | null>(null);
  const opener = useRef<HTMLElement | null>(null);

  const open = useCallback((key: string, from: HTMLElement | null) => {
    opener.current = from;
    setHandover(key);
  }, []);
  const close = useCallback(() => setHandover(null), []);
  // After the panel is gone, so its removal cannot take the focus along.
  useEffect(() => {
    if (handover !== null) return;
    opener.current?.focus();
    opener.current = null;
  }, [handover]);

  const { nodes, edges } = useMemo(() => {
    const at = ring(entries.length);
    const fixed = {
      draggable: false,
      selectable: false,
      focusable: false,
      connectable: false,
      // React Flow makes such a node ignore the pointer; its buttons must not.
      style: { pointerEvents: "all" as const },
    };
    const nodes: (HubNode | PanelNode)[] = [
      {
        id: "hub",
        type: "hub",
        position: { x: -HUB.w / 2, y: -HUB.h / 2 },
        width: HUB.w,
        height: HUB.h,
        // Fixed sizes; React Flow refits only nodes it knows the size of.
        measured: { width: HUB.w, height: HUB.h },
        handles: [{ type: "source", position: Position.Bottom, x: HUB.w / 2, y: HUB.h }],
        data: { title: title || "Untitled solution", waiting: live.waiting, closed, onOpenRequests },
        ...fixed,
      },
    ];
    const edges: HandoverEdge[] = [];
    entries.forEach((e, i) => {
      const key = keyOf(e.project, e.branch);
      const progress = live.progress.get(key) ?? null;
      const status = panelStatus({ entry: e, closed, waiting: live.waitingBy.get(key) ?? 0, progress });
      nodes.push({
        id: key,
        type: "panel",
        position: { x: at[i].x - PANEL.w / 2, y: at[i].y - PANEL.h / 2 },
        width: PANEL.w,
        height: PANEL.h,
        measured: { width: PANEL.w, height: PANEL.h },
        handles: [{ type: "target", position: Position.Top, x: PANEL.w / 2, y: 0 }],
        data: {
          entry: e,
          status,
          progress,
          // Panels turn slightly towards the solution.
          tilt: Math.abs(at[i].x) < 40 ? 0 : at[i].x < 0 ? 10 : -10,
          onOpen: () => onOpenWorktree(e),
        },
        ...fixed,
      });
      edges.push({
        id: `edge-${key}`,
        type: "handover",
        source: "hub",
        target: key,
        focusable: false,
        data: {
          from: { x: 0, y: 0 },
          to: at[i],
          label: `Handover for ${e.projectName} ${e.branch}`,
          tone: status.tone,
          selected: handover === key,
          onOpen: (from) => open(key, from),
        },
      });
    });
    return { nodes, edges };
  }, [entries, title, live, closed, handover, open, onOpenWorktree, onOpenRequests]);

  const shown = handover === null ? null : entries.find((e) => keyOf(e.project, e.branch) === handover) ?? null;

  return (
    <div className="flex-1 min-h-0 flex flex-col">
      {live.stale && (
        <p role="status" className="m-0 px-4 py-1 text-xs text-warning border-b border-edge">
          Refreshing failed, so requests or progress may be out of date.
        </p>
      )}
      <div className="flex-1 min-h-0 flex">
        <div className="flex-1 min-w-0 relative dash-canvas">
          <ReactFlowProvider>
            {/* Keyed on the worktrees, so a new one is fitted into view. */}
            <ReactFlow
              key={entries.map((e) => keyOf(e.project, e.branch)).join("|")}
              nodes={nodes}
              edges={edges}
              nodeTypes={NODE_TYPES}
              edgeTypes={EDGE_TYPES}
              onEdgeClick={(_, edge) =>
                open(edge.target, document.querySelector<HTMLElement>(`[data-edge="${CSS.escape(edge.id)}"]`))
              }
              nodesDraggable={false}
              nodesConnectable={false}
              nodesFocusable={false}
              edgesFocusable={false}
              elementsSelectable={false}
              colorMode="dark"
              fitView
              fitViewOptions={FIT}
              minZoom={0.2}
              proOptions={{ hideAttribution: true }}
            >
              <Controls showInteractive={false} fitViewOptions={FIT} />
              <RefitOnResize />
            </ReactFlow>
          </ReactFlowProvider>
          {entries.length === 0 && (
            <p className="absolute inset-x-0 bottom-8 m-0 text-center text-sm text-muted">
              No worktrees yet. They appear here once handovers are drafted.
            </p>
          )}
        </div>
        {shown && <HandoverPanel key={handover} id={id} entry={shown} onClose={close} />}
      </div>
    </div>
  );
}

type HandoverText = { kind: "none" } | { kind: "text"; html: string; changed: boolean };

/** One worktree's handover, read beside the picture. */
function HandoverPanel({ id, entry, onClose }: { id: string; entry: WorkspaceEntry; onClose: () => void }) {
  const [text, setText] = useState<HandoverText | null>(null);
  const [error, setError] = useState("");
  const panel = useRef<HTMLElement>(null);
  const { project } = entry;

  useEffect(() => {
    panel.current?.focus();
    let alive = true;
    void (async () => {
      try {
        const card = (await solutionApi.view(id)).handovers.find((h) => h.project === project);
        if (!card) {
          if (alive) setText({ kind: "none" });
          return;
        }
        const doc = await solutionApi.doc(id, `handover/${card.slug}.md`);
        const html = await renderDraftMarkdown(doc.content);
        if (alive) setText({ kind: "text", html, changed: card.copyStale });
      } catch (err) {
        if (alive) setError(errorMessage(err));
      }
    })();
    return () => {
      alive = false;
    };
  }, [id, project]);

  return (
    <aside
      ref={panel}
      tabIndex={-1}
      aria-label="Handover"
      className="w-[min(480px,50%)] shrink-0 border-l border-edge bg-sidebar flex flex-col outline-none"
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <header className="flex items-center gap-2 px-4 py-2 border-b border-edge">
        <div className="min-w-0 flex-1">
          <h2 className="m-0 text-sm font-semibold">Handover · {entry.projectName}</h2>
          <p className="m-0 text-[11px] text-muted truncate">{entry.branch}</p>
        </div>
        <Btn small onClick={onClose}>
          Close
        </Btn>
      </header>
      <div className="flex-1 overflow-y-auto px-4 py-3">
        {error && (
          <p role="alert" className="m-0 text-xs text-danger">
            {error}
          </p>
        )}
        {!text && !error && <p className="m-0 text-sm text-muted">Loading…</p>}
        {text?.kind === "none" && (
          <p className="m-0 text-sm text-muted">This worktree has no handover document.</p>
        )}
        {text?.kind === "text" && (
          <>
            <p className={`m-0 mb-3 text-xs ${text.changed ? "text-warning" : "text-muted"}`}>
              {text.changed
                ? "This handover has changed since it was sent, so the worktree has an older copy."
                : "This is the current handover. It may have been edited after it was sent."}
            </p>
            <div
              className="md-body text-sm"
              // Sanitized by renderDraftMarkdown (DOMPurify + strict mermaid).
              dangerouslySetInnerHTML={{ __html: text.html }}
            />
          </>
        )}
      </div>
    </aside>
  );
}
