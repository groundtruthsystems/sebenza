import { beforeAll, describe, expect, it } from "vitest";
import mermaid from "mermaid";
import { autoLayout, estimateSize, placeMissing } from "./layout";
import { parseDiagram, serializeDiagram } from "./mermaid";
import { canContain, emptyGraph, KIND_SPECS, type GraphDoc, type GraphEdge, type GraphNode } from "./model";
import { absolutePositions, addEdge, addNode, dropTarget, moveNodes, nextLane, setParent, updateEdge, updateNode } from "./ops";
import { diagramProblem, edgeProblem, nodeProblem, UML_LIMITS } from "./uml";

beforeAll(() => mermaid.initialize({ startOnLoad: false, securityLevel: "strict" }));

const LINK = { id: "01JFAKE0000000000000000001", valuesRevision: "a".repeat(40) };
const HOSTILE = [
  'q"uo"te',
  "#quot; #35; #37;",
  "%%{init: {}}%%",
  "«merge» x",
  "a|b]c)d}e",
  "--> x; click a1 call f()",
  "<script>alert(1)</script>",
  "100% #1",
];

const node = (id: string, shape: string, over: Partial<GraphNode> = {}): GraphNode => ({
  id, shape, label: id, attributes: [], methods: [], pos: { x: 10, y: 20 }, ...over,
});
const edge = (i: number, source: string, target: string, rel: string, label = ""): GraphEdge => ({
  id: `e${i}`, source, target, rel, label, sourceCard: "", targetCard: "",
});
const byId = (doc: GraphDoc) => [...doc.nodes].sort((a, b) => a.id.localeCompare(b.id));

function reopen(doc: GraphDoc): GraphDoc {
  const back = parseDiagram(serializeDiagram(doc));
  expect(back.kind).toBe(doc.kind);
  expect(back.doc).not.toBeNull();
  return back.doc as GraphDoc;
}
async function roundTrip(doc: GraphDoc): Promise<string> {
  const src = serializeDiagram(doc);
  await expect(mermaid.parse(src)).resolves.toBeTruthy();
  const back = reopen(doc);
  expect(byId(back)).toEqual(byId(doc));
  expect(back.edges).toEqual(doc.edges);
  expect(back.direction).toBe(doc.direction);
  return src;
}

const PLAIN_ACTIVITY = ["action", "object", "send", "receive", "initial", "final", "flow-final", "merge", "fork", "join", "note"];
const DEPLOYED = ["artifact", "component", "database", "interface", "note"];

describe("activity diagrams as text", () => {
  it("TS-02 keeps every node with its stereotype, properties and link", async () => {
    const rich = { stereotype: "service", properties: ["site: Demo", "ratio: 100% done", "empty: "], component: LINK };
    const doc: GraphDoc = {
      ...emptyGraph("activity"),
      nodes: [
        ...PLAIN_ACTIVITY.map((s, i) => node(`a${i}`, s, { label: `Name ${i}`, ...(["action", "object", "send", "receive"].includes(s) ? rich : {}) })),
        node("d1", "decision", { label: "«merge» x" }),
        node("d2", "decision", { label: "" }),
      ],
    };
    const src = await roundTrip(doc);
    for (const word of PLAIN_ACTIVITY) expect(src).toMatch(new RegExp(`"«${word}(, service)?» Name`));
    expect(src).toContain('d1{"#171;merge#187; x"}');
    expect(src).not.toMatch(/element .*%/);
  });

  it("TS-03 keeps flows and awkward guards", async () => {
    const guards = ["[approved]", ...HOSTILE];
    const doc: GraphDoc = {
      ...emptyGraph("activity"),
      nodes: [node("a", "action"), node("b", "action"), node("n", "note")],
      edges: [
        ...guards.flatMap((g, i) => [edge(i * 2 + 1, "a", "b", "control", g), edge(i * 2 + 2, "b", "a", "object", g)]),
        edge(guards.length * 2 + 1, "a", "b", "object"),
        edge(guards.length * 2 + 2, "n", "a", "anchor"),
      ],
    };
    const src = await roundTrip(doc);
    expect(src).toContain('a -->|"[approved]"| b');
    expect(src).toContain('b -.->|"«object» [approved]"| a');
    expect(src).toContain("n -.- a");
  });

  it.each(["TB", "LR"] as const)("TS-04 keeps %s lanes and who is in them", async (direction) => {
    const src = await roundTrip({
      ...emptyGraph("activity"),
      direction,
      nodes: [
        node("l1", "swimlane", { label: "Sangoma", size: { w: 240, h: 400 }, component: LINK, properties: ["role: healer"] }),
        node("a1", "action", { parent: "l1" }),
        node("l2", "swimlane", { size: { w: 240, h: 400 } }),
      ],
    });
    expect(src).toContain(`flowchart ${direction}`);
    expect(src).toContain('subgraph l1 ["«swimlane» Sangoma"]');
    expect(src).toContain("%% sebenza:format 1");
  });
});

