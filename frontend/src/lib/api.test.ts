import { afterEach, describe, expect, it, vi } from "vitest";

/**
 * `apiBase` is derived from `window.location.pathname` at module load, so each
 * case sets the URL and re-imports `api.ts` fresh. Regression guard for the
 * notifications SSE + file-upload calls, which must be scoped under the active
 * project's `/<prefix>` like every other request — otherwise they fall through
 * to the hub and get `index.html` back instead of the real endpoint.
 */
async function loadApiAt(pathname: string): Promise<typeof import("./api")> {
  window.history.replaceState({}, "", pathname);
  vi.resetModules();
  return import("./api");
}

afterEach(() => {
  vi.resetModules();
  vi.unstubAllGlobals();
});

describe("project-prefixed network calls", () => {
  it("derives apiBase from the first path segment", async () => {
    expect((await loadApiAt("/myproject/")).apiBase).toBe("/myproject");
    expect((await loadApiAt("/")).apiBase).toBe("");
  });

  it("subscribeNotifications opens the SSE stream under the active prefix", async () => {
    const urls: string[] = [];
    class MockEventSource {
      constructor(url: string) {
        urls.push(url);
      }
      addEventListener(): void {}
      close(): void {}
    }
    vi.stubGlobal("EventSource", MockEventSource);

    const api = await loadApiAt("/myproject/");
    api.subscribeNotifications(
      () => {},
      () => {},
    );

    expect(urls).toEqual(["/myproject/api/notifications/stream"]);
  });

  it("uploadFiles posts under the active prefix", async () => {
    const fetchMock = vi.fn(async () => ({
      ok: true,
      status: 200,
      json: async () => ({ uploaded: [], dir: "x" }),
    }));
    vi.stubGlobal("fetch", fetchMock);

    const api = await loadApiAt("/myproject/");
    await api.uploadFiles("feat/x", [new File(["a"], "a.txt")]);

    expect(fetchMock).toHaveBeenCalledWith(
      "/myproject/api/worktrees/feat%2Fx/upload",
      expect.objectContaining({ method: "POST" }),
    );
  });
});

function jsonResponse(body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status: 200,
    headers: { "content-type": "application/json" },
  });
}

function urlOf(input: string | URL | Request): string {
  if (typeof input === "string") return input;
  if (input instanceof URL) return input.href;
  return input.url;
}

async function bodyOf(
  input: string | URL | Request,
  init?: RequestInit,
): Promise<string> {
  if (typeof init?.body === "string") return init.body;
  if (input instanceof Request) return input.text();
  return "";
}

describe("createWorktreeAgentTab", () => {
  it("posts the chosen agent to the agent-tabs route under the active prefix", async () => {
    const seen: { url: string; method: string; body: string }[] = [];
    const fetchMock = vi.fn(
      async (input: string | URL | Request, init?: RequestInit) => {
        seen.push({
          url: urlOf(input),
          method:
            init?.method ?? (input instanceof Request ? input.method : "GET"),
          body: await bodyOf(input, init),
        });
        // The contract declares 201 for tab creation, not 200.
        return new Response(
          JSON.stringify({
            tab: {
              tabId: "agent-codex-1",
              kind: "agent",
              label: "Codex",
              seq: 1,
              sessionId: null,
              agent: "codex",
              createdAt: "2026-01-01T00:00:00Z",
            },
          }),
          { status: 201, headers: { "content-type": "application/json" } },
        );
      },
    );
    vi.stubGlobal("fetch", fetchMock);

    const api = await loadApiAt("/myproject/");
    const tab = await api.createWorktreeAgentTab("feat/x", "codex");

    expect(seen).toHaveLength(1);
    // Branch names contain slashes, so the path segment must be encoded.
    expect(seen[0].url).toContain(
      "/myproject/api/worktrees/feat%2Fx/agent-tabs",
    );
    expect(seen[0].method).toBe("POST");
    expect(JSON.parse(seen[0].body)).toEqual({ agent: "codex" });
    expect(tab.kind).toBe("agent");
    expect(tab.agent).toBe("codex");
  });
});

