/** Test-only: the shared diagram routes, over a list held in memory. */
import type { SharedDiagram } from "../../api";
import { fakeDaemon, type Answer, type Call } from "../bpmn/testHarness";

export const UML_BODY = "flowchart LR\n  a[Parcel] --> b[Van]\n";

let made = 0;

export function shared(fields: Partial<SharedDiagram> = {}): SharedDiagram {
  const n = String(++made).padStart(4, "0");
  return {
    id: `01JFAKE000000000000000${n}`,
    type: "uml",
    title: "Dispatch",
    description: "How parcels move",
    tags: ["routes"],
    createdAt: "2026-12-23T00:00:00Z",
    updatedAt: "2026-12-23T00:00:00Z",
    body: UML_BODY,
    revision: `rev${n}`,
    ...fields,
  };
}

export const refused = (status: number, code: string, extra: Record<string, unknown> = {}): Answer => ({
  status,
  body: { error: `refused: ${code}`, code, ...extra },
});

export const SENSITIVE = refused(422, "sensitive_content", {
  category: "likely_secret",
  location: "body line 1",
  findings: [
    { category: "likely_secret", kind: "api_key", location: "body line 1" },
    { category: "likely_phi", kind: "ssn", location: "title line 1" },
  ],
});

const ROOT = "/api/diagrams";

/**
 * A daemon holding `stored`. `before` may answer a call itself; other routes
 * than these answer as an empty dashboard would.
 */
export function fakeSpace(stored: SharedDiagram[], before: (call: Call) => Answer | undefined = () => undefined) {
  let all = [...stored];
  const put = (d: SharedDiagram) => {
    all = [...all.filter((x) => x.id !== d.id), d];
    return d;
  };
  const answer = (call: Call): Answer => {
    const own = before(call);
    if (own) return own;
    const [path, query] = call.url.split("?");
    if (path === `${ROOT}/validate`) return { status: 200, body: { ok: true } };
    if (path !== ROOT && !path.startsWith(`${ROOT}/`)) return { status: 200, body: { solutions: [], projects: [], openRequests: 0 } };
    const { confirmSensitive: _c, expectedRevision, ...fields } = (call.body ?? {}) as Record<string, unknown>;
    if (path === ROOT && call.method === "POST") return { status: 201, body: put(shared(fields)) };
    if (path === ROOT) {
      const entries = all.map(({ body: _b, revision: _r, ...summary }) => summary);
      return { status: 200, body: { entries, unreadable: [] } };
    }
    const found = all.find((d) => path === `${ROOT}/${d.id}`);
    if (!found) return refused(404, "diagram_not_found");
    if (call.method === "GET") return { status: 200, body: found };
    const expected = expectedRevision ?? new URLSearchParams(query).get("expectedRevision");
    if (expected !== found.revision) return refused(409, "stale_revision", { current: found });
    if (call.method === "DELETE") {
      all = all.filter((d) => d !== found);
      return { status: 204, body: null };
    }
    return { status: 200, body: put({ ...found, ...fields, revision: `${found.revision}+` }) };
  };
  const calls = fakeDaemon(answer);
  return {
    calls,
    /** The writes to the shared diagrams so far. */
    writes: () => calls.filter((c) => c.method !== "GET" && c.url.startsWith(ROOT) && !c.url.endsWith("/validate")),
    /** Change or remove a diagram behind the page's back. */
    change: put,
    remove: (id: string) => {
      all = all.filter((d) => d.id !== id);
    },
  };
}
