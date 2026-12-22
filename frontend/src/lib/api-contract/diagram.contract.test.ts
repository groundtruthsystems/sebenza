// TS-62: the ts-rest contract and the api.ts wrappers match the daemon's
// diagram and note-history routes: every new route has an entry with the
// server's method and path, the dry-run body is exactly `{xml,
// replaces_note_id?}`, and the snake_case history shapes and `{error, code}`
// refusals the Rust routes emit parse.
import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { apiContract, apiPaths } from "./contract";
import {
  DeletedNotesSchema,
  NoteRefusalSchema,
  NoteVersionBodySchema,
  NoteVersionsSchema,
  ValidateDiagramRequestSchema,
} from "./schemas";

const read = (file: string) => {
  try {
    return readFileSync(resolve(process.cwd(), "../crates/sebenza-server/src", file), "utf8");
  } catch {
    return "";
  }
};
const SERVER = read("server.rs");
// The daemon's routes moved into one enumerable table, as `r(METHOD, "path", ...)`.
const TABLE = read("route_table.rs");

/** The axum path of `route`, written the way ts-rest writes it. */
const tsRestPath = (axum: string) => axum.replace(/\{(\w+)\}/g, ":$1");

/** `[method, path]` for each handler the server mounts on `path`. */
function serverRoutes(path: string): [string, string][] {
  const table = [...TABLE.matchAll(/\br\(\s*(GET|POST|PUT|PATCH|DELETE),\s*"([^"]+)"/g)]
    .filter((m) => m[2] === path)
    .map((m): [string, string] => [m[1], tsRestPath(path)]);
  if (table.length) return table;
  const at = SERVER.indexOf(`"${path}"`);
  expect(at, `the server mounts ${path}`).toBeGreaterThan(-1);
  const block = SERVER.slice(at, SERVER.indexOf(".route(", at));
  return [...block.matchAll(/\b(get|post|put|delete)\(crate::inbox_routes::/g)].map((m) => [
    m[1].toUpperCase(),
    tsRestPath(path),
  ]);
}

const NEW_ROUTES: Record<string, string> = {
  validateInboxDiagram: "/api/inbox/{id}/notes/diagram/validate",
  fetchInboxNoteVersions: "/api/inbox/{id}/notes/{nid}/versions",
  fetchInboxNoteVersion: "/api/inbox/{id}/notes/{nid}/versions/{n}",
  fetchInboxDeletedNotes: "/api/inbox/{id}/deleted-notes",
};

const version = {
  version: 1,
  generation: 0,
  note_hash: "da39a3ee5e6b4b0d3255bfef95601890afd80709",
  sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
  at: "2026-12-11T10:00:00Z",
  author: "operator",
  caller: "dashboard",
  bytes: 812,
  kind: "replaced",
  duplicate: false,
  withheld: false,
};

describe("diagram and note-history routes", () => {
  it("has a contract entry with the server's method and path for every new route", () => {
    const routes = apiContract as unknown as Record<string, { method: string; path: string }>;
    for (const [name, axum] of Object.entries(NEW_ROUTES)) {
      const [[method, path]] = serverRoutes(axum);
      expect(routes[name], name).toBeDefined();
      expect([routes[name].method, routes[name].path], name).toEqual([method, path]);
      expect((apiPaths as Record<string, string>)[name]).toBe(path);
    }
  });

  it("takes exactly {xml, replaces_note_id?} on the dry-run", () => {
    expect(ValidateDiagramRequestSchema.parse({ xml: "<x/>" })).toEqual({ xml: "<x/>" });
    expect(ValidateDiagramRequestSchema.parse({ xml: "<x/>", replaces_note_id: "dg1" })).toEqual({
      xml: "<x/>",
      replaces_note_id: "dg1",
    });
    expect(ValidateDiagramRequestSchema.safeParse({ xml: "<x/>", replacesNoteId: "dg1" }).success).toBe(false);
    expect(ValidateDiagramRequestSchema.safeParse({ xml: "<x/>", encoding: "base64" }).success).toBe(false);
    expect(ValidateDiagramRequestSchema.safeParse({}).success).toBe(false);
  });

  it("parses the snake_case version list, version body and deleted notes", () => {
    expect(NoteVersionsSchema.parse([version, { ...version, version: 2, kind: "deleted", caller: null }])).toHaveLength(2);
    const body = NoteVersionBodySchema.parse({
      ...version,
      note_id: "dg1",
      note_type: "diagram",
      title: "Flow",
      body: "<bpmn:definitions/>",
    });
    expect(body.note_type).toBe("diagram");
    expect(NoteVersionBodySchema.parse({ ...version, withheld: true, note_id: "n1", note_type: "general", title: "[withheld]", body: null }).body).toBeNull();
    expect(
      DeletedNotesSchema.parse([{ note_id: "dg1", generation: 0, title: "Flow", deleted_at: "2026-12-11T10:00:00Z" }])[0].note_id,
    ).toBe("dg1");
  });

  it("parses the write refusals: schema reasons and a sensitive hit", () => {
    const schema = NoteRefusalSchema.parse({
      error: "the diagram does not validate",
      code: "schema_invalid",
      reasons: ["line 3: BPMNDI: element 'Bounds' missing"],
    });
    expect(schema.reasons).toHaveLength(1);
    const sensitive = NoteRefusalSchema.parse({
      error: "the note's body looks like it contains sensitive content (aws_key); the operator must confirm it",
      code: "sensitive_content",
      category: "secret",
      location: "body line 4",
      findings: [{ category: "secret", kind: "aws_key", location: "body line 4" }],
      noteId: "dg1",
    });
    expect([sensitive.category, sensitive.location]).toEqual(["secret", "body line 4"]);
  });
});

// The api.ts wrappers, against a stubbed fetch.
type Call = { url: string; method: string; headers: Record<string, string>; body: unknown };

function stubFetch(answer: (call: Call) => { status: number; body: unknown }): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: string | URL | Request, init?: RequestInit) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      const headers = Object.fromEntries(new Headers(init?.headers).entries());
      const text = typeof init?.body === "string" ? init.body : undefined;
      const call = { url, method: init?.method ?? "GET", headers, body: text ? JSON.parse(text) : undefined };
      const { status, body } = url.endsWith("/api/operator/session")
        ? { status: 200, body: { token: "op-token", expiresAt: 9_999_999_999 } }
        : answer(call);
      if (!url.endsWith("/api/operator/session")) calls.push(call);
      return new Response(status === 204 ? null : JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json" },
      });
    }),
  );
  return calls;
}

