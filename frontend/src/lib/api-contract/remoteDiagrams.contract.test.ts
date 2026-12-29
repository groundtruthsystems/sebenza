import { afterEach, describe, expect, it, vi } from "vitest";
import {
  copyDiagramToRemote,
  createRemoteDiagram,
  deleteRemoteDiagram,
  fetchRemoteDiagram,
  fetchRemoteDiagrams,
  fetchRemoteDiagramStatus,
  forceUnlockRemoteDiagram,
  lockRemoteDiagram,
  releaseRemoteDiagram,
  RemoteDiagramRefused,
  updateRemoteDiagram,
} from "../api";
import { fakeDaemon, resetFakeDaemon, type Answer } from "../diagram/bpmn/testHarness";
import { OperatorRequired } from "../operator";
import { apiContract } from "./contract";
import {
  RemoteDiagramRefusalSchema,
  RemoteDiagramSchema,
  RemoteDiagramsSchema,
  RemoteDiagramStatusSchema,
} from "./schemas";

// TS-62: the contract parses what the remote diagram routes send.
const ROOT = "/api/remote-diagrams";
const summary = {
  id: "01JFAKE0000000000000000001",
  type: "uml" as const,
  title: "Dispatch",
  description: "",
  tags: ["routes"],
  createdAt: "2026-12-28T00:00:00Z",
  updatedAt: "2026-12-28T00:00:00Z",
  lockState: "unlocked" as const,
  lockVersion: "17.3",
};
const holder = { lockId: "01JFAKE000000000000000LOCK", lockHolder: "Alex (desk)", lockStartedAt: "2026-12-28T01:00:00Z" };
const diagram = { ...summary, body: "flowchart LR\n  a --> b\n", revision: "a".repeat(40) };
const locked = { ...diagram, ...holder, lockState: "locked" as const };
const input = { type: "uml" as const, title: "Dispatch", body: diagram.body };
const ready = { configured: true, enabled: true, bucket: "team", space: "0123456789abcdef" };
const token = "0123456789abcdef.secret";

/** Every refusal the routes can send, with its status. */
const refusals: Array<[number, string]> = [
  [400, "bad_request"],
  [401, ""],
  [403, "operator_required"],
  [404, "diagram_not_found"],
  [409, "diagram_locked"],
  [409, "lock_changed"],
  [409, "lock_lost"],
  [409, "lock_malformed"],
  [409, "lock_required"],
  [409, "remote_bucket_not_private"],
  [409, "remote_not_configured"],
  [409, "remote_space_changed"],
  [409, "space_full"],
  [409, "stale_revision"],
  [413, "too_large"],
  [422, "diagram_unusable"],
  [422, "invalid_diagram"],
  [422, "sensitive_content"],
  [500, "diagrams_unavailable"],
  [502, "remote_access_denied"],
  [503, "audit_unavailable"],
  [503, "remote_privacy_unverified"],
  [503, "remote_unavailable"],
  [504, "remote_outcome_unknown"],
];

afterEach(() => {
  resetFakeDaemon();
  vi.restoreAllMocks();
});

const failure = (call: Promise<unknown>) => call.then(() => expect.fail("it succeeded"), (e: unknown) => e);