describe("setUpProject", () => {
  it("returns the prefix immediately when the repo is already a project", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () =>
        jsonResponse({
          initializing: false,
          path: "/repo/y",
          project: { prefix: "y", name: "Y", path: "/repo/y", active: false },
        }),
      ),
    );

    const api = await loadApiAt("/y/");
    const phases: string[] = [];
    const result = await api.setUpProject("/repo/y", (phase) =>
      phases.push(phase),
    );

    expect(result).toEqual({ prefix: "y" });
    expect(phases).toEqual([]); // no setup needed → no phases
  });

  it("polls the setup tracker and resolves with the prefix when ready", async () => {
    const fetchMock = vi.fn(
      async (input: string | URL | Request, init?: RequestInit) => {
        const url = urlOf(input);
        const method = init?.method ?? "GET";
        if (url.endsWith("/api/projects") && method === "POST") {
          return jsonResponse({
            initializing: true,
            path: "/repo/x",
            project: null,
          });
        }
        if (url.endsWith("/api/projects/init")) {
          return jsonResponse({
            inits: [
              {
                path: "/repo/x",
                phase: "ready",
                prefix: "x",
                name: "X",
                error: null,
              },
            ],
          });
        }
        throw new Error(`unexpected ${method} ${url}`);
      },
    );
    vi.stubGlobal("fetch", fetchMock);

    const api = await loadApiAt("/x/");
    const phases: string[] = [];
    const result = await api.setUpProject("/repo/x", (phase) =>
      phases.push(phase),
    );

    expect(result).toEqual({ prefix: "x" });
    expect(phases).toEqual(["ready"]);
  });

  it("rejects with the server error when setup fails", async () => {
    const fetchMock = vi.fn(
      async (input: string | URL | Request, init?: RequestInit) => {
        const url = urlOf(input);
        const method = init?.method ?? "GET";
        if (url.endsWith("/api/projects") && method === "POST") {
          return jsonResponse({
            initializing: true,
            path: "/repo/z",
            project: null,
          });
        }
        return jsonResponse({
          inits: [
            {
              path: "/repo/z",
              phase: "failed",
              prefix: null,
              name: null,
              error: "not a git repo",
            },
          ],
        });
      },
    );
    vi.stubGlobal("fetch", fetchMock);

    const api = await loadApiAt("/x/");
    await expect(api.setUpProject("/repo/z", () => {})).rejects.toThrow(
      "not a git repo",
    );
  });
});

/**
 * `mapWorktree` picks named fields off the snapshot rather than spreading it, so a
 * field added to the Zod contract and the Rust backend alone reaches the store as
 * `undefined` — with every component test still passing against its own stubs. These
 * cover the contract and the mapping together, because that seam is where the field
 * would silently disappear.
 */
describe("feedbackState reaches the store", () => {
  const snapshot = {
    branch: "feature",
    kind: "linked" as const,
    label: null,
    path: "/repo/feature",
    dir: "/repo/feature",
    archived: false,
    profile: null,
    agentName: null,
    agentLabel: null,
    agentTerminalStale: false,
    mux: true,
    dirty: false,
    unpushed: false,
    paneCount: 1,
    status: "awaiting_permission",
    feedbackState: "permission_request" as const,
    elapsed: "2m",
    services: [],
    prs: [],
    creation: null,
    source: "ui" as const,
    oneshot: null,
  };

  it("accepts the three feedback states and rejects anything else", async () => {
    const { ProjectWorktreeSnapshotSchema } = await import("./api-contract");

    for (const feedbackState of [
      "none",
      "permission_request",
      "user_question",
    ]) {
      const parsed = ProjectWorktreeSnapshotSchema.parse({
        ...snapshot,
        feedbackState,
      });
      expect(parsed.feedbackState).toBe(feedbackState);
    }

    // A typo or a state this client does not know must fail loudly here rather than
    // reaching the ticker as an unhandled value.
    expect(() =>
      ProjectWorktreeSnapshotSchema.parse({
        ...snapshot,
        feedbackState: "needs_attention",
      }),
    ).toThrow();
  });

  it("defaults to none when an older server omits the field", async () => {
    const { ProjectWorktreeSnapshotSchema } = await import("./api-contract");
    const { feedbackState: _omitted, ...withoutField } = snapshot;

    expect(
      ProjectWorktreeSnapshotSchema.parse(withoutField).feedbackState,
    ).toBe("none");
  });

  it("carries feedbackState through mapWorktree onto WorktreeInfo", async () => {
    const mod = await loadApiAt("/myproject/");
    vi.spyOn(mod.api, "fetchWorktrees").mockResolvedValue({
      project: { name: "sebenza", mainBranch: "main" },
      worktrees: [snapshot],
      notifications: [],
    } as never);

    const [worktree] = await mod.fetchWorktrees();

    expect(worktree.feedbackState).toBe("permission_request");
    // The pre-existing status mapping must keep working alongside it.
    expect(worktree.status).toBe("awaiting_permission");
    expect(worktree.agent).toBe("awaiting-permission");
  });
});

