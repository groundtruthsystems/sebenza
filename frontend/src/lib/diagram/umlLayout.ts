import dagre from "@dagrejs/dagre";
import { isGroup, type GraphDoc, type GraphNode, type Point } from "./model";
import type { Size } from "./layout";

/**
 * Layouts for the UML kinds. Dagre's own clusters neither stay side by side,
 * as swimlanes must, nor leave room for nested borders, so dagre only ranks
 * plain boxes here and these functions place the containers around them.
 */

type SizeOf = (n: GraphNode) => Size;
interface Link {
  source: string;
  target: string;
  /** Room for its text between the boxes. */
  room?: Size;
}
/** A box's centre, as dagre reports it. */
type Placed = Point & Size;

/** Room inside a container, and for its title. */
const PAD = 24;
const TITLE = 50;
const GAP = 30;
const MIN_LANE = 200;
const MIN_LENGTH = 300;

function rank(direction: GraphDoc["direction"], sizes: Map<string, Size>, links: Link[]): Map<string, Placed> {
  const g = new dagre.graphlib.Graph({ multigraph: true });
  g.setGraph({ rankdir: direction, nodesep: 50, ranksep: 60 });
  g.setDefaultEdgeLabel(() => ({}));
  for (const [id, s] of sizes) g.setNode(id, { ...s });
  links.forEach((l, i) => {
    if (l.source !== l.target && sizes.has(l.source) && sizes.has(l.target)) {
      g.setEdge(l.source, l.target, l.room ? { ...l.room, labelpos: "c" } : {}, `${i}`);
    }
  });
  dagre.layout(g);
  return new Map([...sizes.keys()].map((id) => [id, g.node(id) as Placed]));
}

const round = (p: Point): Point => ({ x: Math.round(p.x), y: Math.round(p.y) });

// --- swimlanes --------------------------------------------------------------

/** One lane, or the strip for elements outside every lane. */
interface Band {
  lane?: GraphNode;
  members: GraphNode[];
}

/**
 * Keep dagre's order along the flow and give every lane its own strip across
 * it: vertical lanes when the flow runs down, horizontal when it runs right.
 */
export function layoutLanes(doc: GraphDoc, sizeOf: SizeOf): GraphDoc {
  const down = doc.direction === "TB";
  const elements = doc.nodes.filter((n) => n.shape !== "swimlane");
  const placed = rank(doc.direction, new Map(elements.map((n) => [n.id, sizeOf(n)])), doc.edges);
  const along = (p: Placed) => (down ? { at: p.y, size: p.height } : { at: p.x, size: p.width });
  const across = (p: Placed) => (down ? { at: p.x, size: p.width } : { at: p.y, size: p.height });

  const length = Math.max(MIN_LENGTH, ...[...placed.values()].map((p) => along(p).at + along(p).size / 2 + TITLE + PAD));
  const out = new Map<string, GraphNode>();
  let offset = 0;
  for (const { lane, members } of bands(doc, elements, down)) {
    const rows = rowsOf(members, placed, (p) => along(p).at, (p) => across(p).at);
    const extent = (row: GraphNode[]) => row.reduce((sum, n) => sum + across(placed.get(n.id)!).size, GAP * (row.length - 1));
    const inner = Math.max(MIN_LANE - 2 * PAD, ...rows.map(extent));
    // Horizontal lanes carry their title at the start of the flow, so neither
    // direction needs title room across it.
    const start = lane ? 0 : offset + (offset ? GAP : 0);
    for (const row of rows) {
      let cursor = start + PAD + (inner - extent(row)) / 2;
      for (const n of row) {
        const p = placed.get(n.id)!;
        const a = along(p).at - along(p).size / 2 + TITLE;
        out.set(n.id, { ...n, pos: round(down ? { x: cursor, y: a } : { x: a, y: cursor }) });
        cursor += across(p).size + GAP;
      }
    }
    if (!lane) continue;
    const width = Math.ceil(inner + 2 * PAD);
    const size = down ? { w: width, h: Math.ceil(length) } : { w: Math.ceil(length), h: width };
    out.set(lane.id, { ...lane, pos: down ? { x: offset, y: 0 } : { x: 0, y: offset }, size });
    offset += width;
  }
  return { ...doc, nodes: doc.nodes.map((n) => out.get(n.id) ?? n) };
}