describe("remote diagram contract (TS-62)", () => {
  it("parses each status, listing and diagram", () => {
    const off = { configured: true, enabled: false, reason: "remote_not_configured", message: "fix it" };
    for (const status of [ready, off]) expect(RemoteDiagramStatusSchema.parse(status)).toEqual(status);
    const { body: _body, revision: _revision, ...entry } = locked;
    const damaged = { ...summary, lockState: "malformed" as const };
    const listing = { entries: [summary, entry, damaged], unreadable: [{ id: "x", reason: "is not valid JSON" }], truncated: true };
    expect(RemoteDiagramsSchema.parse(listing)).toEqual(listing);
    for (const one of [diagram, locked]) expect(RemoteDiagramSchema.parse(one)).toEqual(one);
  });

  it("parses the refusals that carry data", () => {
    const { revision, body, ...rest } = diagram;
    const { lockState: _state, lockVersion: _version, ...plain } = rest;
    const stale = { error: "stale", code: "stale_revision", current: { ...plain, revision, body } };
    const taken = { error: "locked", code: "diagram_locked", ...holder };
    for (const refusal of [stale, taken]) expect(RemoteDiagramRefusalSchema.parse(refusal)).toEqual(refusal);
  });

  it("lists every status the routes send", () => {
    const { fetchRemoteDiagram: get, fetchRemoteDiagrams: list, createRemoteDiagram: create, copyDiagramToRemote: copy } = apiContract;
    const { updateRemoteDiagram: put, deleteRemoteDiagram: del, lockRemoteDiagram: lock } = apiContract;
    const { releaseRemoteDiagram: release, forceUnlockRemoteDiagram: unlock } = apiContract;
    const statuses = [...new Set(refusals.map(([status]) => String(status)))];
    for (const [route, success] of [
      [get, "200"], [list, "200"], [create, "201"], [copy, "201"], [put, "200"],
      [del, "200"], [lock, "200"], [release, "204"], [unlock, "200"],
    ] as const) {
      expect(Object.keys(route.responses)).toEqual(expect.arrayContaining([success, ...statuses]));
    }
  });

  it("keeps the code of every refusal", async () => {
    for (const [status, code] of refusals) {
      if (status === 401 || code === "operator_required") continue;
      fakeDaemon(() => ({ status, body: { error: "refused", code } }));
      for (const call of [fetchRemoteDiagram(diagram.id), fetchRemoteDiagrams(), lockRemoteDiagram(diagram.id)]) {
        const refused = await failure(call);
        expect(refused).toBeInstanceOf(RemoteDiagramRefused);
        expect((refused as RemoteDiagramRefused).refusal.code).toBe(code);
        expect((refused as RemoteDiagramRefused).status).toBe(status);
      }
      resetFakeDaemon();
    }
  });

  it("sends the lock token and the space as headers, never in a URL", async () => {
    const calls = fakeDaemon((c): Answer => {
      const answer = answers[`${c.method} ${c.url.replace(diagram.id, ":id").split("?")[0]}`];
      return { status: answer[0], body: answer[1] };
    });
    const answers: Record<string, [number, unknown]> = {
      [`GET ${ROOT}/status`]: [200, ready],
      [`GET ${ROOT}`]: [200, { entries: [summary], unreadable: [], truncated: false }],
      [`GET ${ROOT}/:id`]: [200, diagram],
      [`POST ${ROOT}`]: [201, diagram],
      [`POST ${ROOT}/copies`]: [201, diagram],
      [`PUT ${ROOT}/:id`]: [200, locked],
      [`DELETE ${ROOT}/:id`]: [200, { result: "gone" }],
      [`POST ${ROOT}/:id/lock`]: [200, { lockId: holder.lockId, token }],
      [`DELETE ${ROOT}/:id/lock`]: [204, null],
      [`POST ${ROOT}/:id/force-unlock`]: [200, { operationId: "op" }],
    };
    expect(await fetchRemoteDiagramStatus()).toEqual(ready);
    expect((await fetchRemoteDiagrams()).entries).toEqual([summary]);
    expect(await fetchRemoteDiagram(diagram.id)).toEqual(diagram);
    expect(await createRemoteDiagram(input, ready.space)).toEqual(diagram);
    expect(await copyDiagramToRemote("local", ready.space, true)).toEqual(diagram);
    expect(await lockRemoteDiagram(diagram.id)).toEqual({ lockId: holder.lockId, token });
    expect(await updateRemoteDiagram(diagram.id, input, diagram.revision, token)).toEqual(locked);
    expect(await deleteRemoteDiagram(diagram.id, diagram.revision, token)).toBe("gone");
    await releaseRemoteDiagram(diagram.id, token);
    await forceUnlockRemoteDiagram(diagram.id, { lockId: holder.lockId });

    const [reads, writes] = [calls.slice(0, 3), calls.slice(3)];
    for (const c of reads) expect(c.headers.authorization).toBeUndefined();
    for (const c of writes) expect(c.headers.authorization).toBe("Bearer op-token");
    for (const c of calls) expect(c.url).not.toContain("secret");
    const sending = (name: string) => calls.filter((c) => c.headers[name]).map((c) => `${c.method} ${c.url.split("?")[0]}`);
    expect(sending("x-sebenza-remote-space")).toEqual([`POST ${ROOT}`, `POST ${ROOT}/copies`]);
    const one = `${ROOT}/${diagram.id}`;
    expect(sending("x-sebenza-lock-token")).toEqual([`PUT ${one}`, `DELETE ${one}`, `DELETE ${one}/lock`]);
    expect(writes[1].body).toEqual({ id: "local", confirmSensitive: true });
    expect(writes[3].body).toEqual({ ...input, expectedRevision: diagram.revision });
  });

  it("asks for the operator when there is none", async () => {
    fakeDaemon(() => ({ status: 200, body: {} }), { operator: false });
    expect(await failure(lockRemoteDiagram(diagram.id))).toBeInstanceOf(OperatorRequired);
  });
});
