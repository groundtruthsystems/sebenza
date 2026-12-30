// The Diagrams page with a bucket: choosing it, listing, viewing and locking.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { RemoteDiagram } from "../../api";
import { installSvgShims } from "../bpmn/svgShim";
import { preloadViewerChunk, resetFakeDaemon } from "../bpmn/testHarness";
import SharedDiagramsPage from "./SharedDiagramsPage";
import { BUCKET, fakeRemote, lockKey, othersLock, remote, SPACE, tokenOf, type RemoteOptions } from "./remoteTestSpace";
import { refused, shared } from "./testSpace";

beforeAll(async () => {
  installSvgShims();
  await preloadViewerChunk();
  await import("./SharedUmlEditor");
  await import("./SharedBpmnEditor");
});
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  sessionStorage.clear();
  vi.restoreAllMocks();
});

type User = ReturnType<typeof userEvent.setup>;

function page(stored: RemoteDiagram[], options?: RemoteOptions) {
  const space = fakeRemote(stored, options);
  render(<SharedDiagramsPage />);
  return { space, user: userEvent.setup() };
}
const button = (name: string | RegExp) => screen.findByRole("button", { name });
const press = async (user: User, name: string | RegExp) => user.click(await button(name));
const detail = () => screen.getByRole("region", { name: "Diagram" });
const list = () => screen.getByRole("list", { name: "Shared diagrams" });
async function open(user: User, title: string) {
  await press(user, "Remote");
  await user.click(await within(list()).findByRole("button", { name: new RegExp(title) }));
  await within(detail()).findByRole("heading", { name: title });
}

