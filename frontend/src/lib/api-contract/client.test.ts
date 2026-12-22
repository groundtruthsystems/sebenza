import { describe, expect, it } from "vitest";
import { ApiResponseError, createApi } from "./client";

function success(body: unknown): { status: number; body: unknown; headers: Headers } {
  return {
    status: 200,
    body,
    headers: new Headers(),
  };
}

describe("createApi", () => {
  it("encodes slash-containing path params before ts-rest interpolates them", async () => {
    const paths: string[] = [];
    const api = createApi("https://example.com", {
      api: async ({ path }) => {
        paths.push(path);
        return success({ ok: true });
      },
    });

    await api.sendWorktreePrompt({
      params: { name: "feature/search" },
      body: { text: "Fix the failing tests" },
    });

    expect(paths).toEqual(["https://example.com/api/worktrees/feature%2Fsearch/send"]);
  });

  it("preserves numeric path params for notification and CI routes", async () => {
    const paths: string[] = [];
    const api = createApi("https://example.com", {
      api: async ({ path }) => {
        paths.push(path);
        if (path.endsWith("/dismiss")) {
          return success({ ok: true });
        }
        return success({ logs: "" });
      },
    });

    await api.dismissNotification({ params: { id: 42 } });
    await api.fetchCiLogs({ params: { runId: 317 } });

    expect(paths).toEqual([
      "https://example.com/api/notifications/42/dismiss",
      "https://example.com/api/ci-logs/317",
    ]);
  });

  it("throws API error messages from json error bodies", async () => {
    const api = createApi("https://example.com", {
      api: async () => ({
        status: 404,
        body: { error: "Not found" },
        headers: new Headers(),
      }),
    });

    await expect(api.dismissNotification({ params: { id: 7 } })).rejects.toThrow("Not found");
  });

  it("throws API error messages from stringified json error bodies", async () => {
    const api = createApi("https://example.com", {
      api: async () => ({
        status: 502,
        body: JSON.stringify({ error: "Gateway unavailable" }),
        headers: new Headers(),
      }),
    });

    await expect(api.fetchCiLogs({ params: { runId: 99 } })).rejects.toThrow("Gateway unavailable");
  });
});

// TS-52: the solution refusals reach callers typed — status and code, not
// only a message — so a closed solution is never mistaken for a conflict.
describe("typed refusals", () => {
  const refusals: [number, string][] = [
    [409, "busy"],
    [409, "solution_closed"],
    [409, "not_accepted"],
    [409, "use_close"],
    [422, "scan_warning"],
  ];
  for (const [status, code] of refusals) {
    it(`surfaces ${status} ${code} with its code`, async () => {
      const api = createApi("", {
        api: async () => ({ status, body: { error: `refused: ${code}`, code }, headers: new Headers() }),
      });
      const err = await api
        .saveInboxDraftBody({ params: { id: "I" }, body: { expectedHash: "h", body: "b" } })
        .catch((e: unknown) => e);
      expect(err).toBeInstanceOf(ApiResponseError);
      expect(err).toMatchObject({ status, code, message: `refused: ${code}` });
    });
  }

  it("keeps the code of a status the route does not declare", async () => {
    const api = createApi("", {
      api: async () => ({ status: 418, body: { error: "teapot", code: "odd" }, headers: new Headers() }),
    });
    const err = await api.fetchProjects().catch((e: unknown) => e);
    expect(err).toMatchObject({ status: 418, code: "odd", message: "teapot" });
  });
});

