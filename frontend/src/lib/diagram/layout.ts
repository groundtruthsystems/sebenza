import dagre from "@dagrejs/dagre";
import { CONTAINER_STEREOTYPE, isGroup, KIND_SPECS, UNLABELLED_SHAPES, type GraphDoc, type GraphNode } from "./model";

/** Room around a group's children, with extra at the top for its title. */
const PAD = 24;
const PAD_TOP = 36;

export interface Size {
  width: number;
  height: number;
}

/**
 * A node's drawn size before React Flow has measured it, close enough for a
 * first layout. Measured sizes, when the canvas has them, are passed instead.
 */
export function estimateSize(doc: GraphDoc, n: GraphNode): Size {
  if (UNLABELLED_SHAPES.has(n.shape)) return { width: 28, height: 28 };
  if (n.size) return { width: n.size.w, height: n.size.h };
  const lines = [n.label, ...n.attributes, ...n.methods];
  const widest = Math.max(...lines.map((l) => l.length), 4);
  const width = Math.min(320, Math.max(120, widest * 7.5 + 32));
  if (doc.kind === "class" || doc.kind === "er") {
    const rows = n.attributes.length + n.methods.length;
    return { width, height: 36 + Math.max(rows, 1) * 18 + (doc.kind === "class" ? 16 : 0) };
  }
  if (doc.kind === "deployment") return { width, height: n.shape === "interface" ? 72 : 58 };
  if (n.shape === "actor") return { width: Math.max(80, n.label.length * 7.5), height: 84 };
  if (n.shape === "decision") return { width: width + 30, height: 80 };
  return { width, height: 48 };
}

/**
 * Lay the whole diagram out with dagre and return it with fresh positions.
 * Groups become dagre clusters, so their children are placed inside them and
 * their size follows.
 */
export function autoLayout(doc: GraphDoc, measured: Map<string, Size> = new Map()): GraphDoc {
  if (KIND_SPECS[doc.kind].nestsContainers) return nestedLayout(doc, measured);
  const g = new dagre.graphlib.Graph({ compound: true, multigraph: true });
  g.setGraph({ rankdir: doc.direction, nodesep: 50, ranksep: 70, marginx: 20, marginy: 20 });
  g.setDefaultEdgeLabel(() => ({}));

  const hasChildren = new Set(doc.nodes.map((n) => n.parent).filter(Boolean) as string[]);
  const cluster = (n: GraphNode) => isGroup(doc, n) && hasChildren.has(n.id);
  for (const n of doc.nodes) {
    if (cluster(n)) {
      g.setNode(n.id, {});
    } else {
      const size = measured.get(n.id) ?? estimateSize(doc, n);
      g.setNode(n.id, { width: size.width, height: size.height });
    }
  }
  for (const n of doc.nodes) {
    if (n.parent && g.hasNode(n.parent)) g.setParent(n.id, n.parent);
  }
  // Dagre cannot route an edge that ends on a cluster; such edges only
  // affect drawing, not placement, so they are left out of the layout.
  const clusters = new Set(doc.nodes.filter(cluster).map((n) => n.id));
  for (const e of doc.edges) {
    if (clusters.has(e.source) || clusters.has(e.target) || e.source === e.target) continue;
    if (!g.hasNode(e.source) || !g.hasNode(e.target)) continue;
    g.setEdge(e.source, e.target, { minlen: 1 }, e.id);
  }
  dagre.layout(g);

  // Absolute top-left boxes, groups padded so their title has room.
  const box = new Map<string, { x: number; y: number; w: number; h: number }>();
  for (const n of doc.nodes) {
    const l = g.node(n.id);
    if (!l || l.x === undefined) continue;
    let b = { x: l.x - l.width / 2, y: l.y - l.height / 2, w: l.width, h: l.height };
    if (clusters.has(n.id)) b = { x: b.x - PAD, y: b.y - PAD_TOP, w: b.w + PAD * 2, h: b.h + PAD + PAD_TOP };
    box.set(n.id, b);
  }

  const nodes = doc.nodes.map((n) => {
    const b = box.get(n.id);
    if (!b) return n;
    const p = n.parent ? box.get(n.parent) : undefined;
    const next: GraphNode = { ...n, pos: { x: Math.round(b.x - (p?.x ?? 0)), y: Math.round(b.y - (p?.y ?? 0)) } };
    if (clusters.has(n.id)) next.size = { w: Math.round(b.w), h: Math.round(b.h) };
    else if (isGroup(doc, n) && !n.size) next.size = { w: 260, h: 160 };
    return next;
  });
  return { ...doc, nodes };
}

