// The helper works on local diagrams only: nothing remote reaches it, and
// going to the remote diagrams and back loses nothing of it.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { DiagramChat } from "../../api";
import { installSvgShims } from "../bpmn/svgShim";
import { preloadViewerChunk, resetFakeDaemon } from "../bpmn/testHarness";
import { resetDiagramLibrary } from "../useDiagramLibrary";
import SharedDiagramsPage from "./SharedDiagramsPage";
import { fakeRemote, lockKey, othersLock, remote } from "./remoteTestSpace";
import { fakeChat, message, part, proposal } from "./testChat";
import { shared, UML_BODY } from "./testSpace";

vi.mock("../../inboxMarkdown", async (original) => ({
  ...(await original<typeof import("../../inboxMarkdown")>()),
  renderMermaidSvg: async () => "<svg><g></g></svg>",
}));

beforeAll(async () => {
  installSvgShims();
  await preloadViewerChunk();
  await import("./SharedUmlEditor");
});
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  resetDiagramLibrary();
  sessionStorage.clear();
  vi.restoreAllMocks();
});

type User = ReturnType<typeof userEvent.setup>;

const LOCAL = shared({ id: "d1" });
const REMOTE = remote({ id: "r1", body: UML_BODY.replace("Parcel", "Container"), ...othersLock() });
const OWN = remote({ id: "r2", title: "Customs" });

async function open(start: Partial<DiagramChat> = {}) {
  const chat = fakeChat(start);
  const space = fakeRemote([REMOTE, OWN], { local: [LOCAL], before: chat.answer });
  const user = userEvent.setup();
  render(<SharedDiagramsPage />);
  await screen.findByRole("button", { name: "Remote" });
  await user.click(screen.getByRole("button", { name: "Helper" }));
  await panel().findByText(/Nothing is saved until you apply it/);
  const chatCalls = () => space.calls.filter((c) => c.url.startsWith("/api/diagram-chat"));
  return { chat, space, user, chatCalls };
}

const helper = () => screen.getByRole("complementary", { name: "Diagram helper", hidden: true });
const panel = () => within(helper());
const isHidden = () => helper().parentElement!.className === "hidden";
const go = (user: User, place: "Local" | "Remote") => user.click(screen.getByRole("button", { name: place }));
const choose = async (user: User, title: string) =>
  user.click(await within(await screen.findByRole("list", { name: "Shared diagrams" })).findByRole("button", { name: new RegExp(title) }));
const applyButton = () => panel().getByRole("button", { name: "Apply", hidden: true });

describe("the helper and the remote diagrams", () => {
  it("is not offered for remote diagrams, and hides when they are shown", async () => {
    const { user } = await open();
    expect(isHidden()).toBe(false);
    await go(user, "Remote");
    await choose(user, "Shipping");
    expect(screen.queryByRole("button", { name: "Helper" })).toBeNull();
    expect(isHidden()).toBe(true);
    await go(user, "Local");
    expect(isHidden()).toBe(false);
    expect(screen.getByRole("button", { name: "Helper" })).toHaveAttribute("aria-pressed", "true");
  });

  it("is given no remote diagram and no lock, also not one held here", async () => {
    const { user, chatCalls } = await open();
    await go(user, "Remote");
    await choose(user, "Shipping");
    await screen.findByRole("heading", { name: "Shipping" });
    await choose(user, "Customs");
    await user.click(await screen.findByRole("button", { name: "Lock and edit" }));
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(sessionStorage.getItem(lockKey("r2"))).not.toBeNull();
    const isClean = (text: string) => expect(text).not.toMatch(/Shipping|Customs|Container|Thandi|this-machine|lock|"r[12]"/i);
    isClean(helper().outerHTML);

    await go(user, "Local");
    await choose(user, "Dispatch");
    isClean(helper().outerHTML);
    await user.type(panel().getByLabelText("Message"), "Rename it");
    await user.click(panel().getByRole("button", { name: "Send" }));
    await waitFor(() => expect(chatCalls().some((c) => c.method === "POST")).toBe(true));
    const post = chatCalls().find((c) => c.method === "POST")!;
    expect(post.body).toMatchObject({ selectedId: "d1", targetIds: [], componentIds: [] });
    for (const call of chatCalls()) isClean(JSON.stringify([call.url, call.body, call.headers]));
  });

  it("keeps the typed message and the ticks", async () => {
    const { user } = await open({ messages: [message("m1", "Here")], proposals: [proposal({ parts: [part("a"), part("b")] })] });
    await user.type(panel().getByLabelText("Message"), "Later");
    await user.click(panel().getAllByRole("checkbox")[0]);
    await go(user, "Remote");
    await choose(user, "Shipping");
    await go(user, "Local");
    expect(panel().getByLabelText("Message")).toHaveValue("Later");
    const boxes = panel().getAllByRole("checkbox");
    expect(boxes[0]).toBeChecked();
    expect(boxes[1]).not.toBeChecked();
  });

  it("applies a proposal to its local diagram only, also when remote ones are shown before it is done", async () => {
    const { user, chat, space } = await open({ messages: [message("m1", "Here")], proposals: [proposal({ parts: [] })] });
    let finish = () => {};
    const held = new Promise<void>((resolve) => (finish = resolve));
    const answered = fetch;
    vi.stubGlobal("fetch", async (url: string, init?: RequestInit) => {
      if (url.endsWith("/apply")) await held;
      return answered(url, init);
    });
    await waitFor(() => expect(applyButton()).toBeEnabled());
    await user.click(applyButton());
    await go(user, "Remote");
    await choose(user, "Shipping");
    await screen.findByRole("heading", { name: "Shipping" });
    finish();
    await waitFor(() => expect(chat.state.chat.proposals[0].state).toBe("applied"));

    const applied = space.calls.filter((c) => c.url.endsWith("/apply"));
    expect(applied.map((c) => c.url)).toEqual(["/api/diagram-chat/proposals/p1/apply"]);
    expect(space.writes()).toEqual([]);
    expect(space.find("r1")).toEqual(REMOTE);
    expect(screen.getByRole("heading", { name: "Shipping" })).toBeInTheDocument();
    await go(user, "Local");
    expect(await screen.findByRole("heading", { name: "Dispatch" })).toBeInTheDocument();
  });

  it("does not let you leave an open editor for the other place", async () => {
    const { user } = await open();
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await user.type(await screen.findByLabelText("Diagram title"), "!");
    expect(screen.getByRole("button", { name: "Remote" })).toBeDisabled();
    await go(user, "Remote");
    expect(screen.getByLabelText("Diagram title")).toHaveValue("Dispatch!");
    expect(isHidden()).toBe(false);
  });
});