describe("inbox priority, comments and requests", () => {
  type Seen = {
    url: string;
    method: string;
    body: string;
    auth: string | null;
  };

  function recordFetch(reply: unknown, status = 200) {
    const seen: Seen[] = [];
    const fetchMock = vi.fn(
      async (input: string | URL | Request, init?: RequestInit) => {
        const headers = new Headers(
          init?.headers ??
            (input instanceof Request ? input.headers : undefined),
        );
        seen.push({
          url: urlOf(input),
          method:
            init?.method ?? (input instanceof Request ? input.method : "GET"),
          body: await bodyOf(input, init),
          auth: headers.get("authorization"),
        });
        return new Response(JSON.stringify(reply), {
          status,
          headers: { "content-type": "application/json" },
        });
      },
    );
    vi.stubGlobal("fetch", fetchMock);
    return seen;
  }

  const draft = {
    id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
    title: "Idea",
    status: "Draft",
    createdAt: "t",
    updatedAt: "t",
    body: "",
    bodyHash: "h",
    project: null,
    priority: "P0",
    prioritySource: "operator",
    conversions: [],
    raw: null,
  };

  afterEach(() => {
    delete window.__SEBENZA_CONTROL_TOKEN__;
  });

  it("sets and clears the priority override with the control token", async () => {
    const seen = recordFetch(draft);
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");

    const set = await api.setInboxPriority(draft.id, "P0");
    expect(set.priority).toBe("P0");
    await api.setInboxPriority(draft.id, null);

    expect(seen[0].url).toContain(`/api/inbox/${draft.id}/priority`);
    expect(seen[0].method).toBe("PATCH");
    expect(seen[0].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[0].body)).toEqual({ priority: "P0" });
    // `null` must be sent explicitly: an absent key is refused, not a clear.
    expect(JSON.parse(seen[1].body)).toEqual({ priority: null });
  });

  it("reads grouped comments and posts an operator comment", async () => {
    const groups = {
      overall: [],
      worktrees: [
        { project: "/code/acme-demo", branch: "feat-x", comments: [] },
      ],
    };
    const seen = recordFetch(groups);
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");

    const got = await api.fetchInboxComments(draft.id);
    expect(got.worktrees[0].branch).toBe("feat-x");
    expect(seen[0].url).toContain(`/api/inbox/${draft.id}/comments`);
    expect(seen[0].method).toBe("GET");

    await api.postInboxComment(draft.id, "looks good", {
      project: "/code/acme-demo",
      branch: "feat-x",
    });
    expect(seen[1].method).toBe("POST");
    expect(seen[1].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[1].body)).toEqual({
      body: "looks good",
      worktree: { project: "/code/acme-demo", branch: "feat-x" },
    });

    await api.postInboxComment(draft.id, "overall note");
    expect(JSON.parse(seen[2].body)).toEqual({ body: "overall note" });
  });

  it("lists an item's requests", async () => {
    const seen = recordFetch({ requests: [] });
    const api = await loadApiAt("/inbox");
    const got = await api.fetchInboxRequests(draft.id);
    expect(got.requests).toEqual([]);
    expect(seen[0].url).toContain(`/api/inbox/${draft.id}/requests`);
  });

  const request = {
    requestId: "01REQ",
    worktree: { project: "/code/acme-demo", branch: "feat-x" },
    title: "Need a decision",
    body: "Which loader?",
    status: "resolved",
    flagged: false,
    proposalId: "01PROP",
    proposal: "Use the loader.",
    proposalHash: "abc",
    proposalWarnings: ["OpenAI-style key"],
    contentHash: "abc",
    confirmedText: "Use the loader.",
    lastReason: null,
    lastError: null,
    attempts: 1,
    warnings: [],
    openedAt: "t",
  };

  it("confirms a proposal with the hash of the text shown", async () => {
    const seen = recordFetch({ request });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");

    const got = await api.confirmInboxRequest(draft.id, "01REQ", {
      contentHash: "abc",
    });
    expect(got.request.status).toBe("resolved");
    expect(got.request.proposalWarnings).toEqual(["OpenAI-style key"]);
    expect(seen[0].url).toContain(
      `/api/inbox/${draft.id}/requests/01REQ/confirm`,
    );
    expect(seen[0].method).toBe("POST");
    expect(seen[0].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[0].body)).toEqual({ contentHash: "abc" });

    await api.confirmInboxRequest(draft.id, "01REQ", {
      contentHash: "abc",
      body: "edited",
    });
    expect(JSON.parse(seen[1].body)).toEqual({
      contentHash: "abc",
      body: "edited",
    });
  });

  // TS-19 (inbox_completed_filter)
  it("asks for completed items by name and reads an item's closedAt", async () => {
    const closedAt = "2026-12-20T10:00:00Z";
    const seen = recordFetch({ drafts: [], ...draft, closedAt });
    const api = await loadApiAt("/inbox");
    await api.fetchInboxDrafts({ search: "x", includeCompleted: false });
    await api.fetchInboxDrafts({ search: "x", includeCompleted: true });
    expect(seen.map((s) => new URL(s.url, "http://hub").search)).toEqual([
      "?search=x&includeCompleted=false",
      "?search=x&includeCompleted=true",
    ]);
    expect((await api.fetchInboxDraft(draft.id)).closedAt).toBe(closedAt);
  });

  // The solutions page never loaded the control token, so its confirms went
  // out bare and came back 401: each call now fetches the token it is missing.
  describe("with no control token loaded", () => {
    /** Answers the session route with each of `sessions` in turn (null: a
     *  500), and everything else with `request`. */
    function serve(...sessions: (string | null)[]) {
      const seen: { url: string; auth: string | null }[] = [];
      const json = (body: unknown, status = 200) =>
        new Response(JSON.stringify(body), {
          status,
          headers: { "content-type": "application/json" },
        });
      vi.stubGlobal(
        "fetch",
        vi.fn(async (input: string | URL | Request, init?: RequestInit) => {
          const url = urlOf(input);
          seen.push({ url, auth: new Headers(init?.headers).get("authorization") });
          if (url.includes("/api/operator/session"))
            return json({ token: "op_1", expiresAt: 4_000_000_000 });
          if (url.includes("/api/inbox/session")) {
            const token = sessions.shift() ?? null;
            return token ? json({ token }) : json({ error: "no" }, 500);
          }
          return json({ request });
        }),
      );
      return {
        sessions: () => seen.filter((s) => s.url.includes("/api/inbox/session")).length,
        auths: (part: string) => seen.filter((s) => s.url.includes(part)).map((s) => s.auth),
      };
    }

    it("fetches it before confirming a worktree request", async () => {
      const server = serve("tok");
      const api = await loadApiAt(`/inbox/solutions/${draft.id}`);

      await api.confirmInboxRequest(draft.id, "01REQ", { contentHash: "abc" });
      expect(server.auths("/confirm")).toEqual(["Bearer tok"]);
    });

    it("fetches it once for simultaneous calls", async () => {
      const server = serve("tok", "other");
      const api = await loadApiAt(`/inbox/solutions/${draft.id}`);

      await Promise.all([
        api.rejectInboxRequest(draft.id, "01A", "no"),
        api.redeliverInboxRequest(draft.id, "01B"),
      ]);
      expect(server.sessions()).toBe(1);
      expect(server.auths("/requests/")).toEqual(["Bearer tok", "Bearer tok"]);
    });

    it("tries again on the next call after a failed fetch", async () => {
      const server = serve(null, "tok");
      const api = await loadApiAt(`/inbox/solutions/${draft.id}`);

      await api.redeliverInboxRequest(draft.id, "01REQ");
      await api.redeliverInboxRequest(draft.id, "01REQ");
      expect(server.auths("/redeliver")).toEqual([null, "Bearer tok"]);
    });

    it("leaves a solution-problem confirm on the operator token alone", async () => {
      const server = serve("tok");
      const api = await loadApiAt(`/inbox/solutions/${draft.id}`);

      await api.confirmInboxRequest(
        draft.id,
        "01REQ",
        { contentHash: "abc" },
        { operator: true },
      );
      expect(server.auths("/confirm")).toEqual(["Bearer op_1"]);
      expect(server.sessions()).toBe(0);
    });
  });

  it("confirms a solution problem with the operator token, not the control token", async () => {
    const { clearOperatorToken } = await import("./operator");
    clearOperatorToken();
    const seen = recordFetch({
      token: "op_1",
      expiresAt: 4_000_000_000,
      request,
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");

    const got = await api.confirmInboxRequest(
      draft.id,
      "01REQ",
      { contentHash: "abc" },
      { operator: true },
    );
    expect(got.request.status).toBe("resolved");
    const session = seen.find((s) => s.url.includes("/api/operator/session"));
    const confirm = seen.find((s) => s.url.includes("/confirm"));
    expect(session?.method).toBe("POST");
    expect(confirm?.auth).toBe("Bearer op_1");
    expect(confirm?.auth).not.toBe("Bearer tok");
    expect(JSON.parse(confirm?.body ?? "")).toEqual({ contentHash: "abc" });
  });

  // TS-50: on a closed solution the UI redacts with the operator token; an
  // open item keeps the control token, and no session means no request.
  it("redacts with the operator token when asked, never the control token", async () => {
    const seen = recordFetch({ token: "op_1", expiresAt: 4_000_000_000, eventId: "e2", targetEventId: "e1" });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    const { clearOperatorToken, OperatorRequired } = await import("./operator");
    clearOperatorToken();

    await api.redactInboxComment(draft.id, "e1", { operator: true });
    const redact = seen.filter((s) => s.url.includes("/redact"));
    expect(redact.at(-1)?.auth).toBe("Bearer op_1");

    await api.redactInboxComment(draft.id, "e1");
    expect(seen.filter((s) => s.url.includes("/redact")).at(-1)?.auth).toBe("Bearer tok");

    clearOperatorToken();
    recordFetch({ code: "same_origin_required", error: "no" }, 403);
    await expect(api.redactInboxComment(draft.id, "e1", { operator: true })).rejects.toBeInstanceOf(
      OperatorRequired,
    );
  });

  it("does not post a solution-problem confirm when the dashboard has no operator session", async () => {
    const api = await loadApiAt("/inbox");
    const { clearOperatorToken, OperatorRequired } = await import("./operator");
    clearOperatorToken();
    const seen = recordFetch(
      { code: "same_origin_required", error: "The operator token is only issued to the dashboard itself." },
      403,
    );
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";

    await expect(
      api.confirmInboxRequest(draft.id, "01REQ", { contentHash: "abc" }, { operator: true }),
    ).rejects.toBeInstanceOf(OperatorRequired);
    expect(seen.some((s) => s.url.includes("/confirm"))).toBe(false);
    expect(seen.some((s) => s.url.includes("/api/operator/session"))).toBe(true);
  });

  it("turns the operator_required refusal into OperatorRequired", async () => {
    const api = await loadApiAt("/inbox");
    const { OperatorRequired } = await import("./operator");
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: string | URL | Request) => {
        const url = urlOf(input);
        if (url.includes("/confirm")) {
          return new Response(
            JSON.stringify({
              code: "operator_required",
              error:
                "This action needs the operator: sign in from the dashboard, or run `sebenza-cli login`.",
            }),
            { status: 403, headers: { "content-type": "application/json" } },
          );
        }
        return new Response("{}", { status: 500 });
      }),
    );

    await expect(
      api.confirmInboxRequest(draft.id, "01REQ", { contentHash: "abc" }),
    ).rejects.toBeInstanceOf(OperatorRequired);
  });

  it("surfaces a stale-hash 409 as the server's message", async () => {
    recordFetch(
      {
        error: "the text changed since it was shown; reload and confirm again",
      },
      409,
    );
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    await expect(
      api.confirmInboxRequest(draft.id, "01REQ", { contentHash: "old" }),
    ).rejects.toThrow(/changed since it was shown/);
  });

  it("rejects, redelivers and retries triage with the control token", async () => {
    const seen = recordFetch({
      request: { ...request, status: "open" },
      jobId: "01JOB",
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");

    await api.rejectInboxRequest(draft.id, "01REQ", "wrong loader");
    expect(seen[0].url).toContain(
      `/api/inbox/${draft.id}/requests/01REQ/reject`,
    );
    expect(JSON.parse(seen[0].body)).toEqual({ reason: "wrong loader" });

    await api.redeliverInboxRequest(draft.id, "01REQ");
    expect(seen[1].url).toContain(
      `/api/inbox/${draft.id}/requests/01REQ/redeliver`,
    );
    expect(seen[1].method).toBe("POST");

    const retried = await api.retryInboxTriage(draft.id, "01REQ");
    expect(retried.jobId).toBe("01JOB");
    expect(seen[2].url).toContain(
      `/api/inbox/${draft.id}/requests/01REQ/retry-triage`,
    );
    expect(seen.every((s) => s.auth === "Bearer tok")).toBe(true);
  });

  it("reads one system-agent job", async () => {
    const job = {
      jobId: "01JOB",
      draftId: draft.id,
      kind: "triage",
      requestId: "01REQ",
      attempt: 2,
      status: "succeeded",
      output: {
        jobKind: "triage",
        priority: "P1",
        rationale: "r",
        recommendation: "proposal",
        body: "b",
      },
      error: null,
      reseeded: false,
      enqueuedAt: "t",
      startedAt: "t",
      finishedAt: "t",
    };
    const seen = recordFetch(job);
    const api = await loadApiAt("/inbox");
    const got = await api.fetchInboxAgentJob(draft.id, "01JOB");
    expect(got.status).toBe("succeeded");
    expect(got.attempt).toBe(2);
    expect(seen[0].url).toContain(`/api/inbox/${draft.id}/agent/jobs/01JOB`);
  });

  it("requests draft help with the token and never touches the body", async () => {
    const seen = recordFetch({ jobId: "01JOB" });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    const started = await api.requestInboxDraftHelp(draft.id, "make it a spec");
    expect(started.jobId).toBe("01JOB");
    expect(seen[0].url).toContain(`/api/inbox/${draft.id}/agent/draft-help`);
    expect(seen[0].method).toBe("POST");
    expect(seen[0].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[0].body)).toEqual({ instruction: "make it a spec" });

    await api.requestInboxDraftHelp(draft.id);
    expect(JSON.parse(seen[1].body)).toEqual({});
    expect(seen.some((s) => s.url.endsWith("/body"))).toBe(false);
  });

  it("surfaces a disabled system agent as the server's message", async () => {
    recordFetch({ error: "the system agent is disabled" }, 503);
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    await expect(api.requestInboxDraftHelp(draft.id)).rejects.toThrow(
      /disabled/,
    );
  });

  it("parses a draft-help job's output", async () => {
    const { InboxDraftHelpOutputSchema } = await import("./api-contract");
    const out = InboxDraftHelpOutputSchema.parse({
      jobKind: "draft_help",
      proposed_body: "# Goal",
      summary: "Added a goal.",
    });
    expect(out.proposed_body).toBe("# Goal");
  });

  it("asks for convert instructions and reads a fallback", async () => {
    const reply = {
      jobId: null,
      status: "unavailable",
      fallback: true,
      error: "the system agent is disabled",
      targets: [
        {
          project: "/code/acme-demo",
          branch: "feat-x",
          key: "acme-demo/feat-x",
          systemInstruction: null,
          sebenzaWorkspace: true,
        },
      ],
      advisories: [],
    };
    const seen = recordFetch(reply);
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    const got = await api.requestConvertInstructions(draft.id, [
      { project: "/code/acme-demo", branch: "feat-x", prompt: "Build it" },
    ]);
    expect(got.fallback).toBe(true);
    expect(got.targets[0].systemInstruction).toBeNull();
    expect(seen[0].url).toContain(
      `/api/inbox/${draft.id}/convert/instructions`,
    );
    expect(seen[0].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[0].body).targets[0].project).toBe("/code/acme-demo");
  });

  it("submits system instructions with a conversion", async () => {
    const seen = recordFetch({ jobId: "01JOB", advisories: [] });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    await api.convertInboxDraft(draft.id, [
      {
        projectPath: "/code/acme-demo",
        branch: "feat-x",
        prompt: "Build it",
        systemInstruction: "Architect the parser only.",
        architectFirst: false,
      },
    ]);
    const sent = JSON.parse(seen[0].body).targets[0];
    expect(sent.systemInstruction).toBe("Architect the parser only.");
    expect(sent.architectFirst).toBe(false);
  });

  it("redacts a comment", async () => {
    const seen = recordFetch({ eventId: "01TOMB", targetEventId: "01EV" });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    const got = await api.redactInboxComment(draft.id, "01EV");
    expect(got.targetEventId).toBe("01EV");
    expect(seen[0].url).toContain(
      `/api/inbox/${draft.id}/comments/01EV/redact`,
    );
    expect(seen[0].method).toBe("POST");
    expect(seen[0].auth).toBe("Bearer tok");
  });

  it("completes a track with the control token and reads the job", async () => {
    const job = {
      trackId: "t_20261118",
      headSha: "a".repeat(40),
      baseSha: "b".repeat(40),
      standardsRev: "c".repeat(64),
    };
    const seen = recordFetch({
      ok: true,
      appended: true,
      projected: "applied",
      job,
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    const got = await api.completeTrack("t_20261118", "wt-id-1");
    expect(got.job).toEqual(job);
    expect(got.projected).toBe("applied");
    expect(seen[0].url).toContain("/api/tracks/t_20261118/complete");
    expect(seen[0].method).toBe("POST");
    expect(seen[0].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[0].body)).toEqual({ worktreeId: "wt-id-1" });
  });

  it("reports the existing checks with the control token", async () => {
    const seen = recordFetch({
      ok: true,
      trackId: "t_20261118",
      jobId: "job_1",
      failed: ["coverage"],
      verdict: null,
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    const checks = [
      { check: "requirements", status: "pass" },
      { check: "test_plan", status: "pass" },
      { check: "coverage", status: "fail" },
      { check: "architecture", status: "not_applicable" },
    ] as const;
    const got = await api.recordExistingChecks("t_20261118", "wt-id-1", [
      ...checks,
    ]);
    expect(got.failed).toEqual(["coverage"]);
    expect(got.verdict).toBeNull();
    expect(seen[0].url).toContain(
      "/api/review/tracks/t_20261118/existing-checks",
    );
    expect(seen[0].method).toBe("POST");
    expect(seen[0].auth).toBe("Bearer tok");
    expect(JSON.parse(seen[0].body)).toEqual({
      worktreeId: "wt-id-1",
      checks,
    });
  });

  it("claims a review run with the run token, not the control token", async () => {
    const claim = {
      runId: "run_1",
      jobId: "job_1",
      trackId: "t_20261118",
      kind: "first",
      attempt: 1,
      leaseUntil: 1800,
      headSha: "a".repeat(40),
      baseSha: "b".repeat(40),
      standardsRev: "c".repeat(64),
      manifest: [
        {
          ruleId: "short",
          category: "long-methods",
          sourceDoc: "g.md",
          line: 2,
          maxLines: 20,
        },
      ],
      files: [
        {
          path: "src/a.rs",
          status: "added",
          hunks: [
            {
              oldStart: 0,
              oldLines: 0,
              newStart: 1,
              newLines: 1,
              anchor: {
                path: "src/a.rs",
                line: 1,
                side: "head",
                sha: "a".repeat(40),
              },
            },
          ],
        },
      ],
      priorFindings: [],
    };
    const seen = recordFetch(claim);
    window.__SEBENZA_CONTROL_TOKEN__ = "control";
    const api = await loadApiAt("/myproject/");
    const got = await api.claimReviewRun("rt_token", "first");
    expect(got.manifest[0].maxLines).toBe(20);
    expect(seen[0].url).toMatch(/^[^?]*\/api\/review-runs\/claim$/);
    expect(seen[0].url).not.toContain("/myproject/");
    expect(seen[0].auth).toBe("Bearer rt_token");
    expect(JSON.parse(seen[0].body)).toEqual({ kind: "first" });
  });

  it("submits a disposition matrix and reads the daemon's verdict", async () => {
    const seen = recordFetch({
      ok: true,
      runId: "run_1",
      jobId: "job_1",
      findingsOpened: 0,
      verdict: { passing: false, reasons: ["existing-checks-missing"] },
    });
    const api = await loadApiAt("/myproject/");
    const submission = {
      dispositions: [
        {
          ruleId: "short",
          path: "src/a.rs",
          outcome: "clean" as const,
          span: { startLine: 1, endLine: 1 },
        },
      ],
    };
    const got = await api.submitReviewRun("run_1", "rt_token", submission);
    expect(got.verdict.reasons).toEqual(["existing-checks-missing"]);
    expect(seen[0].url).toContain("/api/review-runs/run_1/submit");
    expect(seen[0].auth).toBe("Bearer rt_token");
    expect(JSON.parse(seen[0].body)).toEqual(submission);
  });

  it("decides a review finding at the hub with the operator token", async () => {
    const { clearOperatorToken } = await import("./operator");
    clearOperatorToken();
    const seen = recordFetch({
      token: "op_1",
      expiresAt: 4_000_000_000,
      ok: true,
      findingId: "f_1",
      from: "needs-operator-decision",
      status: "resolved",
      verdict: { passing: true, reasons: [] },
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "control";
    const api = await loadApiAt("/myproject/");
    const got = await api.decideReviewFinding("f_1", "reject");
    expect(got.status).toBe("resolved");
    const call = seen[seen.length - 1];
    expect(call.url).toMatch(/^[^?]*\/api\/findings\/f_1\/decision$/);
    expect(call.url).not.toContain("/myproject/");
    expect(call.auth).toBe("Bearer op_1");
    expect(JSON.parse(call.body)).toEqual({ decision: "reject" });
  });

  it("approves a track plan at the hub with the operator token", async () => {
    const { clearOperatorToken } = await import("./operator");
    clearOperatorToken();
    const seen = recordFetch({
      token: "op_1",
      expiresAt: 4_000_000_000,
      ok: true,
      trackId: "t_1",
      headSha: "h",
      planSha256: "p",
      planContentSha256: "c",
      tasks: [{ taskId: "task-1", files: ["src/"] }],
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "control";
    const api = await loadApiAt("/myproject/");
    const got = await api.approveTrackPlan("t_1");
    expect(got.tasks[0].taskId).toBe("task-1");
    const call = seen[seen.length - 1];
    expect(call.url).toMatch(/^[^?]*\/api\/tracks\/t_1\/plan\/approve$/);
    expect(call.url).not.toContain("/myproject/");
    expect(call.auth).toBe("Bearer op_1");
  });

  it("signs off a track at the hub with the operator token", async () => {
    const { clearOperatorToken } = await import("./operator");
    clearOperatorToken();
    const seen = recordFetch({
      token: "op_1",
      expiresAt: 4_000_000_000,
      ok: true,
      appended: true,
      trackId: "t_1",
      jobId: "job_1",
      headSha: "h",
      baseSha: "b",
      findingIds: ["f_1"],
    });
    window.__SEBENZA_CONTROL_TOKEN__ = "control";
    const api = await loadApiAt("/myproject/");
    const got = await api.signOffTrack("t_1");
    expect(got.headSha).toBe("h");
    const call = seen[seen.length - 1];
    expect(call.url).toMatch(/^[^?]*\/api\/tracks\/t_1\/signoff$/);
    expect(call.url).not.toContain("/myproject/");
    expect(call.auth).toBe("Bearer op_1");
  });

  it("reads a track's review status and findings under the project prefix", async () => {
    const job = {
      trackId: "t_1",
      jobId: "job_1",
      headSha: "h",
      baseSha: "b",
      standardsRev: "r",
      state: "verdict",
      attempts: { first: 1, second: 0 },
      blockers: [],
      openRun: null,
      verdict: { passing: false, reasons: ["open-findings"] },
      existingChecksRecorded: false,
      secondRunPending: false,
      signedOff: false,
      notes: [],
    };
    let seen = recordFetch({ trackId: "t_1", job });
    let api = await loadApiAt("/myproject/");
    const status = await api.fetchTrackReviewStatus("t_1");
    expect(status.job?.state).toBe("verdict");
    expect(seen[0].url).toContain("/myproject/api/review/tracks/t_1");
    const finding = {
      findingId: "f_1",
      jobId: "job_1",
      ruleId: "short",
      status: "open",
      origin: "agent",
      anchor: { path: "src/a.rs", line: 3, side: "head", sha: "h" },
      description: "Too long.",
    };
    seen = recordFetch({ trackId: "t_1", findings: [finding] });
    api = await loadApiAt("/myproject/");
    const findings = await api.fetchTrackReviewFindings("t_1");
    expect(findings.findings[0].status).toBe("open");
    expect(seen[0].url).toContain("/myproject/api/review/tracks/t_1/findings");
  });

  it("streams inbox.job events for one item", async () => {
    const sockets: {
      url: string;
      listeners: Record<string, (e: unknown) => void>;
    }[] = [];
    class MockWebSocket {
      listeners: Record<string, (e: unknown) => void> = {};
      constructor(public url: string) {
        sockets.push(this);
      }
      addEventListener(type: string, fn: (e: unknown) => void) {
        this.listeners[type] = fn;
      }
      close() {}
    }
    vi.stubGlobal("WebSocket", MockWebSocket);
    const api = await loadApiAt("/inbox");
    const got: string[] = [];
    const stop = api.connectInboxAgentStream(draft.id, {
      onJob: (job) => got.push(`${job.jobId}:${job.status}`),
      onError: () => got.push("error"),
    });
    expect(sockets[0].url).toMatch(
      new RegExp(`/api/inbox/${draft.id}/agent/stream$`),
    );
    sockets[0].listeners.message({
      data: JSON.stringify({
        type: "inbox.job",
        job: {
          jobId: "01JOB",
          draftId: draft.id,
          kind: "triage",
          requestId: "01REQ",
          attempt: 1,
          status: "running",
          output: null,
          error: null,
          reseeded: false,
          enqueuedAt: "t",
          startedAt: "t",
          finishedAt: null,
        },
      }),
    });
    expect(got).toEqual(["01JOB:running"]);
    stop();
  });

  it("surfaces a rate-limit refusal as the server's message", async () => {
    recordFetch({ error: "rate limit exceeded; try again shortly" }, 429);
    window.__SEBENZA_CONTROL_TOKEN__ = "tok";
    const api = await loadApiAt("/inbox");
    await expect(api.postInboxComment(draft.id, "again")).rejects.toThrow(
      /rate limit/,
    );
  });
});

describe("inbox priority schema", () => {
  it("defaults priority for a server that predates it", async () => {
    const { InboxDraftSummarySchema } = await import("./api-contract");
    const parsed = InboxDraftSummarySchema.parse({
      id: "x",
      title: "t",
      status: "Draft",
      updatedAt: "t",
      project: null,
      isRaw: false,
    });
    expect(parsed.priority).toBe("P2");
    expect(parsed.prioritySource).toBe("agent");
  });
});