describe("deployment diagrams as text", () => {
  it("TS-05 keeps nesting, properties, links and awkward names", async () => {
    const box = { size: { w: 300, h: 200 } };
    await roundTrip({
      ...emptyGraph("deployment"),
      nodes: [
        node("n1", "node", { ...box, label: 'PBX "main" #1 100%', stereotype: "a#b%\"c\"", properties: ["site: Demo"], component: LINK }),
        node("n2", "device", { ...box, parent: "n1" }),
        node("n3", "environment", { ...box, parent: "n2" }),
        ...DEPLOYED.map((s, i) => node(`c${i}`, s, { parent: ["n1", "n2", "n3"][i % 3], label: HOSTILE[i], ...(s === "note" ? {} : { stereotype: "x" }) })),
      ],
    });
  });

  it("TS-06 keeps paths, deploy and use links", async () => {
    const rels = ["path", "deploy", "use"];
    const src = await roundTrip({
      ...emptyGraph("deployment"),
      nodes: [node("a", "node"), node("b", "artifact")],
      edges: rels.flatMap((r, i) => [edge(i * 2 + 1, "a", "b", r), edge(i * 2 + 2, "b", "a", r, "SIP/TLS #1")]),
    });
    expect(src).toContain("a --- b");
    expect(src).toContain('b ---|"SIP/TLS #35;1"| a');
    expect(src).toContain('a -.->|"«deploy»"| b');
    expect(src).toContain('a -.->|"«use»"| b');
  });
});

