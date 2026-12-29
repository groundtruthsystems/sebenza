// The Diagrams page with a bucket: creating, saving, copying, deleting, and
// what becomes of the edits when a save does not go through.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { RemoteDiagram } from "../../api";
import { installSvgShims } from "../bpmn/svgShim";
import { paletteCreate, preloadViewerChunk, resetFakeDaemon, SAVED_PROCESS, type Call } from "../bpmn/testHarness";
import SharedDiagramsPage from "./SharedDiagramsPage";
import { BUCKET, fakeRemote, lockKey, othersLock, remote, SPACE, tokenOf, type RemoteOptions } from "./remoteTestSpace";
import { refused, SENSITIVE, shared } from "./testSpace";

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
const pick = async (user: User, title: string) =>
  user.click(await within(list()).findByRole("button", { name: new RegExp(title) }));
const title = () => screen.getByLabelText("Diagram title");

/** Lock the diagram and type " edited" after its title. */
async function edit(user: User) {
  await press(user, "Remote");
  await pick(user, "Shipping");
  await press(user, "Lock and edit");
  await screen.findByRole("dialog", { name: "Diagram editor" });
  await user.type(title(), " edited");
}
const isPut = (c: Call) => c.method === "PUT";
const isCreate = (c: Call) => c.method === "POST" && c.url === "/api/remote-diagrams";

describe("creating (TS-74)", () => {
  it("draws a new UML diagram in the bucket that was shown", async () => {
    const { space, user } = page([]);
    await press(user, "Remote");
    await screen.findByText(`Bucket: ${BUCKET}`);
    await press(user, "New diagram");
    await press(user, /^Class diagram/);
    await press(user, "+ Class");
    await press(user, "Save diagram");
    expect(await within(detail()).findByRole("heading", { name: "Class diagram" })).toBeInTheDocument();
    expect(space.writes()).toHaveLength(1);
    expect(space.writes()[0]).toMatchObject({ method: "POST", url: "/api/remote-diagrams", body: { type: "uml" } });
    expect(space.writes()[0].headers["x-sebenza-remote-space"]).toBe(SPACE);
    expect(space.localWrites()).toEqual([]);
  });

  it("draws a new BPMN diagram in the bucket", async () => {
    const { space, user } = page([]);
    await press(user, "Remote");
    await press(user, "New diagram");
    await press(user, /^BPMN/);
    await waitFor(() => expect(document.querySelector(".djs-palette")).not.toBeNull(), { timeout: 5000 });
    paletteCreate(document.body, "create.start-event", 150, 150, "Process_1");
    await press(user, "Save diagram");
    await waitFor(() => expect(space.writes()).toHaveLength(1));
    expect(space.writes()[0].body).toMatchObject({ type: "diagram" });
    expect(space.localWrites()).toEqual([]);
  });

  it("TS-83 keeps the drawing when the bucket changed after it was shown", async () => {
    const { user } = page([], { before: (c) => (isCreate(c) ? refused(409, "remote_space_changed") : undefined) });
    await press(user, "Remote");
    await press(user, "New diagram");
    await press(user, /^Class diagram/);
    await press(user, "+ Class");
    await press(user, "Save diagram");
    expect(await screen.findByText(/bucket changed since this page showed it/)).toBeInTheDocument();
    expect(screen.getByRole("dialog", { name: "Diagram editor" })).toBeInTheDocument();
  });

  it("says that sensitive text would be in the shared bucket", async () => {
    const { space, user } = page([remote()], { before: (c) => (isPut(c) && !c.body?.confirmSensitive ? SENSITIVE : undefined) });
    await edit(user);
    await press(user, "Save diagram");
    expect(within(await screen.findByRole("alertdialog")).getByText(/shared bucket, where everyone with access/)).toBeInTheDocument();
    await press(user, "Save anyway");
    await waitFor(() => expect(space.writes().at(-1)?.body?.confirmSensitive).toBe(true));
  });
});