/**
 * Layout for kinds whose links join containers, which dagre's clusters cannot
 * express. Each container's contents are laid out on their own, innermost
 * first, and the result is one box in the level above. A link counts at the
 * level where its two ends are in different boxes.
 */
function nestedLayout(doc: GraphDoc, measured: Map<string, Size>): GraphDoc {
  const byId = new Map(doc.nodes.map((n) => [n.id, n]));
  const placed = new Map<string, GraphNode>();

  /** The node at `scope`'s own level that is, or contains, `id`. */
  const at = (scope: string | undefined, id: string): string | undefined => {
    let n = byId.get(id);
    while (n && n.parent !== scope) n = n.parent ? byId.get(n.parent) : undefined;
    return n?.id;
  };

  const layoutScope = (scope: string | undefined): Size => {
    const kids = doc.nodes.filter((n) => n.parent === scope);
    const g = new dagre.graphlib.Graph({ multigraph: true });
    g.setGraph({ rankdir: doc.direction, nodesep: 50, ranksep: 60 });
    for (const n of kids) g.setNode(n.id, { ...sizeOf(n) });
    for (const e of doc.edges) {
      const source = at(scope, e.source);
      const target = at(scope, e.target);
      if (!source || !target || source === target) continue;
      const label = e.label ? { width: e.label.length * 7 + 8, height: 18, labelpos: "c" } : {};
      g.setEdge(source, target, label, e.id);
    }
    dagre.layout(g);
    let right = 0;
    let bottom = 0;
    for (const n of kids) {
      const box = g.node(n.id);
      const pos = { x: Math.round(box.x - box.width / 2) + PAD, y: Math.round(box.y - box.height / 2) + PAD_TOP + 8 };
      placed.set(n.id, { ...n, pos, ...(isGroup(doc, n) ? { size: { w: box.width, h: box.height } } : {}) });
      right = Math.max(right, pos.x + box.width);
      bottom = Math.max(bottom, pos.y + box.height);
    }
    return { width: Math.ceil(right) + PAD, height: Math.ceil(bottom) + PAD };
  };

  const sizeOf = (n: GraphNode): Size => {
    if (!isGroup(doc, n)) return measured.get(n.id) ?? estimateSize(doc, n);
    // The title has to fit on one line as well as the contents below it.
    const title = Math.ceil(n.label.length * 7.5 + (CONTAINER_STEREOTYPE[n.shape]?.length ?? 0) * 6 + 36);
    if (!doc.nodes.some((c) => c.parent === n.id)) return { width: Math.max(180, title), height: 100 };
    const inner = layoutScope(n.id);
    return { width: Math.max(inner.width, title), height: inner.height };
  };

  layoutScope(undefined);
  return { ...doc, nodes: doc.nodes.map((n) => placed.get(n.id) ?? n) };
}

/** Whether any node still needs a position. */
export function needsLayout(doc: GraphDoc): boolean {
  return doc.nodes.some((n) => !n.pos);
}

/**
 * Give unplaced nodes a position. A diagram with no positions at all (fresh
 * from hand-written source) is laid out whole; otherwise the newcomers line up
 * below what is already placed, so typing one node into the source does not
 * rearrange the rest.
 */
export function placeMissing(doc: GraphDoc): GraphDoc {
  if (!needsLayout(doc)) return doc;
  if (doc.nodes.every((n) => !n.pos)) return autoLayout(doc);
  const placed = doc.nodes.filter((n) => n.pos && !n.parent);
  const bottom = Math.max(...placed.map((n) => n.pos!.y + estimateSize(doc, n).height), 0);
  let x = Math.min(...placed.map((n) => n.pos!.x), 0);
  return {
    ...doc,
    nodes: doc.nodes.map((n) => {
      if (n.pos) return n;
      const pos = n.parent ? { x: 24, y: 44 } : { x, y: bottom + 60 };
      if (!n.parent) x += estimateSize(doc, n).width + 40;
      return { ...n, pos };
    }),
  };
}