describe("containment", () => {
  const allowed = (kind: "activity" | "deployment", parent: string) =>
    KIND_SPECS[kind].shapes.map((s) => s.value).filter((s) => canContain(kind, parent, s));

  it("lets lanes hold everything but lanes, and nodes hold each other", () => {
    expect(allowed("activity", "swimlane")).toEqual(KIND_SPECS.activity.shapes.map((s) => s.value).filter((s) => s !== "swimlane"));
    for (const p of ["node", "device", "environment"]) expect(allowed("deployment", p)).toEqual(KIND_SPECS.deployment.shapes.map((s) => s.value));
    expect(allowed("deployment", "artifact")).toEqual([]);
  });

  it("TS-07 refuses a lane in a lane by add, drag, inspector and parser", () => {
    const doc: GraphDoc = {
      ...emptyGraph("activity"),
      nodes: [node("l1", "swimlane", { size: { w: 240, h: 400 } }), node("l2", "swimlane", { pos: { x: 300, y: 0 }, size: { w: 240, h: 400 } })],
    };
    expect(addNode(doc, "swimlane", { x: 0, y: 0 }, "l1").doc).toBe(doc);
    expect(setParent(doc, "l2", "l1").doc).toBe(doc);
    expect(dropTarget(doc, "l2", { x: 100, y: 100 })).toBeUndefined();
    const nested = 'flowchart TB\n  %% sebenza:kind activity\n  subgraph a ["«swimlane» A"]\n    subgraph b ["«swimlane» B"]\n    end\n  end';
    expect(parseDiagram(nested)).toEqual({ kind: "activity", doc: null });
  });

  it("TS-10 moves an action between lanes, and a lane with its contents", () => {
    let doc: GraphDoc = {
      ...emptyGraph("activity"),
      nodes: [
        node("l1", "swimlane", { pos: { x: 0, y: 0 }, size: { w: 200, h: 400 } }),
        node("l2", "swimlane", { pos: { x: 200, y: 0 }, size: { w: 200, h: 400 } }),
        node("a1", "action", { parent: "l1", pos: { x: 30, y: 60 } }),
      ],
    };
    expect(dropTarget(doc, "a1", { x: 260, y: 90 })).toBe("l2");
    expect(dropTarget(doc, "a1", { x: 900, y: 90 })).toBeUndefined();
    doc = setParent(doc, "a1", "l2").doc;
    expect(doc.nodes[2].parent).toBe("l2");
    const before = absolutePositions(doc).get("a1")!;
    doc = moveNodes(doc, new Map([["l2", { x: 500, y: 50 }]]));
    expect(absolutePositions(doc).get("a1")).toEqual({ x: before.x + 300, y: before.y + 50 });
  });

  it("drops into the innermost node under the pointer", () => {
    const doc: GraphDoc = {
      ...emptyGraph("deployment"),
      nodes: [
        node("in", "device", { parent: "out", pos: { x: 20, y: 40 }, size: { w: 200, h: 200 } }),
        node("out", "node", { pos: { x: 0, y: 0 }, size: { w: 400, h: 400 } }),
        node("x", "artifact", { pos: { x: 900, y: 0 } }),
      ],
    };
    expect(dropTarget(doc, "x", { x: 100, y: 100 })).toBe("in");
    expect(dropTarget(doc, "x", { x: 350, y: 350 })).toBe("out");
    expect(dropTarget(doc, "out", { x: 100, y: 100 })).toBeUndefined();
  });

  it("puts a new lane beside the last one", () => {
    const one: GraphDoc = { ...emptyGraph("activity"), nodes: [node("l1", "swimlane", { pos: { x: 5, y: 7 }, size: { w: 200, h: 500 } })] };
    expect(nextLane(one)).toEqual({ pos: { x: 205, y: 7 }, size: { w: 240, h: 500 } });
    expect(nextLane({ ...one, direction: "LR" })).toEqual({ pos: { x: 5, y: 507 }, size: { w: 200, h: 160 } });
    expect(nextLane(emptyGraph("activity"))).toBeNull();
  });
});

describe("adding and connecting", () => {
  it("TS-12 gives two initial and two final nodes their own ids", () => {
    let doc = emptyGraph("activity");
    for (const s of ["initial", "initial", "final", "final"]) doc = addNode(doc, s, { x: 0, y: 0 }).doc;
    expect(new Set(doc.nodes.map((n) => n.id)).size).toBe(4);
  });

  it("joins a note with a plain line, which carries no label", () => {
    let doc: GraphDoc = { ...emptyGraph("activity"), nodes: [node("a", "action"), node("n", "note")] };
    doc = addEdge(doc, "a", "n").doc;
    expect(doc.edges[0].rel).toBe("anchor");
    doc = { ...doc, edges: [edge(1, "a", "a", "control", "x")] };
    expect(updateEdge(doc, "e1", { rel: "anchor" }).edges[0].label).toBe("");
  });
});