describe("a save that does not go through (TS-32)", () => {
  it.each([
    ["remote_unavailable", 503, /could not be reached/],
    ["remote_access_denied", 502, /refused access/],
    ["remote_privacy_unverified", 503, /could not check that the bucket is private/],
    ["remote_outcome_unknown", 503, /may or may not have happened/],
    ["too_large", 413, /128 KiB/],
  ])("keeps the edits on %s, and creates nothing (TS-37)", async (code, status, text) => {
    const { space, user } = page([remote()], { before: (c) => (isPut(c) ? refused(status, code) : undefined) });
    await edit(user);
    await press(user, "Save diagram");
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(title()).toHaveValue("Shipping edited");
    expect(space.writes().filter(isPut)).toHaveLength(1);
    expect(space.writes().filter(isCreate)).toEqual([]);
    expect(sessionStorage.length).toBe(1);
  });

  it("offers a new diagram when the lock is gone, and creates it only when asked", async () => {
    const d = remote();
    const { space, user } = page([d]);
    await edit(user);
    space.change({ ...d, ...othersLock() });
    await press(user, "Save diagram");
    expect(await screen.findByText(/lock on this diagram is gone/)).toBeInTheDocument();
    expect(space.writes().filter(isCreate)).toEqual([]);
    await press(user, "Save as new");
    expect(await screen.findByText(/Your edits were saved as a new diagram/)).toBeInTheDocument();
    expect(screen.queryByText(/was deleted/)).toBeNull();
    expect(space.find(d.id)?.title).toBe("Shipping");
    expect(sessionStorage.length).toBe(0);
  });

  it("TS-79 creates nothing in another bucket with an old lock", async () => {
    const d = remote();
    let moved = false;
    const { space, user } = page([d], {
      before: (c) => {
        if (moved && isPut(c)) return refused(409, "lock_lost");
        if (moved && isCreate(c)) return refused(409, "remote_space_changed");
        return undefined;
      },
    });
    await edit(user);
    moved = true;
    await press(user, "Save diagram");
    await press(user, "Save as new");
    expect(await screen.findByText(/bucket changed since/)).toBeInTheDocument();
    expect(space.writes().filter(isCreate)[0].headers["x-sebenza-remote-space"]).toBe(SPACE);
    expect(title()).toHaveValue("Shipping edited");
  });
});

