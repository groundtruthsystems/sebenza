import { afterEach, describe, expect, it, vi } from "vitest";
import { createProjectClient } from "./projectClient";

// TS-21 / A-R2: every call a pane makes goes to the project it is bound to,
// even when two projects share a branch name.
describe("createProjectClient", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("binds every call to its project's base", async () => {
    const urls: string[] = [];
    vi.stubGlobal(
      "fetch",
      vi.fn(async (input: RequestInfo | URL) => {
        urls.push(typeof input === "string" ? input : input.toString());
        return new Response(JSON.stringify({ worktrees: [] }), {
          status: 200,
          headers: { "content-type": "application/json" },
        });
      }),
    );
    const a = createProjectClient("/alpha");
    const b = createProjectClient("/beta");
    expect(createProjectClient("/alpha")).toBe(a);
    const calls: Promise<unknown>[] = [
      a.fetchWorktrees(),
      a.openWorktree("main"),
      a.createTab("main"),
      a.createShellTab("main"),
      a.createAgentTab("main", "claude"),
      a.selectTab("main", "t1"),
      a.deleteTab("main", "t1"),
      a.fetchTracks("main"),
      a.fetchTrackFile("main", "tracks.json"),
      a.saveTrackFile("main", "x/spec.md", "h", "c"),
      b.fetchWorktrees(),
    ];
    await Promise.allSettled(calls);
    const paths = urls.map((u) => new URL(u, "http://localhost").pathname);
    expect(paths).toHaveLength(calls.length);
    expect(paths.slice(0, -1).every((p) => p.startsWith("/alpha/api/"))).toBe(true);
    expect(paths.at(-1)).toBe("/beta/api/worktrees");
  });
});