describe("limits", () => {
  const long = (n: number) => "x".repeat(n);
  const full = Array.from({ length: UML_LIMITS.properties }, (_, i) => `${String(i).padStart(2, "0")}${long(38)}: ${long(200)}`);

  it("TS-71 keeps values at each limit and refuses one more", async () => {
    const doc: GraphDoc = {
      ...emptyGraph("activity"),
      nodes: [node("a", "action", { label: long(120), stereotype: long(40), properties: full }), node("n", "note", { label: long(500) })],
      edges: [edge(1, "a", "a", "control", long(500))],
    };
    expect(diagramProblem(doc)).toBeNull();
    await roundTrip(doc);
    const a = doc.nodes[0];
    for (const bad of [
      { label: long(121) }, { stereotype: long(41) }, { stereotype: "a,b" }, { stereotype: "«a" }, { label: "a\nb" },
      { properties: [...full, "k: v"] }, { properties: [`${long(41)}: v`] }, { properties: [`k: ${long(201)}`] },
      { properties: ["no separator"] }, { properties: ["a: 1", "a: 2"] }, { properties: ["__proto__: 1"] },
      { properties: ["constructor: 1"] }, { properties: ["prototype: 1"] }, { properties: ["a: b\nc"] },
    ]) {
      expect(nodeProblem({ ...a, ...bad }), JSON.stringify(bad).slice(0, 60)).not.toBeNull();
    }
    expect(nodeProblem({ ...doc.nodes[1], label: long(501) })).not.toBeNull();
    expect(edgeProblem({ ...doc.edges[0], label: long(501) })).not.toBeNull();
  });

  it("counts characters, not UTF-16 units", () => {
    expect(nodeProblem(node("a", "action", { label: "𝒳".repeat(120) }))).toBeNull();
  });
});

const head = "flowchart TB\n  %% sebenza:kind activity\n  %% sebenza:format 1\n";
const body = '  a("«action» A")';

describe("text the canvas cannot keep", () => {
  it.each([
    ["unknown key", `${head}${body}\n  %% sebenza:colour red`],
    ["unknown shape", `${head}  a>"«action» A"]`],
    ["unknown type word", `${head}  a("«task» A")`],
    ["missing type word", `${head}  a("A")`],
    ["implicit node", `${head}${body}\n  a --> b`],
    ["shape and type disagree", `${head}  a["«action» A"]`],
    ["type of the other kind", `${head}  a["«artifact» A"]`],
    ["typed diamond", `${head}  a{"«action» A"}`],
    ["two stereotypes", `${head}  a("«action, x, y» A")`],
    ["unknown kind", `flowchart TB\n  %% sebenza:kind network\n${body}`],
    ["kind given twice", `${head}  %% sebenza:kind deployment\n${body}`],
    ["BT", `${head.replace("TB", "BT")}${body}`],
    ["RL", `${head.replace("TB", "RL")}${body}`],
    ["newer format", `${head.replace("format 1", "format 2")}${body}`],
    ["bad element JSON", `${head}${body}\n  %% sebenza:element a {nope`],
    ["bad layout JSON", `${head}${body}\n  %% sebenza:layout {"a":["x",1]}`],
    ["unknown element field", `${head}${body}\n  %% sebenza:element a {"colour":"red"}`],
    ["bad component id", `${head}${body}\n  %% sebenza:element a {"component":{"id":"../x","valuesRevision":"${"a".repeat(40)}"}}`],
    ["over-limit element", `${head}${body}\n  %% sebenza:element a {"properties":["k: ${"x".repeat(201)}"]}`],
    ["prototype property", `${head}${body}\n  %% sebenza:element a {"properties":["__proto__: x"]}`],
    ["prototype field", `${head}${body}\n  %% sebenza:element a {"__proto__":{"x":1}}`],
    ["unlabelled dotted arrow", `${head}${body}\n  a -.-> a`],
    ["thick arrow", `${head}${body}\n  a ==> a`],
    ["labelled note line", `${head}${body}\n  a -.-|"x"| a`],
    ["plain comment", `${head}${body}\n  %% remember this`],
  ])("TS-18 opens as source: %s", (_name, src) => {
    expect(parseDiagram(src).doc).toBeNull();
  });

  it("opens the same text without the fault", () => {
    expect(parseDiagram(head + body).doc).not.toBeNull();
  });

  it.each([
    ["class", "classDiagram\n  class A"],
    ["flowchart", "flowchart TB\n  a"],
    ["usecase", "flowchart TB\n  %% sebenza:kind usecase\n  a([\"A\"])"],
    ["state", "stateDiagram-v2\n  state \"A\" as A"],
    ["er", "erDiagram\n  A {\n    int id\n  }"],
    ["sequence", "sequenceDiagram\n  participant A"],
  ])("TS-19 opens %s as source when it has unknown sebenza lines", (kind, src) => {
    expect(parseDiagram(src)).toMatchObject({ kind, doc: expect.anything() });
    for (const line of ["%% sebenza:theme dark", "%% sebenza:kind network", "%% sebenza:format 1", '%% sebenza:element a {"properties":["a: b"]}']) {
      expect(parseDiagram(`${src}\n  ${line}`).doc, line).toBeNull();
    }
  });

  it("TS-20 ignores lines about elements that are not there", () => {
    const doc = parseDiagram(`${head}${body}\n  %% sebenza:element gone {"properties":["a: b"]}`).doc as GraphDoc;
    expect(doc.nodes).toHaveLength(1);
    expect(serializeDiagram(doc)).not.toContain("gone");
  });
});

