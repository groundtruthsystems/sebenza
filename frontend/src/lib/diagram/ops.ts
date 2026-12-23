import {
  canContain,
  descendantsOf,
  isGroup,
  KIND_SPECS,
  parentsFirst,
  pseudoStateId,
  toIdentifier,
  uniqueId,
  type GraphDoc,
  type GraphEdge,
  type GraphNode,
  type Point,
} from "./model";
import { estimateSize } from "./layout";
import { isUml } from "./uml";

/**
 * Edits to a graph diagram, as pure functions from one doc to the next. The
 * canvas calls these; keeping them out of the components is what lets the
 * rules (re-keying on rename, one `[*]` per scope) be tested directly.
 */

const DEFAULT_LABEL: Record<string, string> = {
  class: "Class",
  interface: "Interface",
  abstract: "AbstractClass",
  enum: "Enumeration",
  entity: "ENTITY",
  process: "Step",
  rounded: "Step",
  decision: "Decision?",
  terminal: "Start",
  io: "Input",
  database: "Database",
  circle: "Point",
  subgraph: "Group",
  state: "State",
  composite: "Composite",
  choice: "",
  start: "",
  end: "",
  actor: "Actor",
  usecase: "Use case",
  boundary: "System",
  swimlane: "Lane",
  action: "Action",
  object: "Object",
  send: "Send signal",
  receive: "Receive signal",
  merge: "",
  fork: "",
  join: "",
  initial: "",
  final: "",
  "flow-final": "",
  note: "Note",
  node: "Node",
  device: "Device",
  environment: "Environment",
  artifact: "Artifact",
  component: "Component",
};

const ID_PREFIX: Record<string, string> = { flowchart: "n", state: "s", usecase: "u", activity: "a", deployment: "d" };

export const LANE_SIZE = { w: 240, h: 420 };
export const LANE_SIZE_ACROSS = { w: 560, h: 160 };

/** Room kept between a container's edge and what was added to it. */
const GROW_PAD = 24;

/** Add a node; returns the doc and the new node's id. */
export function addNode(
  doc: GraphDoc,
  shape: string,
  pos: Point,
  parent?: string,
): { doc: GraphDoc; id: string } {
  if (parent && !mayHold(doc, parent, shape)) return { doc, id: parent };
  const taken = doc.nodes.map((n) => n.id);
  const spec = KIND_SPECS[doc.kind];
  let id: string;
  if (shape === "start" || shape === "end") {
    // A state scope has exactly one [*] of each role.
    id = pseudoStateId(shape, parent);
    if (taken.includes(id)) return { doc, id };
  } else if (spec.namedById) {
    id = uniqueId(DEFAULT_LABEL[shape] ?? "Node", taken);
  } else {
    id = uniqueId(`${ID_PREFIX[doc.kind] ?? "n"}${doc.nodes.length + 1}`, taken);
  }
  const node: GraphNode = {
    id,
    shape,
    label: spec.namedById ? id : DEFAULT_LABEL[shape] ?? "",
    attributes: [],
    methods: [],
    pos,
  };
  if (parent) node.parent = parent;
  if (spec.groupShapes.includes(shape)) node.size = { w: 280, h: 180 };
  if (shape === "swimlane") node.size = doc.direction === "TB" ? LANE_SIZE : LANE_SIZE_ACROSS;
  if (doc.kind === "er") node.attributes = ["int id PK"];
  return { doc: growAround({ ...doc, nodes: [...doc.nodes, node] }, id), id };
}

/**
 * Enlarge the deployment containers around a node, right and down, until it
 * fits. Swimlanes keep their size: a wider lane would cover the next one.
 */
function growAround(doc: GraphDoc, id: string): GraphDoc {
  if (doc.kind !== "deployment") return doc;
  const byId = new Map(doc.nodes.map((n) => [n.id, n]));
  let child = byId.get(id);
  let parent = child?.parent ? byId.get(child.parent) : undefined;
  while (child && parent?.size) {
    const s = estimateSize(doc, child);
    const size = {
      w: Math.max(parent.size.w, (child.pos?.x ?? 0) + s.width + GROW_PAD),
      h: Math.max(parent.size.h, (child.pos?.y ?? 0) + s.height + GROW_PAD),
    };
    child = { ...parent, size };
    byId.set(child.id, child);
    parent = child.parent ? byId.get(child.parent) : undefined;
  }
  return { ...doc, nodes: doc.nodes.map((n) => byId.get(n.id) ?? n) };
}