describe("a save after someone deleted the diagram", () => {
  it("TS-34 becomes a new diagram, and says so with the new id", async () => {
    const d = remote();
    const { space, user } = page([d]);
    await edit(user);
    space.remove(d.id);
    await press(user, "Save diagram");
    const said = await screen.findByText(/original diagram was deleted/);
    const creates = space.writes().filter(isCreate);
    expect(creates).toHaveLength(1);
    expect(creates[0].headers["x-sebenza-remote-space"]).toBe(SPACE);
    expect(creates[0].headers["x-sebenza-lock-token"]).toBeUndefined();
    expect(creates[0].body).toMatchObject({ title: "Shipping edited" });
    const shownId = said.textContent?.match(/01JFAKE\d+/)?.[0];
    expect(shownId).not.toBe(d.id);
    expect(space.find(shownId!)?.title).toBe("Shipping edited");
    expect(sessionStorage.getItem(lockKey(d.id))).toBeNull();
    expect(await button("Lock and edit")).toBeInTheDocument();
  });

  it("TS-36 keeps the edits when the create fails, having sent the confirmation", async () => {
    const d = remote();
    const { space, user } = page([d], {
      before: (c) => {
        if (isPut(c) && !c.body?.confirmSensitive) return SENSITIVE;
        return isCreate(c) ? refused(503, "remote_unavailable") : undefined;
      },
    });
    await edit(user);
    space.remove(d.id);
    await press(user, "Save diagram");
    await press(user, "Save anyway");
    expect(await screen.findByText(new RegExp(`${d.id} was deleted, and your edits are not saved`))).toBeInTheDocument();
    expect(title()).toHaveValue("Shipping edited");
    expect(space.writes().filter(isCreate).map((c) => c.body?.confirmSensitive)).toEqual([true]);
  });

  it("TS-83 keeps the edits when the bucket changed in between", async () => {
    const d = remote();
    const { space, user } = page([d], { before: (c) => (isCreate(c) ? refused(409, "remote_space_changed") : undefined) });
    await edit(user);
    space.remove(d.id);
    await press(user, "Save diagram");
    expect(await screen.findByText(/bucket changed since/)).toBeInTheDocument();
    expect(title()).toHaveValue("Shipping edited");
  });

  it("does the same for a BPMN diagram", async () => {
    const d = remote({ type: "diagram", body: SAVED_PROCESS });
    const { space, user } = page([d]);
    await press(user, "Remote");
    await pick(user, "Shipping");
    await press(user, "Lock and edit");
    await screen.findByRole("region", { name: /^Diagram editor/ });
    await waitFor(() => expect(document.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    await user.type(title(), " edited");
    space.remove(d.id);
    await press(user, "Save diagram");
    expect(await screen.findByText(/original diagram was deleted/)).toBeInTheDocument();
    expect(space.writes().filter(isCreate)).toHaveLength(1);
  });
});

describe("copying (TS-20, TS-60)", () => {
  const copies = (c: Call) => c.url === "/api/remote-diagrams/copies";

  it("names the bucket first, then leaves the local diagram alone", async () => {
    const d = shared();
    const { space, user } = page([], { local: [d] });
    await pick(user, "Dispatch");
    await press(user, "Copy to remote");
    expect(screen.getByText(new RegExp(`bucket ${BUCKET}`))).toBeInTheDocument();
    await press(user, "Cancel");
    expect(space.writes()).toEqual([]);
    await press(user, "Copy to remote");
    await press(user, "Confirm copy");
    expect(await screen.findByText(new RegExp(`Copied to ${BUCKET} as 01JFAKE`))).toBeInTheDocument();
    expect(space.writes()).toHaveLength(1);
    expect(space.writes()[0]).toMatchObject({ url: "/api/remote-diagrams/copies", body: { id: d.id } });
    expect(space.writes()[0].headers["x-sebenza-remote-space"]).toBe(SPACE);
    expect(space.localWrites()).toEqual([]);
  });

  it("TS-83 says when the bucket is another one now, and copies flagged text only once confirmed", async () => {
    let answer = refused(409, "remote_space_changed");
    const { space, user } = page([], { local: [shared()], before: (c) => (copies(c) && !c.body?.confirmSensitive ? answer : undefined) });
    await pick(user, "Dispatch");
    await press(user, "Copy to remote");
    await press(user, "Confirm copy");
    expect(await screen.findByText(/bucket changed since/)).toBeInTheDocument();
    answer = SENSITIVE;
    await press(user, "Copy to remote");
    await press(user, "Confirm copy");
    await press(user, "Save anyway");
    expect(await screen.findByText(/Copied to/)).toBeInTheDocument();
    expect(space.writes().at(-1)?.body?.confirmSensitive).toBe(true);
  });

  it("is not offered while the bucket cannot be used", async () => {
    const { user } = page([], { local: [shared()], status: { configured: true, enabled: false, reason: "remote_unavailable", message: "No answer." } });
    await pick(user, "Dispatch");
    await button("Duplicate");
    expect(screen.queryByRole("button", { name: "Copy to remote" })).toBeNull();
  });
});

describe("deleting", () => {
  const LOCK = { lockId: "lock-a", token: tokenOf("lock-a") };
  async function locked(before?: RemoteOptions["before"]) {
    const d = remote(othersLock("lock-a"));
    sessionStorage.setItem(lockKey(d.id), JSON.stringify(LOCK));
    const { space, user } = page([d], { before });
    await press(user, "Remote");
    await pick(user, "Shipping");
    await press(user, "Delete");
    return { d, space, user };
  }
  const isDelete = (c: Call) => c.method === "DELETE";

  it("TS-50 sends nothing when declined, then deletes", async () => {
    const { d, space, user } = await locked();
    await press(user, "Cancel");
    expect(space.writes()).toEqual([]);
    await press(user, "Delete");
    await press(user, "Confirm delete");
    expect(await screen.findByText("The diagram was deleted.")).toBeInTheDocument();
    expect(space.writes()[0].url).toBe(`/api/remote-diagrams/${d.id}?expectedRevision=${d.revision}`);
    expect(space.writes()[0].headers["x-sebenza-lock-token"]).toBe(LOCK.token);
    await waitFor(() => expect(within(list()).queryByText("Shipping")).toBeNull());
    expect(sessionStorage.length).toBe(0);
  });

  it.each([
    ["gone", { status: 200, body: { result: "gone" } }],
    ["not found", refused(404, "diagram_not_found")],
  ])("TS-51 says only that it no longer exists when it is %s", async (_name, answer) => {
    const { user } = await locked((c) => (isDelete(c) ? answer : undefined));
    await press(user, "Confirm delete");
    expect(await screen.findByText("The diagram no longer exists.")).toBeInTheDocument();
    expect(screen.queryByText(/was deleted/)).toBeNull();
    expect(sessionStorage.length).toBe(0);
  });

  it("TS-53 claims nothing when the outcome is unknown, and keeps the lock", async () => {
    const { space, user } = await locked((c) => (isDelete(c) ? refused(503, "remote_outcome_unknown") : undefined));
    await press(user, "Confirm delete");
    expect(await screen.findByText(/may or may not have happened/)).toBeInTheDocument();
    expect(sessionStorage.length).toBe(1);
    expect(await button("Release lock")).toBeInTheDocument();
    expect(space.writes().filter(isDelete)).toHaveLength(1);
  });
});