describe("choosing the bucket (TS-74)", () => {
  it("offers no choice when no bucket is set, and asks nothing of it", async () => {
    const { space } = page([], { local: [shared()], status: { configured: false, enabled: false, reason: "remote_not_configured" } });
    expect(await within(list()).findByText("Dispatch")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Remote" })).toBeNull();
    expect(space.calls.filter((c) => c.url.startsWith("/api/remote-diagrams")).map((c) => c.url)).toEqual(["/api/remote-diagrams/status"]);
  });

  it("works as before with a daemon that has no such route", async () => {
    page([], { local: [shared()], before: (c) => (c.url.startsWith("/api/remote") ? { status: 200, body: "<!doctype html>" } : undefined) });
    expect(await within(list()).findByText("Dispatch")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Remote" })).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows local diagrams until the bucket is chosen", async () => {
    const { space, user } = page([remote()], { local: [shared()] });
    expect(await within(list()).findByText("Dispatch")).toBeInTheDocument();
    await button("Remote");
    expect(space.calls.some((c) => c.url === "/api/remote-diagrams")).toBe(false);
    await press(user, "Remote");
    expect(await within(list()).findByText("Shipping")).toBeInTheDocument();
    expect(within(list()).queryByText("Dispatch")).toBeNull();
    expect(screen.getByText(`Bucket: ${BUCKET}`)).toBeInTheDocument();
    await press(user, "Local");
    expect(await within(list()).findByText("Dispatch")).toBeInTheDocument();
  });

  it("gives the reason a bucket cannot be used, and checks again", async () => {
    let status: Record<string, unknown> = { configured: true, enabled: false, bucket: BUCKET, reason: "remote_bucket_not_private", message: "Turn on public access prevention." };
    const { user } = page([remote()], { before: (c) => (c.url.endsWith("/status") ? { status: 200, body: status } : undefined) });
    await press(user, "Remote");
    expect(await screen.findByText(/Turn on public access prevention/)).toBeInTheDocument();
    expect(await button("New diagram")).toBeDisabled();
    status = { configured: true, enabled: true, bucket: BUCKET, space: SPACE };
    await press(user, "Check again");
    expect(await within(await screen.findByRole("list", { name: "Shared diagrams" })).findByText("Shipping")).toBeInTheDocument();
  });

  it("TS-14 names a bucket failure, and leaves local diagrams usable", async () => {
    const { user } = page([], { local: [shared()], before: (c) => (c.url === "/api/remote-diagrams" ? refused(502, "remote_access_denied") : undefined) });
    await press(user, "Remote");
    expect(await screen.findByText(/refused access to the bucket/)).toBeInTheDocument();
    await press(user, "Local");
    expect(await within(list()).findByText("Dispatch")).toBeInTheDocument();
  });

  it("TS-10 lists unusable objects with a reason, and says when the list is cut", async () => {
    const { body: _b, revision: _r, ...entry } = remote();
    const { user } = page([], {
      before: (c) => (c.url === "/api/remote-diagrams" ? { status: 200, body: { entries: [entry], unreadable: [{ id: "new1", reason: "has a newer format" }], truncated: true } } : undefined),
    });
    await press(user, "Remote");
    expect(await screen.findByText("new1 has a newer format")).toBeInTheDocument();
    expect(within(list()).getByText("Shipping")).toBeInTheDocument();
    expect(screen.getByText(/more diagrams than this list shows/)).toBeInTheDocument();
  });
});

describe("viewing", () => {
  it("TS-09 shows another person's lock and the diagram, with nothing to edit it", async () => {
    const { user } = page([remote(othersLock())]);
    await open(user, "Shipping");
    expect(within(detail()).getByText(/Locked by Thandi on desk-7 since .*\(3 h 5 min ago\)/)).toBeInTheDocument();
    expect(await within(detail()).findByRole("figure", { name: "Diagram: Shipping" })).toBeInTheDocument();
    expect(within(list()).getByText(/Locked by Thandi on desk-7/)).toBeInTheDocument();
    for (const name of ["Lock and edit", "Edit", "Release lock", "Delete"]) expect(within(detail()).queryByRole("button", { name })).toBeNull();
  });

  it("TS-59 shows hostile text as text, and loads nothing", async () => {
    const mark = `<img src="https://evil.invalid/x" onerror="alert(1)">`;
    const { user } = page([
      remote({ ...othersLock(), title: "Hostile", description: mark, tags: [mark], lockHolder: mark, body: `flowchart LR\n  A@{ img: "https://evil.invalid/x" }` }),
    ]);
    await open(user, "Hostile");
    expect(within(detail()).getAllByText((text) => text.includes(mark)).length).toBeGreaterThan(1);
    expect(await within(detail()).findByText(/could load content from another site/)).toBeInTheDocument();
    for (const el of document.querySelectorAll("*")) {
      for (const a of el.attributes) expect(a.value).not.toContain("evil.invalid");
    }
  });

  it("TS-59 strips control and bidirectional characters", async () => {
    const { user } = page([remote({ title: "Ship\u202eping\u0007", description: "a\u2066b\u001bc", tags: ["t\u200fag"] })]);
    await press(user, "Remote");
    await user.click(await within(list()).findByRole("button", { name: /Shipping/ }));
    await within(detail()).findByRole("heading", { name: "Shipping" });
    expect(within(detail()).getByText("abc")).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/[\u202a-\u202e\u2066-\u2069\u200e\u200f\u0007\u001b]/);
  });
});

describe("locking", () => {
  it("TS-21 is read-only until locked, then edits what is stored now, and releases", async () => {
    const d = remote();
    const { space, user } = page([d]);
    await open(user, "Shipping");
    expect(screen.queryByRole("dialog")).toBeNull();
    space.change({ ...d, title: "Shipping today", revision: "newer" });
    await press(user, "Lock and edit");
    await screen.findByRole("dialog", { name: "Diagram editor" });
    expect(screen.getByLabelText("Diagram title")).toHaveValue("Shipping today");
    await user.type(screen.getByLabelText("Diagram title"), "!");
    await press(user, "Save diagram");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    const put = space.writes().at(-1)!;
    expect(put).toMatchObject({ method: "PUT", body: { title: "Shipping today!", expectedRevision: "newer" } });
    expect(put.headers["x-sebenza-lock-token"]).toBe(tokenOf("lock-1"));
    expect(space.find(d.id)?.lockId).toBe("lock-1");
    await press(user, "Release lock");
    expect(await button("Lock and edit")).toBeInTheDocument();
    expect(space.find(d.id)?.lockState).toBe("unlocked");
    expect(sessionStorage.length).toBe(0);
    expect(space.localWrites()).toEqual([]);
  });

  it("keeps the token out of every address, body and element", async () => {
    const { space, user } = page([remote()]);
    await open(user, "Shipping");
    await press(user, "Lock and edit");
    await screen.findByRole("dialog", { name: "Diagram editor" });
    await press(user, "Cancel");
    await press(user, "Release lock");
    await button("Lock and edit");
    const token = tokenOf("lock-1");
    for (const c of space.calls) expect(c.url + JSON.stringify(c.body ?? "")).not.toContain(token);
    expect(document.documentElement.outerHTML).not.toContain(token);
  });

  it("TS-24 names whoever locked it first", async () => {
    const d = remote();
    const { space, user } = page([d]);
    await open(user, "Shipping");
    space.change({ ...d, ...othersLock() });
    await press(user, "Lock and edit");
    expect(await within(detail()).findByText(/Someone else holds the lock/)).toBeInTheDocument();
    expect(await within(detail()).findByText(/Locked by Thandi on desk-7/)).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(sessionStorage.length).toBe(0);
  });

  it("gives the lock back when the browser cannot keep it", async () => {
    const d = remote();
    const { space, user } = page([d]);
    await open(user, "Shipping");
    vi.stubGlobal("sessionStorage", {
      getItem: () => null,
      removeItem: () => undefined,
      setItem: () => {
        throw new Error("full");
      },
    });
    await press(user, "Lock and edit");
    expect(await screen.findByText(/could not keep the lock/)).toBeInTheDocument();
    expect(space.find(d.id)?.lockState).toBe("unlocked");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("TS-54 goes on with a lock after a reload", async () => {
    const d = remote(othersLock("lock-a"));
    sessionStorage.setItem(lockKey(d.id), JSON.stringify({ lockId: "lock-a", token: tokenOf("lock-a") }));
    const { space, user } = page([d]);
    await open(user, "Shipping");
    expect(within(detail()).getByText("You hold the lock in this tab")).toBeInTheDocument();
    await press(user, "Edit");
    await screen.findByRole("dialog", { name: "Diagram editor" });
    await user.type(screen.getByLabelText("Diagram title"), "!");
    await press(user, "Save diagram");
    await waitFor(() => expect(space.find(d.id)?.title).toBe("Shipping!"));
  });

  it("TS-54 is read-only after a reload when the lock is another one now", async () => {
    const d = remote(othersLock("lock-b"));
    sessionStorage.setItem(lockKey(d.id), JSON.stringify({ lockId: "lock-a", token: tokenOf("lock-a") }));
    const { user } = page([d]);
    await open(user, "Shipping");
    expect(within(detail()).getByText(/Locked by Thandi/)).toBeInTheDocument();
    expect(within(detail()).queryByRole("button", { name: "Edit" })).toBeNull();
  });
});

describe("force unlock", () => {
  it("TS-42 shows holder and age, and sends nothing when declined", async () => {
    const d = remote(othersLock());
    const { space, user } = page([d]);
    await open(user, "Shipping");
    await press(user, "Force unlock");
    expect(within(detail()).getByText(/Thandi on desk-7 since .*3 h 5 min ago/)).toBeInTheDocument();
    expect(await button("Confirm force unlock")).toBeInTheDocument();
    await press(user, "Cancel");
    expect(space.writes()).toEqual([]);
    await press(user, "Force unlock");
    await press(user, "Confirm force unlock");
    expect(await button("Lock and edit")).toBeInTheDocument();
    expect(space.writes().map((c) => c.body)).toEqual([{ lockId: "lock-b" }]);
  });

  it("TS-75 sends the shown lock once, and asks afresh when it changed", async () => {
    const d = remote(othersLock("lock-b"));
    const { space, user } = page([d]);
    await open(user, "Shipping");
    await press(user, "Force unlock");
    space.change({ ...d, ...othersLock("lock-c"), lockHolder: "Sipho on desk-9" });
    await press(user, "Confirm force unlock");
    expect(await screen.findByText(/lock changed after it was shown/)).toBeInTheDocument();
    expect(await within(detail()).findByText(/Locked by Sipho on desk-9/)).toBeInTheDocument();
    expect(space.writes().map((c) => c.body)).toEqual([{ lockId: "lock-b" }]);
    expect(screen.queryByRole("button", { name: "Confirm force unlock" })).toBeNull();
    await press(user, "Force unlock");
    await press(user, "Confirm force unlock");
    await button("Lock and edit");
    expect(space.writes().at(-1)?.body).toEqual({ lockId: "lock-c" });
  });

  it("TS-44 clears damaged lock data by its version", async () => {
    const d = remote({ lockState: "malformed", lockVersion: "v9" });
    const { space, user } = page([d]);
    await open(user, "Shipping");
    expect(within(detail()).getByText(/holder and age unknown/)).toBeInTheDocument();
    expect(within(detail()).queryByRole("button", { name: "Lock and edit" })).toBeNull();
    await press(user, "Force unlock");
    await press(user, "Confirm force unlock");
    await button("Lock and edit");
    expect(space.writes().map((c) => c.body)).toEqual([{ lockVersion: "v9" }]);
  });
});