async function freshApi(): Promise<typeof import("../api")> {
  window.history.replaceState({}, "", "/proj/");
  vi.resetModules();
  window.__SEBENZA_CONTROL_TOKEN__ = "ctl-token";
  return import("../api");
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
  delete window.__SEBENZA_CONTROL_TOKEN__;
});

describe("api.ts diagram wrappers", () => {
  it("dry-runs with exactly {xml} and the control token", async () => {
    const calls = stubFetch(() => ({ status: 200, body: { ok: true } }));
    const api = await freshApi();
    expect(await api.validateInboxDiagram("01D", "<x/>")).toEqual({ kind: "ok" });
    expect(calls).toHaveLength(1);
    expect(calls[0].method).toBe("POST");
    expect(calls[0].url).toBe("/api/inbox/01D/notes/diagram/validate");
    expect(calls[0].body).toEqual({ xml: "<x/>" });
    expect(calls[0].headers.authorization).toBe("Bearer ctl-token");
  });

  it("dry-runs a replacement with exactly {xml, replaces_note_id}", async () => {
    const calls = stubFetch(() => ({ status: 200, body: { ok: true } }));
    const api = await freshApi();
    await api.validateInboxDiagram("01D", "<x/>", "dg1");
    expect(calls[0].body).toEqual({ xml: "<x/>", replaces_note_id: "dg1" });
  });

  it("returns a dry-run refusal with its code and reasons", async () => {
    stubFetch(() => ({
      status: 422,
      body: { error: "bad", code: "di_missing", reasons: [] },
    }));
    const api = await freshApi();
    const out = await api.validateInboxDiagram("01D", "<x/>");
    expect(out).toEqual({ kind: "refused", refusal: { error: "bad", code: "di_missing", reasons: [] } });
  });

  it("throws a typed refusal from a note write, keeping the server's message", async () => {
    stubFetch(() => ({
      status: 422,
      body: { error: "looks sensitive", code: "sensitive_content", category: "secret", location: "body line 4" },
    }));
    const api = await freshApi();
    const err = await api.addInboxNote("01D", { type: "diagram", title: "Flow", body: "<x/>" }, "lh").catch((e) => e);
    expect(err).toBeInstanceOf(api.NoteRefused);
    expect(err.message).toBe("looks sensitive");
    expect([err.status, err.refusal.code, err.refusal.category, err.refusal.location]).toEqual([
      422,
      "sensitive_content",
      "secret",
      "body line 4",
    ]);
  });

  it("lists a note's versions and the deleted notes with the operator token", async () => {
    const calls = stubFetch((call) =>
      call.url.includes("/deleted-notes")
        ? { status: 200, body: [{ note_id: "dg1", generation: 0, title: "Flow", deleted_at: "t" }] }
        : { status: 200, body: [version] },
    );
    const api = await freshApi();
    expect((await api.fetchInboxNoteVersions("01D", "dg1"))[0].note_hash).toBe(version.note_hash);
    await api.fetchInboxNoteVersions("01D", "dg1", 2);
    expect((await api.fetchInboxDeletedNotes("01D"))[0].title).toBe("Flow");
    expect(calls.map((c) => [c.method, c.url])).toEqual([
      ["GET", "/api/inbox/01D/notes/dg1/versions"],
      ["GET", "/api/inbox/01D/notes/dg1/versions?generation=2"],
      ["GET", "/api/inbox/01D/deleted-notes"],
    ]);
    expect(calls.map((c) => c.headers.authorization)).toEqual(Array(3).fill("Bearer op-token"));
  });

  it("fetches one version body with the operator token", async () => {
    const calls = stubFetch(() => ({
      status: 200,
      body: { ...version, note_id: "dg1", note_type: "diagram", title: "Flow", body: "<x/>" },
    }));
    const api = await freshApi();
    const v = await api.fetchInboxNoteVersion("01D", "dg1", 1);
    expect(v.body).toBe("<x/>");
    expect(calls[0].url).toBe("/api/inbox/01D/notes/dg1/versions/1");
    expect(calls[0].headers.authorization).toBe("Bearer op-token");
  });
});