function mayHold(doc: GraphDoc, parent: string, shape: string): boolean {
  const holder = doc.nodes.find((n) => n.id === parent);
  return !!holder && canContain(doc.kind, holder.shape, shape);
}

/** Change an id everywhere it is referenced. */
function rekey(doc: GraphDoc, from: string, to: string): GraphDoc {
  if (from === to) return doc;
  return {
    ...doc,
    nodes: doc.nodes.map((n) => ({
      ...n,
      id: n.id === from ? to : n.id,
      parent: n.parent === from ? to : n.parent,
    })),
    edges: doc.edges.map((e) => ({
      ...e,
      source: e.source === from ? to : e.source,
      target: e.target === from ? to : e.target,
    })),
  };
}

/**
 * Update a node. For kinds where Mermaid uses the name as the identifier
 * (classes, entities), a rename re-keys the node; the returned id is its id
 * afterwards so the caller can keep it selected.
 */
export function updateNode(
  doc: GraphDoc,
  id: string,
  patch: Partial<Omit<GraphNode, "id">>,
): { doc: GraphDoc; id: string } {
  let next: GraphDoc = {
    ...doc,
    nodes: doc.nodes.map((n) => (n.id === id ? { ...n, ...patch } : n)),
  };
  let nextId = id;
  if (KIND_SPECS[doc.kind].namedById && patch.label !== undefined) {
    const others = doc.nodes.filter((n) => n.id !== id).map((n) => n.id);
    nextId = uniqueId(toIdentifier(patch.label), others);
    next = rekey(next, id, nextId);
    next = { ...next, nodes: next.nodes.map((n) => (n.id === nextId ? { ...n, label: nextId } : n)) };
  }
  return { doc: next, id: nextId };
}

/**
 * Delete nodes and edges. A deleted group's children move up to its parent
 * and keep their place on screen.
 */
export function deleteItems(doc: GraphDoc, nodeIds: Iterable<string>, edgeIds: Iterable<string> = []): GraphDoc {
  const gone = new Set(nodeIds);
  const goneEdges = new Set(edgeIds);
  const byId = new Map(doc.nodes.map((n) => [n.id, n]));
  const nodes = doc.nodes
    .filter((n) => !gone.has(n.id))
    .map((n) => {
      let parent = n.parent;
      let pos = n.pos;
      while (parent && gone.has(parent)) {
        const p = byId.get(parent);
        if (pos && p?.pos) pos = { x: pos.x + p.pos.x, y: pos.y + p.pos.y };
        parent = p?.parent;
      }
      return parent === n.parent ? n : { ...n, parent, pos };
    });
  const edges = doc.edges.filter((e) => !goneEdges.has(e.id) && !gone.has(e.source) && !gone.has(e.target));
  return { ...doc, nodes, edges };
}

export function addEdge(doc: GraphDoc, source: string, target: string): { doc: GraphDoc; id: string } {
  const taken = new Set(doc.edges.map((e) => e.id));
  let i = doc.edges.length + 1;
  while (taken.has(`e${i}`)) i++;
  const spec = KIND_SPECS[doc.kind];
  const edge: GraphEdge = {
    id: `e${i}`,
    source,
    target,
    rel: spec.defaultRel,
    label: "",
    sourceCard: spec.cards === "er" ? "one" : "",
    targetCard: spec.cards === "er" ? "many" : "",
  };
  if (doc.kind === "er") edge.label = "has";
  const joins = (id: string) => doc.nodes.find((n) => n.id === id)?.shape;
  if (isUml(doc.kind) && (joins(source) === "note" || joins(target) === "note")) edge.rel = "anchor";
  return { doc: { ...doc, edges: [...doc.edges, edge] }, id: edge.id };
}

export function updateEdge(doc: GraphDoc, id: string, patch: Partial<Omit<GraphEdge, "id">>): GraphDoc {
  // A note link has no text of its own.
  const change = patch.rel === "anchor" ? { ...patch, label: "" } : patch;
  return { ...doc, edges: doc.edges.map((e) => (e.id === id ? { ...e, ...change } : e)) };
}

export function reverseEdge(doc: GraphDoc, id: string): GraphDoc {
  return {
    ...doc,
    edges: doc.edges.map((e) =>
      e.id === id
        ? { ...e, source: e.target, target: e.source, sourceCard: e.targetCard, targetCard: e.sourceCard }
        : e,
    ),
  };
}

