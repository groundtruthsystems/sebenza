import { afterEach, describe, expect, it, vi } from "vitest";
import {
  createLibraryComponent,
  deleteLibraryComponent,
  fetchDiagramLibrary,
  LibraryRefused,
  updateLibraryComponent,
} from "../api";
import { fakeDaemon, resetFakeDaemon, type Answer } from "../diagram/bpmn/testHarness";
import { OperatorRequired } from "../operator";
import { apiContract } from "./contract";
import { DiagramLibrarySchema, LibraryRefusalSchema } from "./schemas";

// TS-52: the contract parses what the library routes send.
const entry = {
  id: "01JFAKE0000000000000000001",
  umlType: "swimlane",
  name: "Sangoma",
  stereotype: "",
  description: "",
  tags: ["people"],
  properties: { site: "Demo" },
  createdAt: "2026-12-22T00:00:00Z",
  updatedAt: "2026-12-22T00:00:00Z",
  revision: "a".repeat(40),
  valuesRevision: "b".repeat(40),
};
const input = { umlType: "swimlane", name: "Sangoma" };

afterEach(() => {
  resetFakeDaemon();
  vi.restoreAllMocks();
});

describe("diagram library contract (TS-52)", () => {
  it("parses a listing and each refusal", () => {
    expect(DiagramLibrarySchema.parse({ entries: [{ ...entry, duplicateName: true }], unreadable: [{ id: "x", reason: "not JSON" }] }).entries[0].properties.site).toBe("Demo");
    expect(LibraryRefusalSchema.parse({ error: "stale", code: "stale_revision", current: entry }).current?.name).toBe("Sangoma");
    expect(LibraryRefusalSchema.parse({ error: "taken", code: "name_taken", existing: entry }).existing?.id).toBe(entry.id);
    expect(LibraryRefusalSchema.parse({ error: "phi", code: "sensitive_content", findings: [{ category: "likely_phi", kind: "ssn", location: "description line 1" }] }).findings).toHaveLength(1);
  });

  it("lists every refusal the design's route table names", () => {
    const { createLibraryComponent: post, updateLibraryComponent: put, deleteLibraryComponent: del, fetchLibraryComponent: get } = apiContract;
    expect(Object.keys(post.responses)).toEqual(expect.arrayContaining(["201", "400", "401", "403", "409", "413", "422"]));
    expect(Object.keys(put.responses)).toEqual(expect.arrayContaining(["200", "404", "409"]));
    expect(Object.keys(del.responses)).toEqual(expect.arrayContaining(["204", "404", "409"]));
    expect(Object.keys(get.responses)).toEqual(expect.arrayContaining(["200", "400", "404"]));
  });

  it("reads without the operator token and writes with it", async () => {
    const calls = fakeDaemon((c): Answer => {
      if (c.method === "GET") return { status: 200, body: { entries: [entry], unreadable: [] } };
      if (c.method === "DELETE") return { status: 204, body: null };
      return { status: c.method === "POST" ? 201 : 200, body: entry };
    });
    expect((await fetchDiagramLibrary()).entries).toEqual([entry]);
    expect(await createLibraryComponent(input)).toEqual(entry);
    await updateLibraryComponent(entry.id, input, entry.revision);
    await deleteLibraryComponent(entry.id, entry.revision);
    expect(calls.map((c) => [c.method, c.url])).toEqual([
      ["GET", "/api/diagram-library"],
      ["POST", "/api/diagram-library"],
      ["PUT", `/api/diagram-library/${entry.id}`],
      ["DELETE", `/api/diagram-library/${entry.id}?expectedRevision=${entry.revision}`],
    ]);
    expect(calls[0].headers.authorization).not.toBe("Bearer op-token");
    expect(calls.slice(1).map((c) => c.headers.authorization)).toEqual(Array(3).fill("Bearer op-token"));
    expect(calls[2].body).toEqual({ ...input, expectedRevision: entry.revision });
  });

  it("throws the daemon's refusal, and asks for the operator when there is none", async () => {
    fakeDaemon(() => ({ status: 409, body: { error: "taken", code: "name_taken", existing: entry } }));
    const err = await createLibraryComponent(input).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(LibraryRefused);
    expect((err as LibraryRefused).refusal.existing).toEqual(entry);
    resetFakeDaemon();
    fakeDaemon(() => ({ status: 201, body: entry }), { operator: false });
    await expect(createLibraryComponent(input)).rejects.toBeInstanceOf(OperatorRequired);
  });

  it("signs in again once when a restarted daemon voids the token", async () => {
    let first = true;
    const calls = fakeDaemon(() => {
      const status = first ? 401 : 201;
      first = false;
      return { status, body: first ? {} : entry };
    });
    await createLibraryComponent(input);
    expect(calls).toHaveLength(2);
  });
});
