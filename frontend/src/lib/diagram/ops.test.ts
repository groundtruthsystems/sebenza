import { describe, expect, it } from "vitest";
import { emptyGraph, type GraphDoc } from "./model";
import { absolutePositions, addEdge, addNode, deleteItems, dropTarget, reverseEdge, setParent, updateNode } from "./ops";
import { serializeDiagram } from "./mermaid";

const at = { x: 0, y: 0 };

describe("graph ops", () => {
  it("names classes uniquely and re-keys them on rename", () => {
    let doc = emptyGraph("class");
    let a: string, b: string;
    ({ doc, id: a } = addNode(doc, "class", at));
    ({ doc, id: b } = addNode(doc, "class", at));
    expect([a, b]).toEqual(["Class", "Class2"]);
    ({ doc } = addEdge(doc, b, a));
    let renamed: string;
    ({ doc, id: renamed } = updateNode(doc, a, { label: "Order line" }));
    expect(renamed).toBe("Order_line");
    expect(doc.edges[0].target).toBe("Order_line");
    expect(doc.nodes[0]).toMatchObject({ id: "Order_line", label: "Order_line" });
    // A rename onto an existing name is made unique, not merged.
    ({ id: renamed } = updateNode(doc, b, { label: "Order_line" }));
    expect(renamed).toBe("Order_line2");
  });

  it("keeps flowchart ids stable when the label changes", () => {
    let doc = emptyGraph("flowchart");
    let id: string;
    ({ doc, id } = addNode(doc, "process", at));
    const next = updateNode(doc, id, { label: "Anything at all" });
    expect(next.id).toBe(id);
    expect(next.doc.nodes[0].label).toBe("Anything at all");
  });

  it("allows one initial state per scope", () => {
    let doc = emptyGraph("state");
    let first: string, second: string;
    ({ doc, id: first } = addNode(doc, "start", at));
    ({ doc, id: second } = addNode(doc, "start", at));
    expect(first).toBe(second);
    expect(doc.nodes).toHaveLength(1);
  });

  it("re-keys an initial state moved into a composite", () => {
    let doc = emptyGraph("state");
    let c: string, s: string, t: string;
    ({ doc, id: c } = addNode(doc, "composite", { x: 100, y: 100 }));
    ({ doc, id: s } = addNode(doc, "start", { x: 150, y: 150 }));
    ({ doc, id: t } = addNode(doc, "state", { x: 300, y: 300 }));
    ({ doc } = addEdge(doc, s, t));
    let moved: string;
    ({ doc, id: moved } = setParent(doc, s, c));
    expect(moved).toBe("s1__start");
    expect(doc.nodes.find((n) => n.id === moved)).toMatchObject({ parent: c, pos: { x: 50, y: 50 } });
    expect(doc.edges[0].source).toBe(moved);
  });

  it("will not nest a group inside its own child", () => {
    let doc = emptyGraph("flowchart");
    let outer: string, inner: string;
    ({ doc, id: outer } = addNode(doc, "subgraph", at));
    ({ doc, id: inner } = addNode(doc, "subgraph", at, outer));
    expect(setParent(doc, outer, inner).doc).toBe(doc);
  });

  it("deleting a group keeps its children, in place, at the level above", () => {
    const doc: GraphDoc = {
      kind: "flowchart",
      direction: "TB",
      nodes: [
        { id: "g", shape: "subgraph", label: "G", attributes: [], methods: [], pos: { x: 100, y: 50 } },
        { id: "a", shape: "process", label: "A", attributes: [], methods: [], parent: "g", pos: { x: 10, y: 10 } },
      ],
      edges: [{ id: "e1", source: "a", target: "g", rel: "arrow", label: "", sourceCard: "", targetCard: "" }],
    };
    const next = deleteItems(doc, ["g"]);
    expect(next.nodes).toEqual([{ ...doc.nodes[1], parent: undefined, pos: { x: 110, y: 60 } }]);
    expect(next.edges).toEqual([]);
  });

  it("reverses an edge with its multiplicities", () => {
    let doc = emptyGraph("class");
    ({ doc } = addNode(doc, "class", at));
    ({ doc } = addNode(doc, "class", at));
    let e: string;
    ({ doc, id: e } = addEdge(doc, "Class", "Class2"));
    doc = { ...doc, edges: [{ ...doc.edges[0], sourceCard: "1", targetCard: "*" }] };
    expect(reverseEdge(doc, e).edges[0]).toMatchObject({ source: "Class2", target: "Class", sourceCard: "*", targetCard: "1" });
  });

  it("gives new ER relationships a valid default", () => {
    let doc = emptyGraph("er");
    ({ doc } = addNode(doc, "entity", at));
    ({ doc } = addNode(doc, "entity", at));
    ({ doc } = addEdge(doc, "ENTITY", "ENTITY2"));
    expect(serializeDiagram(doc)).toContain('ENTITY ||--o{ ENTITY2 : "has"');
  });
});