/** Positions of every node in canvas coordinates, following parent offsets. */
export function absolutePositions(doc: GraphDoc): Map<string, Point> {
  const byId = new Map(doc.nodes.map((n) => [n.id, n]));
  const out = new Map<string, Point>();
  const resolve = (n: GraphNode, depth = 0): Point => {
    const known = out.get(n.id);
    if (known) return known;
    const own = n.pos ?? { x: 0, y: 0 };
    const p = n.parent ? byId.get(n.parent) : undefined;
    const abs = p && depth < doc.nodes.length ? add(resolve(p, depth + 1), own) : own;
    out.set(n.id, abs);
    return abs;
  };
  doc.nodes.forEach((n) => resolve(n));
  return out;
}

function add(a: Point, b: Point): Point {
  return { x: a.x + b.x, y: a.y + b.y };
}

/**
 * Move a node into a group (or out to the top level) without it jumping on
 * screen; a deployment container grows to hold it. Refuses to nest a group
 * inside itself. A state's `[*]` is re-keyed
 * to its new scope's canonical id.
 */
export function setParent(doc: GraphDoc, id: string, parent: string | undefined): { doc: GraphDoc; id: string } {
  const node = doc.nodes.find((n) => n.id === id);
  if (!node || node.parent === parent) return { doc, id };
  if (parent && (descendantsOf(doc, id).has(parent) || !mayHold(doc, parent, node.shape))) return { doc, id };
  const abs = absolutePositions(doc);
  const mine = abs.get(id) ?? { x: 0, y: 0 };
  const base = parent ? abs.get(parent) ?? { x: 0, y: 0 } : { x: 0, y: 0 };
  let next: GraphDoc = {
    ...doc,
    nodes: doc.nodes.map((n) =>
      n.id === id ? { ...n, parent, pos: { x: mine.x - base.x, y: mine.y - base.y } } : n,
    ),
  };
  let nextId = id;
  if (node.shape === "start" || node.shape === "end") {
    nextId = pseudoStateId(node.shape, parent);
    if (next.nodes.some((n) => n.id === nextId && n !== node)) return { doc, id };
    next = rekey(next, id, nextId);
  }
  return { doc: growAround(next, nextId), id: nextId };
}

/**
 * The innermost group at `centre` that may hold the node, or undefined for the
 * top level.
 */
export function dropTarget(doc: GraphDoc, id: string, centre: Point): string | undefined {
  const node = doc.nodes.find((n) => n.id === id);
  if (!node) return undefined;
  const own = descendantsOf(doc, id);
  const abs = absolutePositions(doc);
  const covers = (g: GraphNode) => {
    const at = abs.get(g.id)!;
    return !!g.size && centre.x >= at.x && centre.y >= at.y && centre.x <= at.x + g.size.w && centre.y <= at.y + g.size.h;
  };
  return parentsFirst(doc.nodes)
    .filter((g) => isGroup(doc, g) && !own.has(g.id) && canContain(doc.kind, g.shape, node.shape) && covers(g))
    .pop()?.id;
}

/** Where the next swimlane goes: beside the last one, as long. Null for the first. */
export function nextLane(doc: GraphDoc): { pos: Point; size: { w: number; h: number } } | null {
  const down = doc.direction === "TB";
  const end = (n: GraphNode) => (down ? n.pos!.x + n.size!.w : n.pos!.y + n.size!.h);
  const lanes = doc.nodes.filter((n) => n.shape === "swimlane" && n.pos && n.size).sort((a, b) => end(a) - end(b));
  const last = lanes[lanes.length - 1];
  if (!last) return null;
  return down
    ? { pos: { x: end(last), y: last.pos!.y }, size: { w: LANE_SIZE.w, h: last.size!.h } }
    : { pos: { x: last.pos!.x, y: end(last) }, size: { w: last.size!.w, h: LANE_SIZE_ACROSS.h } };
}

/** Move nodes to new positions (already relative to their parents). */
export function moveNodes(doc: GraphDoc, moves: Map<string, Point>): GraphDoc {
  if (moves.size === 0) return doc;
  return {
    ...doc,
    nodes: doc.nodes.map((n) => {
      const p = moves.get(n.id);
      return p ? { ...n, pos: { x: Math.round(p.x), y: Math.round(p.y) } } : n;
    }),
  };
}

export function resizeNode(doc: GraphDoc, id: string, pos: Point, w: number, h: number): GraphDoc {
  return {
    ...doc,
    nodes: doc.nodes.map((n) =>
      n.id === id ? { ...n, pos: { x: Math.round(pos.x), y: Math.round(pos.y) }, size: { w: Math.round(w), h: Math.round(h) } } : n,
    ),
  };
}
