import { describe, expect, it } from "vitest";
import type { GraphDoc, GraphNode } from "./model";
import { autoLayout, estimateSize, needsLayout, placeMissing } from "./layout";
import { absolutePositions } from "./ops";

const n = (id: string, shape: string, parent?: string): GraphNode => ({
  id,
  shape,
  label: id,
  attributes: [],
  methods: [],
  parent,
});
const e = (source: string, target: string, i: number) => ({
  id: `e${i}`,
  source,
  target,
  rel: "arrow",
  label: "",
  sourceCard: "",
  targetCard: "",
});

describe("autoLayout", () => {
  it("places every node and ranks edges top to bottom", () => {
    const doc: GraphDoc = {
      kind: "flowchart",
      direction: "TB",
      nodes: [n("a", "process"), n("b", "process"), n("c", "process")],
      edges: [e("a", "b", 1), e("b", "c", 2)],
    };
    expect(needsLayout(doc)).toBe(true);
    const out = autoLayout(doc);
    expect(needsLayout(out)).toBe(false);
    const y = Object.fromEntries(out.nodes.map((x) => [x.id, x.pos!.y]));
    expect(y.a).toBeLessThan(y.b);
    expect(y.b).toBeLessThan(y.c);
  });

  it("ranks left to right when asked", () => {
    const doc: GraphDoc = {
      kind: "flowchart",
      direction: "LR",
      nodes: [n("a", "process"), n("b", "process")],
      edges: [e("a", "b", 1)],
    };
    const [a, b] = autoLayout(doc).nodes;
    expect(a.pos!.x).toBeLessThan(b.pos!.x);
  });

  it("sizes a group around its children, with child positions relative to it", () => {
    const doc: GraphDoc = {
      kind: "flowchart",
      direction: "TB",
      nodes: [n("g", "subgraph"), n("a", "process", "g"), n("b", "process", "g"), n("c", "process")],
      // An edge onto the group itself must not break the layout.
      edges: [e("a", "b", 1), e("c", "g", 2)],
    };
    const out = autoLayout(doc);
    const g = out.nodes.find((x) => x.id === "g")!;
    const a = out.nodes.find((x) => x.id === "a")!;
    expect(g.size!.w).toBeGreaterThan(100);
    expect(a.pos!.x).toBeGreaterThanOrEqual(0);
    expect(a.pos!.y).toBeGreaterThan(0);
    expect(a.pos!.x).toBeLessThan(g.size!.w);
  });

  it("gives an empty group a default size", () => {
    const doc: GraphDoc = { kind: "usecase", direction: "LR", nodes: [n("b", "boundary")], edges: [] };
    expect(autoLayout(doc).nodes[0].size).toEqual({ w: 260, h: 160 });
  });
});

describe("placeMissing", () => {
  it("places only the newcomers when the rest already have positions", () => {
    const doc: GraphDoc = {
      kind: "flowchart",
      direction: "TB",
      nodes: [{ ...n("a", "process"), pos: { x: 300, y: 100 } }, n("b", "process")],
      edges: [],
    };
    const out = placeMissing(doc);
    expect(out.nodes[0].pos).toEqual({ x: 300, y: 100 });
    expect(out.nodes[1].pos!.y).toBeGreaterThan(148);
  });

  it("leaves a fully placed diagram untouched", () => {
    const doc: GraphDoc = { kind: "flowchart", direction: "TB", nodes: [{ ...n("a", "process"), pos: { x: 1, y: 2 } }], edges: [] };
    expect(placeMissing(doc)).toBe(doc);
  });
});

describe("deployment layout", () => {
  const doc = (direction: "TB" | "LR"): GraphDoc => ({
    kind: "deployment",
    direction,
    nodes: [
      n("web", "node"), n("wd", "device", "web"), n("we", "environment", "wd"), n("w1", "artifact", "we"), n("w2", "artifact", "we"),
      n("app", "node"), n("a1", "component", "app"), n("empty", "device", "app"),
      n("data", "node"), n("db", "database", "data"), n("memo", "note"),
    ],
    // Every path ends on a container, or crosses out of one.
    edges: [e("web", "app", 1), e("a1", "data", 2), e("w1", "wd", 3), e("memo", "web", 4)],
  });

  const boxes = (out: GraphDoc) => {
    const abs = absolutePositions(out);
    return out.nodes.map((x) => {
      const s = estimateSize(out, x);
      return { id: x.id, parent: x.parent, ...abs.get(x.id)!, w: s.width, h: s.height };
    });
  };

  it.each(["TB", "LR"] as const)("nests without overlaps and follows links between containers (%s)", (direction) => {
    const out = autoLayout(doc(direction));
    const all = boxes(out);
    const get = (id: string) => all.find((b) => b.id === id)!;
    for (const b of all) {
      if (b.parent) {
        const p = get(b.parent);
        expect(b.x >= p.x && b.y > p.y && b.x + b.w <= p.x + p.w && b.y + b.h <= p.y + p.h, `${b.id} in ${p.id}`).toBe(true);
      }
      for (const c of all) {
        if (c.id <= b.id || c.parent !== b.parent) continue;
        const apart = b.x + b.w <= c.x || c.x + c.w <= b.x || b.y + b.h <= c.y || c.y + c.h <= b.y;
        expect(apart, `${b.id} clear of ${c.id}`).toBe(true);
      }
    }
    const axis = direction === "TB" ? "y" : "x";
    expect(get("web")[axis]).toBeLessThan(get("app")[axis]);
    expect(get("app")[axis]).toBeLessThan(get("data")[axis]);
  });

  it("makes a container wide enough for its title", () => {
    const label = "Clinical document processing runtime";
    const out = autoLayout({ kind: "deployment", direction: "TB", nodes: [{ ...n("a", "environment"), label }, n("b", "artifact", "a")], edges: [] });
    expect(out.nodes[0].size!.w).toBeGreaterThan(label.length * 7 + 120);
  });
});