/** Lanes in the order they are drawn now, then whatever is outside them. */
function bands(doc: GraphDoc, elements: GraphNode[], down: boolean): Band[] {
  const lanes = doc.nodes.filter((n) => n.shape === "swimlane");
  if (lanes.every((l) => l.pos)) lanes.sort((a, b) => (down ? a.pos!.x - b.pos!.x : a.pos!.y - b.pos!.y));
  const ids = new Set(lanes.map((l) => l.id));
  const loose = elements.filter((n) => !n.parent || !ids.has(n.parent));
  const held = lanes.map((lane) => ({ lane, members: elements.filter((n) => n.parent === lane.id) }));
  return loose.length ? [...held, { members: loose }] : held;
}

/** Members sharing a dagre rank (the same centre along the flow), in its order. */
function rowsOf(
  members: GraphNode[],
  placed: Map<string, Placed>,
  rankOf: (p: Placed) => number,
  orderOf: (p: Placed) => number,
): GraphNode[][] {
  const rows = new Map<number, GraphNode[]>();
  for (const n of members) {
    const key = Math.round(rankOf(placed.get(n.id)!));
    rows.set(key, [...(rows.get(key) ?? []), n]);
  }
  return [...rows.values()].map((row) => row.sort((a, b) => orderOf(placed.get(a.id)!) - orderOf(placed.get(b.id)!)));
}

// --- nested nodes -----------------------------------------------------------

/** Lay each container out by itself, innermost first, then treat it as a box. */
export function layoutNested(doc: GraphDoc, sizeOf: SizeOf): GraphDoc {
  const out = new Map<string, GraphNode>();
  const ids = new Set(doc.nodes.map((n) => n.id));
  const parentOf = new Map(doc.nodes.map((n) => [n.id, n.parent && ids.has(n.parent) ? n.parent : undefined]));

  const place = (scope: string | undefined): Size => {
    const members = doc.nodes.filter((n) => parentOf.get(n.id) === scope);
    const sizes = new Map(members.map((n) => [n.id, isGroup(doc, n) ? containerSize(n) : sizeOf(n)]));
    const placed = rank(doc.direction, sizes, linksWithin(doc, scope, parentOf));
    const origin = scope === undefined ? { x: 0, y: 0 } : { x: PAD, y: TITLE };
    let size = { width: 0, height: 0 };
    for (const n of members) {
      const p = placed.get(n.id)!;
      const pos = round({ x: origin.x + p.x - p.width / 2, y: origin.y + p.y - p.height / 2 });
      out.set(n.id, { ...n, pos, ...(isGroup(doc, n) ? { size: { w: p.width, h: p.height } } : {}) });
      size = { width: Math.max(size.width, pos.x + p.width + PAD), height: Math.max(size.height, pos.y + p.height + PAD) };
    }
    return { width: Math.ceil(size.width), height: Math.ceil(size.height) };
  };
  const hasMembers = (id: string) => [...parentOf.values()].includes(id);
  /** Big enough for its contents, and for each line of its title. */
  const containerSize = (n: GraphNode): Size => {
    // The longest type is written "execution environment"; the stereotype follows it.
    const title = Math.max(n.label.length * 7.5, (n.stereotype ? n.stereotype.length + 25 : 0) * 6);
    const inner = hasMembers(n.id) ? place(n.id) : sizeOf(n);
    return { ...inner, width: Math.max(inner.width, Math.ceil(title + 36)) };
  };

  place(undefined);
  return { ...doc, nodes: doc.nodes.map((n) => out.get(n.id) ?? n) };
}

/** Edges as they look from inside `scope`: each end is the member that holds it. */
function linksWithin(doc: GraphDoc, scope: string | undefined, parentOf: Map<string, string | undefined>): Link[] {
  const lift = (id: string): string | null => {
    let at: string | undefined = id;
    for (let i = 0; at !== undefined && i <= doc.nodes.length; i++) {
      if (parentOf.get(at) === scope) return at;
      at = parentOf.get(at);
    }
    return null;
  };
  return doc.edges.flatMap((e) => {
    const source = lift(e.source);
    const target = lift(e.target);
    const room = e.label ? { width: e.label.length * 7 + 8, height: 18 } : undefined;
    return source && target ? [{ source, target, room }] : [];
  });
}
