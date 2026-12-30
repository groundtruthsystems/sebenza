/** Test-only: the remote diagram routes, over a bucket held in memory. */
import type { RemoteDiagram, SharedDiagram } from "../../api";
import type { Answer, Call } from "../bpmn/testHarness";
import { fakeSpace, refused, shared } from "./testSpace";

export const SPACE = "aaaaaaaaaaaaaaaa";
export const BUCKET = "team-diagrams";
export const STATUS_ON = { configured: true, enabled: true, bucket: BUCKET, space: SPACE };
/** The token of the lock with this id. */
export const tokenOf = (lockId: string) => `${SPACE}.${lockId.padEnd(64, "0")}`;
/** Where the page keeps a lock. */
export const lockKey = (id: string) => `sebenza.remoteLock.${id}`;

const ROOT = "/api/remote-diagrams";
const UNLOCKED = { lockState: "unlocked", lockVersion: "v1" } as const;

export function remote(fields: Partial<RemoteDiagram> = {}): RemoteDiagram {
  return { ...shared(), title: "Shipping", ...UNLOCKED, ...fields };
}

/** Another person's lock, taken three hours and five minutes ago. */
export const othersLock = (lockId = "lock-b") => ({
  lockState: "locked" as const,
  lockVersion: "v2",
  lockId,
  lockHolder: "Thandi on desk-7",
  lockStartedAt: new Date(Date.now() - 185 * 60_000).toISOString(),
});

export interface RemoteOptions {
  local?: SharedDiagram[];
  status?: Record<string, unknown>;
  /** Answers a call itself. */
  before?: (call: Call) => Answer | undefined;
}

/** A daemon with a bucket holding `stored`, beside the local diagrams. */
export function fakeRemote(stored: RemoteDiagram[], { local = [], status = STATUS_ON, before }: RemoteOptions = {}) {
  let all = [...stored];
  let locks = 0;
  const put = (d: RemoteDiagram) => {
    all = [...all.filter((x) => x.id !== d.id), d];
    return d;
  };
  const unlock = (d: RemoteDiagram) => {
    const { lockId: _i, lockHolder: _h, lockStartedAt: _s, ...rest } = d;
    return put({ ...rest, ...UNLOCKED });
  };

  const onOne = (call: Call, found: RemoteDiagram, action: string | undefined, query: string): Answer => {
    const body = call.body ?? {};
    const holds = found.lockId !== undefined && call.headers["x-sebenza-lock-token"] === tokenOf(found.lockId);
    if (call.method === "GET") return { status: 200, body: found };
    if (action === "lock" && call.method === "POST") {
      if (found.lockState === "malformed") return refused(409, "lock_malformed");
      const { lockId, lockHolder, lockStartedAt } = found;
      if (lockId) return refused(409, "diagram_locked", { lockId, lockHolder, lockStartedAt });
      const taken = `lock-${++locks}`;
      put({ ...found, ...othersLock(taken), lockHolder: "Me on this-machine" });
      return { status: 200, body: { lockId: taken, token: tokenOf(taken) } };
    }
    if (action === "force-unlock") {
      const same = found.lockId ? body.lockId === found.lockId : body.lockVersion === found.lockVersion;
      if (!same) return refused(409, "lock_changed");
      unlock(found);
      return { status: 200, body: { operationId: "op-1" } };
    }
    if (!holds) return refused(409, "lock_lost");
    if (action === "lock") {
      unlock(found);
      return { status: 204, body: null };
    }
    const expected = body.expectedRevision ?? new URLSearchParams(query).get("expectedRevision");
    if (expected !== found.revision) return refused(409, "stale_revision", { current: found });
    if (call.method === "DELETE") {
      all = all.filter((d) => d !== found);
      return { status: 200, body: { result: "deleted" } };
    }
    const { confirmSensitive: _c, expectedRevision: _r, ...fields } = body;
    return { status: 200, body: put({ ...found, ...fields, revision: `${found.revision}+` }) };
  };

  const answer = (call: Call): Answer | undefined => {
    const own = before?.(call);
    if (own) return own;
    const [path, query = ""] = call.url.split("?");
    if (path === `${ROOT}/status`) return { status: 200, body: status };
    if (path !== ROOT && !path.startsWith(`${ROOT}/`)) return undefined;
    if (call.method === "POST" && (path === ROOT || path === `${ROOT}/copies`)) {
      if (call.headers["x-sebenza-remote-space"] !== SPACE) return refused(409, "remote_space_changed");
      const { confirmSensitive: _c, id, ...fields } = call.body ?? {};
      const source = path === ROOT ? fields : local.find((d) => d.id === id);
      return { status: 201, body: put(remote({ ...source, id: remote().id })) };
    }
    if (path === ROOT) {
      const entries = all.map(({ body: _b, revision: _r, ...summary }) => summary);
      return { status: 200, body: { entries, unreadable: [], truncated: false } };
    }
    const [id, action] = path.slice(ROOT.length + 1).split("/");
    const found = all.find((d) => d.id === id);
    return found ? onOne(call, found, action, query) : refused(404, "diagram_not_found");
  };

  const space = fakeSpace(local, answer);
  return {
    calls: space.calls,
    /** The local writes so far. */
    localWrites: space.writes,
    /** The remote writes so far. */
    writes: () => space.calls.filter((c) => c.method !== "GET" && c.url.startsWith(ROOT)),
    find: (id: string) => all.find((d) => d.id === id),
    change: put,
    remove: (id: string) => {
      all = all.filter((d) => d.id !== id);
    },
  };
}