describe("hostile text", () => {
  it("TS-61, TS-67 writes one statement per element, which Mermaid accepts", async () => {
    for (const kind of ["activity", "deployment"] as const) {
      const spec = KIND_SPECS[kind];
      for (const evil of [...HOSTILE, 'x"]\nclick a call f()\n%%{init: {"securityLevel":"loose"}}%%; y']) {
        const doc: GraphDoc = {
          ...emptyGraph(kind),
          nodes: spec.shapes.map((s, i) => node(`x${i}`, s.value, { label: evil, stereotype: evil.replace(/[«»,\n]/g, "").slice(0, 40), properties: [`k: ${evil.replace(/\n/g, " ")}`] })),
          edges: spec.rels.map((r, i) => edge(i + 1, "x1", "x2", r.value, r.value === "anchor" ? "" : evil)),
        };
        const src = serializeDiagram(doc);
        expect(src).not.toMatch(/^\s*(click|%%\{)/m);
        expect(src.replace(/%% sebenza:/g, "")).not.toContain("%");
        const groups = spec.shapes.filter((s) => spec.groupShapes.includes(s.value)).length;
        expect(src.split("\n")).toHaveLength(3 + spec.shapes.length + groups + spec.rels.length + 1 + spec.shapes.length);
        await expect(mermaid.parse(src)).resolves.toBeTruthy();
      }
    }
  });

  it("keeps an element whose id is a prototype name, polluting nothing", () => {
    const doc = parseDiagram(`${head}  constructor("«action» A")\n  __proto__("«action» B")\n  %% sebenza:layout {"__proto__":[1,2],"constructor":[3,4]}`).doc as GraphDoc;
    expect(doc.nodes.map((n) => n.pos)).toEqual([{ x: 3, y: 4 }, { x: 1, y: 2 }]);
    expect(byId(reopen(doc))).toEqual(byId(doc));
    expect(({} as Record<string, unknown>)[0]).toBeUndefined();
  });
});

interface Box { id: string; x: number; y: number; w: number; h: number }
function boxes(doc: GraphDoc): Box[] {
  const abs = absolutePositions(doc);
  return doc.nodes.map((n) => {
    const s = n.size ? { width: n.size.w, height: n.size.h } : estimateSize(doc, n);
    return { id: n.id, ...abs.get(n.id)!, w: s.width, h: s.height };
  });
}
const overlap = (a: Box, b: Box) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const inside = (a: Box, b: Box) => a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h;

function expectTidy(doc: GraphDoc) {
  const all = new Map(boxes(doc).map((b) => [b.id, b]));
  for (const a of doc.nodes) {
    if (a.parent) expect(inside(all.get(a.id)!, all.get(a.parent)!), `${a.id} in ${a.parent}`).toBe(true);
    for (const b of doc.nodes) {
      if (a.id < b.id && a.parent === b.parent) expect(overlap(all.get(a.id)!, all.get(b.id)!), `${a.id} over ${b.id}`).toBe(false);
    }
  }
}

describe("layout", () => {
  const lanes = (direction: "TB" | "LR"): GraphDoc => ({
    ...emptyGraph("activity"),
    direction,
    nodes: [
      ...["l1", "l2", "l3"].map((id) => node(id, "swimlane", { pos: undefined })),
      node("s", "initial", { parent: "l1", pos: undefined }),
      ...["a", "b", "c", "d"].map((id) => node(id, "action", { parent: "l1", pos: undefined, label: `Do ${id} with a longer name` })),
      ...["e", "f"].map((id) => node(id, "action", { parent: "l2", pos: undefined })),
      node("k", "fork", { parent: "l2", pos: undefined }),
      node("loose", "note", { pos: undefined }),
    ],
    edges: [
      ...["a", "b", "c", "e", "f"].map((t, i) => edge(i + 1, "s", t, "control")),
      edge(6, "a", "d", "control"),
      edge(7, "e", "k", "control"),
      edge(8, "l1", "a", "control"),
    ],
  });

  it.each(["TB", "LR"] as const)("TS-11 keeps %s elements apart and in their lanes", (direction) => {
    const out = autoLayout(lanes(direction));
    expectTidy(out);
    const laneBoxes = boxes(out).filter((b) => /^l\d$/.test(b.id));
    const [along, length] = direction === "TB" ? (["y", "h"] as const) : (["x", "w"] as const);
    expect(new Set(laneBoxes.map((b) => `${b[along]}:${b[length]}`)).size).toBe(1);
    const abs = absolutePositions(out);
    expect(abs.get("d")![along]).toBeGreaterThan(abs.get("a")![along]);
  });

  it("keeps the order the lanes are already in", () => {
    const doc = autoLayout(lanes("TB"));
    const moved = moveNodes(doc, new Map([["l1", { x: 5000, y: 0 }]]));
    const abs = absolutePositions(autoLayout(moved));
    expect(abs.get("l1")!.x).toBeGreaterThan(abs.get("l3")!.x);
  });

  it.each(["TB", "LR"] as const)("nests deployment nodes without overlap in %s", (direction) => {
    const p = { pos: undefined };
    expectTidy(autoLayout({
      ...emptyGraph("deployment"),
      direction,
      nodes: [
        ...["n1", "n2", "n3"].map((id) => node(id, "node", p)),
        node("d1", "device", { ...p, parent: "n1" }),
        node("e1", "environment", { ...p, parent: "d1" }),
        node("e2", "environment", { ...p, parent: "d1" }),
        ...["x", "y"].map((id) => node(id, "artifact", { ...p, parent: "e1" })),
        node("z", "component", { ...p, parent: "n2" }),
      ],
      edges: [edge(1, "x", "z", "use"), edge(2, "n1", "n2", "path"), edge(3, "x", "y", "deploy"), edge(4, "e1", "e2", "path")],
    }));
  });

  it("lays out a hand-written diagram that has no positions", () => {
    const doc = placeMissing(parseDiagram(`${head}  subgraph l ["«swimlane» L"]\n    a("«action» A")\n  end`).doc as GraphDoc);
    expectTidy(doc);
    expect(doc.nodes.every((n) => n.pos)).toBe(true);
  });
});

it("rejects nothing the operations themselves produce", () => {
  for (const kind of ["activity", "deployment"] as const) {
    let doc = emptyGraph(kind);
    for (const s of KIND_SPECS[kind].shapes) doc = addNode(doc, s.value, { x: 0, y: 0 }).doc;
    expect(diagramProblem(doc)).toBeNull();
    expect(byId(reopen(doc))).toEqual(byId(doc));
    expect(updateNode(doc, doc.nodes[0].id, { stereotype: "s" }).doc.nodes[0].stereotype).toBe("s");
  }
});
