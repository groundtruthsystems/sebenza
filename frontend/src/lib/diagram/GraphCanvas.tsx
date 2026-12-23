import { useCallback, useEffect, useMemo, useRef, useState, type DragEvent } from "react";
import {
  applyNodeChanges,
  Background,
  ConnectionMode,
  Controls,
  ReactFlow,
  useReactFlow,
  type Connection,
  type EdgeChange,
  type FinalConnectionState,
  type Node,
  type NodeChange,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import type { DiagramLibrary, LibraryComponent } from "../api";
import Btn from "../Btn";
import ComponentSection from "./ComponentSection";
import GraphInspector, { ElementDetails } from "./Inspector";
import { componentStatus, copiedValues, placedShape } from "./library";
import LibraryPanel, { COMPONENT_DRAG } from "./LibraryPanel";
import { autoLayout, estimateSize, type Size } from "./layout";
import { canContain, isGroup, KIND_SPECS, parentsFirst, type GraphDoc, type GraphEdge, type GraphNode } from "./model";
import { CanvasActionsContext, NODE_TYPES, type CanvasActions, type NodeData } from "./nodes";
import { EDGE_TYPES, MarkerDefs, sideHandles, type DiagramEdgeType } from "./edges";
import {
  absolutePositions,
  addEdge,
  addNode,
  deleteItems,
  dropTarget,
  moveNodes,
  nextLane,
  resizeNode,
  reverseEdge,
  setParent,
  updateEdge,
  updateNode,
} from "./ops";
import { edgeProblem, isUml, nodeProblem } from "./uml";
import { useDiagramLibrary } from "./useDiagramLibrary";

export interface ChangeOpts {
  /** Successive changes with the same key fold into one undo step. */
  coalesce?: string;
  /** Not a user edit (e.g. the first layout): replaces the current step. */
  silent?: boolean;
}

interface Props {
  doc: GraphDoc;
  /** Left out for a read-only canvas: elements can be selected, nothing else. */
  onChange?(doc: GraphDoc, opts?: ChangeOpts): void;
  /** Show how placed components stand to the library and, when editing, the library itself. */
  library?: boolean;
}

const ignoreChange = () => {};

type RfNode = Node<NodeData>;

/** Doc nodes as React Flow nodes, keeping what React Flow measured last time. */
function toRfNodes(doc: GraphDoc, prev: RfNode[], select: Set<string> | null, library: DiagramLibrary | null): RfNode[] {
  const old = new Map(prev.map((n) => [n.id, n]));
  return parentsFirst(doc.nodes).map((n) => {
    const was = old.get(n.id);
    const group = isGroup(doc, n);
    return {
      id: n.id,
      type: !group ? "shape" : isUml(doc.kind) ? "container" : "group",
      position: n.pos ?? { x: 0, y: 0 },
      parentId: n.parent,
      data: { node: n, kind: doc.kind, direction: doc.direction, status: componentStatus(n, library) },
      selected: select ? select.has(n.id) : was?.selected ?? false,
      measured: was?.measured,
      ...(group ? { style: { width: n.size?.w ?? 280, height: n.size?.h ?? 180 }, zIndex: -1 } : {}),
    } as RfNode;
  });
}

export default function GraphCanvas({ doc, onChange: report, library: withLibrary = false }: Props) {
  const readOnly = !report;
  const onChange = report ?? ignoreChange;
  const flow = useReactFlow();
  const umlKind = isUml(doc.kind) ? doc.kind : null;
  const { library, failed: libraryFailed } = useDiagramLibrary(
    withLibrary && !!umlKind && (!readOnly || doc.nodes.some((n) => n.component)),
  );
  const wrapper = useRef<HTMLDivElement>(null);
  const spec = KIND_SPECS[doc.kind];
  const [rfNodes, setRfNodes] = useState<RfNode[]>(() => toRfNodes(doc, [], null, library));
  const [selectedEdges, setSelectedEdges] = useState<Set<string>>(new Set());
  /** Why the last value typed for `id` was refused. */
  const [refused, setRefused] = useState<{ id: string; problem: string } | null>(null);
  /** Set when an edit re-keys or creates a node that should end up selected. */
  const pendingSelect = useRef<Set<string> | null>(null);

  useEffect(() => {
    // Read before clearing: the updater runs later, during the next render.
    const select = pendingSelect.current;
    pendingSelect.current = null;
    setRfNodes((prev) => toRfNodes(doc, prev, select, library));
  }, [doc, library]);

  const measured = useMemo(() => {
    const m = new Map<string, Size>();
    for (const n of rfNodes) {
      if (n.measured?.width && n.measured?.height) m.set(n.id, { width: n.measured.width, height: n.measured.height });
    }
    return m;
  }, [rfNodes]);

  const rfEdges: DiagramEdgeType[] = useMemo(() => {
    const abs = absolutePositions(doc);
    const byId = new Map(doc.nodes.map((n) => [n.id, n]));
    const box = (id: string) => {
      const n = byId.get(id) as GraphNode;
      const s = measured.get(id) ?? estimateSize(doc, n);
      return { ...(abs.get(id) ?? { x: 0, y: 0 }), w: s.width, h: s.height };
    };
    return doc.edges
      .filter((e) => byId.has(e.source) && byId.has(e.target))
      .map((e) => ({
        id: e.id,
        type: "diagram",
        source: e.source,
        target: e.target,
        ...sideHandles(box(e.source), box(e.target)),
        selected: selectedEdges.has(e.id),
        data: { edge: e, kind: doc.kind },
      }));
  }, [doc, measured, selectedEdges]);

  const selectedNode = useMemo(() => {
    const sel = rfNodes.filter((n) => n.selected);
    return sel.length === 1 ? doc.nodes.find((n) => n.id === sel[0].id) ?? null : null;
  }, [rfNodes, doc]);
  const selectedEdge = useMemo(
    () => (selectedEdges.size === 1 && !selectedNode ? doc.edges.find((e) => selectedEdges.has(e.id)) ?? null : null),
    [selectedEdges, selectedNode, doc],
  );

  // Removals are left to `onDelete`, which reports nodes and edges together;
  // handling them here as well would apply two deletes to the same old doc.
  const onNodesChange = useCallback((changes: NodeChange<RfNode>[]) => {
    setRfNodes((ns) => applyNodeChanges(changes.filter((c) => c.type !== "remove"), ns));
  }, []);

  const onEdgesChange = useCallback((changes: EdgeChange<DiagramEdgeType>[]) => {
    setSelectedEdges((prev) => {
      const next = new Set(prev);
      for (const c of changes) {
        if (c.type !== "select") continue;
        if (c.selected) next.add(c.id);
        else next.delete(c.id);
      }
      return next;
    });
  }, []);

  const onDelete = useCallback(
    ({ nodes, edges }: { nodes: RfNode[]; edges: DiagramEdgeType[] }) => {
      onChange(deleteItems(doc, nodes.map((n) => n.id), edges.map((e) => e.id)));
      setSelectedEdges(new Set());
    },
    [doc, onChange],
  );

  const onConnect = useCallback(
    (c: Connection) => {
      if (!c.source || !c.target) return;
      const { doc: next, id } = addEdge(doc, c.source, c.target);
      onChange(next);
      setSelectedEdges(new Set([id]));
      pendingSelect.current = new Set();
    },
    [doc, onChange],
  );

  /**
   * React Flow only connects when the drag ends on a handle. Dropping on the
   * body of a box is the more natural gesture, so that connects too.
   */
  const onConnectEnd = useCallback(
    (e: MouseEvent | TouchEvent, state: FinalConnectionState) => {
      if (state.isValid || !state.fromNode) return;
      const point = "changedTouches" in e ? e.changedTouches[0] : e;
      const el = document.elementFromPoint(point.clientX, point.clientY);
      const target = el?.closest<HTMLElement>(".react-flow__node")?.dataset.id;
      if (target && target !== state.fromNode.id) {
        onConnect({ source: state.fromNode.id, target, sourceHandle: null, targetHandle: null });
      }
    },
    [onConnect],
  );

  const onNodeDragStop = useCallback(
    (_e: unknown, node: RfNode, dragged: RfNode[]) => {
      let next = moveNodes(doc, new Map(dragged.map((n) => [n.id, n.position])));
      // Dropping onto a group moves the node into it; dropping outside
      // every group moves it out to the top level.
      if (isUml(doc.kind)) {
        next = dropInto(next, dragged, (n) => measured.get(n.id) ?? estimateSize(doc, n));
        pendingSelect.current = new Set(dragged.map((n) => n.id));
      } else if (spec.groupShapes.length) {
        const mine = new Set([node.id]);
        const target = flow
          .getIntersectingNodes(node)
          .filter((n) => n.type === "group" && !mine.has(n.id))
          .filter((n) => !isDescendant(next, n.id, node.id))
          .pop();
        if ((target?.id ?? undefined) !== node.parentId) {
          const moved = setParent(next, node.id, target?.id);
          next = moved.doc;
          pendingSelect.current = new Set([moved.id]);
        }
      }
      onChange(next);
    },
    [doc, flow, measured, onChange, spec.groupShapes],
  );

  const changeNode = useCallback(
    (id: string, patch: Partial<Omit<GraphNode, "id">>, opts?: ChangeOpts) => {
      const node = doc.nodes.find((n) => n.id === id);
      const problem = node && isUml(doc.kind) ? nodeProblem({ ...node, ...patch }) : null;
      setRefused(problem ? { id, problem } : null);
      if (problem) return;
      const r = updateNode(doc, id, patch);
      if (r.id !== id || !opts) pendingSelect.current = new Set([r.id]);
      onChange(r.doc, opts);
    },
    [doc, onChange],
  );

  const changeEdge = (id: string, patch: Partial<Omit<GraphEdge, "id">>, coalesce?: string) => {
    const edge = doc.edges.find((e) => e.id === id);
    const problem = edge && isUml(doc.kind) ? edgeProblem({ ...edge, ...patch }) : null;
    setRefused(problem ? { id, problem } : null);
    if (!problem) onChange(updateEdge(doc, id, patch), { coalesce });
  };

  const actions: CanvasActions = useMemo(
    () => ({
      rename(id, label) {
        changeNode(id, { label });
      },
      resize(id, pos, w, h) {
        onChange(resizeNode(doc, id, pos, w, h));
      },
    }),
    [doc, onChange, changeNode],
  );

  const add = (shape: string, values?: Partial<Omit<GraphNode, "id">>) => {
    // New nodes go into a selected group, or the middle of the view.
    const fits = (g: GraphNode) => (isUml(doc.kind) ? canContain(doc.kind, g.shape, shape) : !spec.groupShapes.includes(shape));
    const group = selectedNode && isGroup(doc, selectedNode) && fits(selectedNode) ? selectedNode : null;
    const lane = shape === "swimlane" ? nextLane(doc) : null;
    let pos: { x: number; y: number };
    if (lane) {
      pos = lane.pos;
    } else if (group) {
      const kids = doc.nodes.filter((n) => n.parent === group.id).length;
      pos = { x: 24 + (kids % 3) * 40, y: 44 + (kids % 3) * 30 };
    } else {
      const r = wrapper.current?.getBoundingClientRect();
      const centre = r ? flow.screenToFlowPosition({ x: r.left + r.width / 2, y: r.top + r.height / 2 }) : { x: 0, y: 0 };
      const jitter = (doc.nodes.length % 5) * 18;
      pos = { x: centre.x - 60 + jitter, y: centre.y - 24 + jitter };
    }
    const added = addNode(doc, shape, pos, group?.id);
    const { id } = added;
    const next = lane ? resizeNode(added.doc, id, lane.pos, lane.size.w, lane.size.h) : added.doc;
    finishAdd(next, id, values);
  };

  const finishAdd = (next: GraphDoc, id: string, values?: Partial<Omit<GraphNode, "id">>) => {
    pendingSelect.current = new Set([id]);
    setSelectedEdges(new Set());
    onChange(values ? updateNode(next, id, values).doc : next);
  };

  const place = (entry: LibraryComponent) => {
    const shape = umlKind && placedShape(umlKind, entry.umlType);
    if (shape) add(shape, copiedValues(entry));
  };

  const dropComponent = (e: DragEvent) => {
    const entry = library?.entries.find((c) => c.id === e.dataTransfer.getData(COMPONENT_DRAG));
    const shape = entry && umlKind && placedShape(umlKind, entry.umlType);
    if (!entry || !shape) return;
    e.preventDefault();
    // A further lane lines up with the others, wherever it is dropped.
    if (shape === "swimlane" && nextLane(doc)) {
      place(entry);
      return;
    }
    const at = flow.screenToFlowPosition({ x: e.clientX, y: e.clientY });
    const added = addNode(doc, shape, at);
    const node = added.doc.nodes.find((n) => n.id === added.id)!;
    const size = estimateSize(added.doc, node);
    const centred = moveNodes(added.doc, new Map([[added.id, { x: at.x - size.width / 2, y: at.y - size.height / 2 }]]));
    finishAdd(setParent(centred, added.id, dropTarget(centred, added.id, at)).doc, added.id, copiedValues(entry));
  };

  const deleteSelected = () => {
    const nodes = rfNodes.filter((n) => n.selected).map((n) => n.id);
    onChange(deleteItems(doc, nodes, selectedEdges));
    setSelectedEdges(new Set());
  };

  const relayout = () => {
    onChange(autoLayout(doc, measured));
    requestAnimationFrame(() => void flow.fitView({ padding: 0.2, duration: 200 }));
  };

  /** Lanes turn with the flow, so an activity diagram is arranged again. */
  const turn = (direction: GraphDoc["direction"]) => {
    const next = { ...doc, direction };
    onChange(doc.kind === "activity" && doc.nodes.length ? autoLayout(next) : next);
  };

  const problemFor = (id: string | undefined) => (refused && refused.id === id ? refused.problem : null);

  const palette = spec.shapes;
  const hasSelection = rfNodes.some((n) => n.selected) || selectedEdges.size > 0;

  return (
    <CanvasActionsContext.Provider value={readOnly ? null : actions}>
      <div className="flex-1 min-h-0 flex">
        {withLibrary && !readOnly && umlKind && (
          <LibraryPanel kind={umlKind} library={library} failed={libraryFailed} onPlace={place} />
        )}
        <div className="flex-1 min-w-0 flex flex-col">
          {!readOnly && (
          <div className="flex flex-wrap items-center gap-1.5 px-3 py-2 border-b border-edge bg-sidebar" role="toolbar" aria-label="Diagram tools">
            {palette.map((s) => (
              <Btn key={s.value} small onClick={() => add(s.value)}>
                + {s.label}
              </Btn>
            ))}
            <span className="mx-1 h-4 w-px bg-edge" />
            <Btn small onClick={relayout} title="Arrange automatically">
              Auto-layout
            </Btn>
            <Btn small variant="danger-outline" disabled={!hasSelection} onClick={deleteSelected}>
              Delete
            </Btn>
          </div>
          )}
          <div
            ref={wrapper}
            className="flex-1 min-h-0 relative diagram-canvas"
            onDragOver={(e) => {
              if (!readOnly && e.dataTransfer.types.includes(COMPONENT_DRAG)) e.preventDefault();
            }}
            onDrop={(e) => {
              if (!readOnly) dropComponent(e);
            }}
          >
            <MarkerDefs />
            <ReactFlow
              nodes={rfNodes}
              edges={rfEdges}
              nodeTypes={NODE_TYPES}
              edgeTypes={EDGE_TYPES}
              onNodesChange={onNodesChange}
              onEdgesChange={onEdgesChange}
              onConnect={onConnect}
              onConnectEnd={onConnectEnd}
              onDelete={onDelete}
              onNodeDragStop={onNodeDragStop}
              connectionMode={ConnectionMode.Loose}
              // Containers stay behind the lines and labels, however deeply nested.
              zIndexMode={isUml(doc.kind) ? "manual" : undefined}
              deleteKeyCode={readOnly ? null : ["Delete", "Backspace"]}
              nodesDraggable={!readOnly}
              nodesConnectable={!readOnly}
              // Read-only diagrams sit inside pages that scroll.
              zoomOnScroll={!readOnly}
              preventScrolling={!readOnly}
              colorMode="dark"
              fitView
              fitViewOptions={{ padding: 0.2 }}
              minZoom={0.2}
              proOptions={{ hideAttribution: true }}
            >
              <Background gap={16} />
              <Controls showInteractive={false} />
            </ReactFlow>
          </div>
        </div>
        {readOnly && selectedNode && isUml(doc.kind) && (
          <aside className="w-56 shrink-0 border-l border-edge bg-sidebar p-3 overflow-y-auto" aria-label="Details">
            <ElementDetails doc={doc} node={selectedNode}>
              {withLibrary && <ComponentSection node={selectedNode} library={library} />}
            </ElementDetails>
          </aside>
        )}
        {!readOnly && (
        <aside className="w-64 shrink-0 border-l border-edge bg-sidebar p-3 overflow-y-auto" aria-label="Inspector">
          <GraphInspector
            doc={doc}
            node={selectedNode}
            edge={selectedEdge}
            problem={problemFor(selectedNode?.id ?? selectedEdge?.id)}
            nodeExtra={
              withLibrary && umlKind && selectedNode ? (
                <ComponentSection
                  // Afresh for each element, and once it is linked.
                  key={`${selectedNode.id}:${selectedNode.component?.id ?? ""}`}
                  node={selectedNode}
                  library={library}
                  onChange={(patch) => changeNode(selectedNode.id, patch)}
                />
              ) : null
            }
            onNode={(id, patch, coalesce) => changeNode(id, patch, { coalesce })}
            onParent={(id, parent) => {
              const r = setParent(doc, id, parent);
              pendingSelect.current = new Set([r.id]);
              onChange(r.doc);
            }}
            onEdge={changeEdge}
            onReverse={(id) => onChange(reverseEdge(doc, id))}
            onDirection={turn}
            onDelete={deleteSelected}
          />
        </aside>
        )}
      </div>
    </CanvasActionsContext.Provider>
  );
}

/** Put each dragged element in the container its centre landed on. */
function dropInto(doc: GraphDoc, dragged: RfNode[], sizeOf: (n: GraphNode) => Size): GraphDoc {
  const moving = new Set(dragged.map((n) => n.id));
  let next = doc;
  for (const n of doc.nodes) {
    // What is dragged along inside its own container stays in it.
    if (!moving.has(n.id) || (n.parent && moving.has(n.parent))) continue;
    const at = absolutePositions(next).get(n.id)!;
    const size = sizeOf(n);
    next = setParent(next, n.id, dropTarget(next, n.id, { x: at.x + size.width / 2, y: at.y + size.height / 2 })).doc;
  }
  return next;
}

function isDescendant(doc: GraphDoc, maybeChild: string, ancestor: string): boolean {
  const byId = new Map(doc.nodes.map((n) => [n.id, n]));
  let cur = byId.get(maybeChild)?.parent;
  for (let i = 0; cur && i < doc.nodes.length; i++) {
    if (cur === ancestor) return true;
    cur = byId.get(cur)?.parent;
  }
  return false;
}