describe("deployment containers", () => {
  const build = () => {
    let doc = emptyGraph("deployment");
    let host: string, vm: string, env: string, war: string;
    ({ doc, id: host } = addNode(doc, "node", at));
    ({ doc, id: vm } = addNode(doc, "device", { x: 24, y: 44 }, host));
    ({ doc, id: env } = addNode(doc, "environment", { x: 24, y: 44 }, vm));
    ({ doc, id: war } = addNode(doc, "artifact", { x: 24, y: 44 }, env));
    return { doc, host, vm, env, war };
  };
  const by = (doc: GraphDoc, id: string) => doc.nodes.find((n) => n.id === id)!;

  it("nests containers, each grown to hold what is added to it", () => {
    const { doc, host, vm, env } = build();
    expect(by(doc, env).parent).toBe(vm);
    for (const [outer, inner] of [[host, vm], [vm, env]]) {
      const o = by(doc, outer).size!;
      const i = by(doc, inner);
      expect(i.pos!.x + i.size!.w).toBeLessThan(o.w);
      expect(i.pos!.y + i.size!.h).toBeLessThan(o.h);
    }
  });

  it("refuses a parent that is not a container", () => {
    const { doc, war } = build();
    const { doc: more, id } = addNode(doc, "artifact", at);
    expect(setParent(more, id, war).doc).toBe(more);
    expect(addNode(doc, "artifact", at, war).doc).toBe(doc);
  });

  it("finds the innermost container under a node's centre, never its own contents", () => {
    const { doc, host, vm, env, war } = build();
    const abs = absolutePositions(doc);
    const centreOf = (d: GraphDoc, node: string, w: number, h: number) => {
      const p = absolutePositions(d).get(node)!;
      return { x: p.x + w / 2, y: p.y + h / 2 };
    };
    const inside = { x: abs.get(env)!.x + 10, y: abs.get(env)!.y + 10 };
    const { doc: more, id } = addNode(doc, "artifact", inside);
    expect(dropTarget(more, id, centreOf(more, id, 40, 40))).toBe(env);
    expect(dropTarget(doc, war, centreOf(doc, war, 40, 40))).toBe(env);
    expect(dropTarget(doc, vm, centreOf(doc, vm, by(doc, vm).size!.w, by(doc, vm).size!.h))).toBe(host);
    const { doc: out, id: away } = addNode(doc, "device", { x: 5000, y: 0 });
    expect(dropTarget(out, away, centreOf(out, away, 40, 40))).toBeUndefined();
  });

  it("links with a communication path, or an anchor when a note is involved", () => {
    let { doc } = build();
    const { host, war } = build();
    let memo: string;
    ({ doc, id: memo } = addNode(doc, "note", at));
    ({ doc } = addEdge(doc, host, war));
    ({ doc } = addEdge(doc, memo, war));
    expect(doc.edges.map((x) => x.rel)).toEqual(["path", "anchor"]);
  });

  it("grows the container something is dropped into, and leaves other drops alone", () => {
    let doc = emptyGraph("deployment");
    let small: string, big: string;
    ({ doc, id: small } = addNode(doc, "device", { x: 0, y: 0 }));
    ({ doc, id: big } = addNode(doc, "node", { x: 20, y: 40 }));
    doc = { ...doc, nodes: doc.nodes.map((n) => (n.id === small ? { ...n, size: { w: 200, h: 200 } } : n)) };
    const target = dropTarget(doc, big, { x: 20 + 140, y: 40 + 90 });
    const { doc: next } = setParent(doc, big, target);
    expect(by(next, big).parent).toBe(small);
    expect(by(next, small).size).toEqual({ w: 324, h: 244 });
    expect(setParent(next, big, small).doc).toBe(next);
  });
});

it("does not grow a swimlane, which would cover the next one", () => {
  const lane = addNode(emptyGraph("activity"), "swimlane", at);
  const size = lane.doc.nodes[0].size;
  const { doc } = addNode(lane.doc, "action", { x: 400, y: 900 }, lane.id);
  expect(doc.nodes[0].size).toEqual(size);
});
