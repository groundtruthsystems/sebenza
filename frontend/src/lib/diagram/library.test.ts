import { describe, expect, it } from "vitest";
import type { DiagramLibrary, LibraryComponent } from "../api";
import { componentStatus, copiedValues, isSavable, placedShape, replacedValues, sameNameElsewhere, searchLibrary, typeLabel } from "./library";
import { emptyGraph, type GraphNode } from "./model";
import { addNode, updateNode } from "./ops";
import { parseDiagram, serializeDiagram } from "./mermaid";

const ID = "01JFAKE0000000000000000001";
const rev = (c: string) => c.repeat(40);
const entry = (over: Partial<LibraryComponent> = {}): LibraryComponent => ({
  id: ID, umlType: "swimlane", name: "Sangoma", stereotype: "", description: "Traditional healer", tags: ["people"],
  properties: { site: "Demo" }, createdAt: "", updatedAt: "", revision: rev("a"), valuesRevision: rev("b"), ...over,
});
const library = (entries: LibraryComponent[], unreadable: DiagramLibrary["unreadable"] = []): DiagramLibrary => ({ entries, unreadable });
const node = (over: Partial<GraphNode> = {}): GraphNode => ({
  id: "a1", shape: "swimlane", label: "Sangoma", attributes: [], methods: [], properties: ["site: Demo"],
  component: { id: ID, valuesRevision: rev("b") }, ...over,
});

describe("TS-31 type mapping", () => {
  it.each([
    ["swimlane", "swimlane", "node"],
    ["node", "swimlane", "node"],
    ["device", "swimlane", "device"],
    ["environment", "swimlane", "environment"],
    ["action", "action", null],
    ["object", "object", null],
    ["send", "send", null],
    ["receive", "receive", null],
    ["artifact", null, "artifact"],
    ["component", null, "component"],
    ["database", null, "database"],
    ["interface", null, "interface"],
    ["constructor", null, null],
  ])("places %s as %s on activity and %s on deployment", (type, activity, deployment) => {
    expect(placedShape("activity", type)).toBe(activity);
    expect(placedShape("deployment", type)).toBe(deployment);
  });

  it("marks no update on a mapped copy with a stereotype, saved and reopened", () => {
    const e = entry({ umlType: "device", name: "Tablet", stereotype: "android" });
    const added = addNode(emptyGraph("activity"), placedShape("activity", e.umlType)!, { x: 0, y: 0 });
    const doc = updateNode(added.doc, added.id, copiedValues(e)).doc;
    const back = parseDiagram(serializeDiagram(doc)).doc;
    const copy = (back as typeof doc).nodes[0];
    expect(copy).toMatchObject({ shape: "swimlane", label: "Tablet", stereotype: "android" });
    expect(componentStatus(copy, library([e]))).toBe("current");
  });
});

describe("TS-25 what can be saved", () => {
  it.each(["initial", "final", "flow-final", "decision", "merge", "fork", "join", "note"])("not %s", (shape) => {
    expect(isSavable(shape)).toBe(false);
  });
  it("every library type", () => {
    for (const s of ["swimlane", "action", "object", "send", "receive", "node", "device", "environment", "artifact", "component", "database", "interface"])
      expect(isSavable(s)).toBe(true);
  });
});

describe("component status", () => {
  it("TS-32 ignores description, tags and local edits", () => {
    const changed = entry({ description: "new", tags: ["x"], revision: rev("c") });
    expect(componentStatus(node({ label: "Edited here" }), library([changed]))).toBe("current");
  });
  it("TS-33 marks changed values", () => {
    expect(componentStatus(node(), library([entry({ valuesRevision: rev("d") })]))).toBe("update");
  });
  it("TS-37 and TS-38 tell a deleted entry from an unreadable one", () => {
    expect(componentStatus(node(), library([]))).toBe("unlinked");
    expect(componentStatus(node(), library([], [{ id: ID, reason: "not JSON" }]))).toBe("unavailable");
  });
  it("TS-30 marks nothing without a list, or without a link", () => {
    expect(componentStatus(node(), null)).toBeNull();
    expect(componentStatus(node({ component: undefined }), library([entry()]))).toBeNull();
  });
  it("matches ids whatever their case", () => {
    expect(componentStatus(node({ component: { id: ID.toLowerCase(), valuesRevision: rev("b") } }), library([entry()]))).toBe("current");
  });
});

describe("TS-34 replaced values", () => {
  it("lists every value that would change, local edits included", () => {
    const n = node({ label: "Local", stereotype: "mine", properties: ["site: Old", "room: 4"] });
    expect(replacedValues(n, entry({ stereotype: "", properties: { site: "Demo", floor: "2" } }))).toEqual([
      { field: "Name", from: "Local", to: "Sangoma" },
      { field: "Stereotype", from: "mine", to: "" },
      { field: "site", from: "Old", to: "Demo" },
      { field: "room", from: "4", to: null },
      { field: "floor", from: null, to: "2" },
    ]);
  });
  it("lists nothing when only the order differs", () => {
    expect(replacedValues(node({ properties: ["b: 2", "a: 1"] }), entry({ properties: { a: "1", b: "2" } }))).toEqual([]);
  });
});

describe("TS-28 search", () => {
  const all = [entry(), entry({ id: "2", umlType: "device", name: "Tablet", tags: ["Clinic"] }), entry({ id: "3", umlType: "environment", name: "Server", tags: [] })];
  it.each([
    ["", 3], ["sang", 1], ["CLINIC", 1], ["execution env", 1], ["device tab", 1], ["people device", 0], ["traditional", 0],
  ])("finds %j", (q, n) => expect(searchLibrary(all, q)).toHaveLength(n));

  it("finds the name under another type, ignoring case and spacing", () => {
    expect(sameNameElsewhere(all, "action", "  sangoma ")?.umlType).toBe("swimlane");
    expect(sameNameElsewhere(all, "swimlane", "Sangoma")).toBeUndefined();
    expect(typeLabel("environment")).toMatch(/environment/i);
  });
});
