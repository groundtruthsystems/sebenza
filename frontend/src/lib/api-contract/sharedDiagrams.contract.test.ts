import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createSharedDiagram,
  deleteSharedDiagram,
  fetchSharedDiagram,
  fetchSharedDiagrams,
  SharedDiagramRefused,
  updateSharedDiagram,
  validateSharedDiagram,
} from "../api";
import { fakeDaemon, resetFakeDaemon, type Answer } from "../diagram/bpmn/testHarness";
import { OperatorRequired } from "../operator";
import { apiContract } from "./contract";
import { SharedDiagramRefusalSchema, SharedDiagramSchema, SharedDiagramsSchema } from "./schemas";

// TS-43: the contract parses what the shared diagram routes send.
const summary = {
  id: "01JFAKE0000000000000000001",
  type: "uml" as const,
  title: "Dispatch",
  description: "",
  tags: ["routes"],
  createdAt: "2026-12-23T00:00:00Z",
  updatedAt: "2026-12-23T00:00:00Z",
};
const diagram = { ...summary, body: "flowchart LR\n  a --> b\n", revision: "a".repeat(40) };
const input = { type: "uml" as const, title: "Dispatch", body: diagram.body };

afterEach(() => {
  resetFakeDaemon();
  vi.restoreAllMocks();
});

describe("shared diagram contract (TS-43)", () => {
  it("parses a listing, a diagram and each refusal", () => {
    const listing = { entries: [summary], unreadable: [{ id: "x", reason: "is not valid JSON" }] };
    expect(SharedDiagramsSchema.parse(listing)).toEqual(listing);
    expect(SharedDiagramSchema.parse(diagram)).toEqual(diagram);
    expect(SharedDiagramRefusalSchema.parse({ error: "stale", code: "stale_revision", current: diagram }).current).toEqual(diagram);
    expect(SharedDiagramRefusalSchema.parse({ error: "bad", code: "invalid_diagram", field: "title" }).field).toBe("title");
  });

  it("lists every status the routes send", () => {
    const { createSharedDiagram: post, updateSharedDiagram: put, deleteSharedDiagram: del, fetchSharedDiagram: get, validateSharedDiagram: check } = apiContract;
    const writes = ["400", "401", "403", "409", "413", "422", "500"];
    expect(Object.keys(post.responses)).toEqual(expect.arrayContaining(["201", ...writes]));
    expect(Object.keys(put.responses)).toEqual(expect.arrayContaining(["200", "404", ...writes]));
    expect(Object.keys(del.responses)).toEqual(expect.arrayContaining(["204", "404", "409"]));
    expect(Object.keys(get.responses)).toEqual(expect.arrayContaining(["200", "400", "403", "404"]));
    expect(Object.keys(check.responses)).toEqual(expect.arrayContaining(["200", "401", "413", "422"]));
  });

  it("reads and checks without the operator token, and writes with it", async () => {
    const calls = fakeDaemon((c): Answer => {
      if (c.url.endsWith("/validate")) return { status: 200, body: { ok: true } };
      if (c.method === "GET") return { status: 200, body: c.url === "/api/diagrams" ? { entries: [summary], unreadable: [] } : diagram };
      if (c.method === "DELETE") return { status: 204, body: null };
      return { status: c.method === "POST" ? 201 : 200, body: diagram };
    });
    expect((await fetchSharedDiagrams()).entries).toEqual([summary]);
    expect(await fetchSharedDiagram(diagram.id)).toEqual(diagram);
    expect(await validateSharedDiagram("<x/>")).toEqual({ kind: "ok" });
    expect(await createSharedDiagram(input)).toEqual(diagram);
    await updateSharedDiagram(diagram.id, input, diagram.revision);
    await deleteSharedDiagram(diagram.id, diagram.revision);
    expect(calls.map((c) => [c.method, c.url])).toEqual([
      ["GET", "/api/diagrams"],
      ["GET", `/api/diagrams/${diagram.id}`],
      ["POST", "/api/diagrams/validate"],
      ["POST", "/api/diagrams"],
      ["PUT", `/api/diagrams/${diagram.id}`],
      ["DELETE", `/api/diagrams/${diagram.id}?expectedRevision=${diagram.revision}`],
    ]);
    for (const c of calls.slice(0, 3)) expect(c.headers.authorization).not.toBe("Bearer op-token");
    for (const c of calls.slice(3)) expect(c.headers.authorization).toBe("Bearer op-token");
    expect(calls[4].body).toEqual({ ...input, expectedRevision: diagram.revision });
  });

  it("throws the daemon's refusal with its code, on reads too", async () => {
    fakeDaemon((c) => ({
      status: c.method === "GET" ? 404 : 409,
      body: c.method === "GET" ? { error: "gone", code: "diagram_not_found" } : { error: "stale", code: "stale_revision", current: diagram },
    }));
    const read = await fetchSharedDiagram(diagram.id).catch((e: unknown) => e);
    expect((read as SharedDiagramRefused).refusal.code).toBe("diagram_not_found");
    const write = await updateSharedDiagram(diagram.id, input, "old").catch((e: unknown) => e);
    expect(write).toBeInstanceOf(SharedDiagramRefused);
    expect((write as SharedDiagramRefused).refusal.current).toEqual(diagram);
  });

  it("asks for the operator when there is none", async () => {
    fakeDaemon(() => ({ status: 201, body: diagram }), { operator: false });
    await expect(createSharedDiagram(input)).rejects.toBeInstanceOf(OperatorRequired);
  });
});
