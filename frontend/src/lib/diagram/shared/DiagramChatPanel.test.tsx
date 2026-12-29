// The helper's panel on the Diagrams page: TS-13 (positions), TS-20, TS-22
// (picking components) and TS-35 (plain text).
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { DiagramChat, SharedDiagram } from "../../api";
import { installSvgShims } from "../bpmn/svgShim";
import { mouse, paletteCreate, preloadViewerChunk, resetFakeDaemon, SAVED_PROCESS, type Answer, type Call } from "../bpmn/testHarness";
import { resetDiagramLibrary } from "../useDiagramLibrary";
import SharedDiagramsPage from "./SharedDiagramsPage";
import { fakeChat, message, part, proposal, PROVIDER } from "./testChat";
import { fakeSpace, refused, shared, UML_BODY } from "./testSpace";

// Mermaid cannot measure text here, so only the drawing is a stand-in. The
// checks before and after it are the real ones.
vi.mock("../../inboxMarkdown", async (original) => ({
  ...(await original<typeof import("../../inboxMarkdown")>()),
  renderMermaidSvg: async (source: string) => {
    if (!source.startsWith("flowchart")) throw new Error("not a diagram");
    return "<svg><g></g></svg>";
  },
}));

const ROOT = "/api/diagram-chat";
const LAYOUTS = join(__dirname, "../../../../../crates/common/tests/fixtures/bpmn/layout");

beforeAll(async () => {
  installSvgShims();
  await preloadViewerChunk();
  await import("./SharedUmlEditor");
  await import("./SharedBpmnEditor");
  await import("../bpmn/staging");
});
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  resetDiagramLibrary();
  vi.restoreAllMocks();
});

type User = ReturnType<typeof userEvent.setup>;

async function open(stored: SharedDiagram[], start: Partial<DiagramChat> = {}, before?: (call: Call) => Answer | undefined) {
  const chat = fakeChat(start);
  const space = fakeSpace(stored, (c) => before?.(c) ?? chat.answer(c));
  const user = userEvent.setup();
  render(<SharedDiagramsPage />);
  await user.click(screen.getByRole("button", { name: "Helper" }));
  await panel().findByText(/Nothing is saved until you apply it/);
  const sent = (end: string) =>
    space.calls.filter((c) => c.method === "POST" && c.url.startsWith(ROOT) && c.url.endsWith(end));
  return { chat, space, user, sent };
}

const panel = () => within(screen.getByRole("complementary", { name: "Diagram helper" }));
const card = (name = "Dispatch") => within(panel().getByRole("article", { name: `Proposal: ${name}` }));
const applyButton = () => card().getByRole("button", { name: "Apply" });
const reason = () => card().getAllByRole("status").at(-1)?.textContent;
const choose = async (user: User, title: string) =>
  user.click(await within(screen.getByRole("list", { name: "Shared diagrams" })).findByRole("button", { name: new RegExp(title) }));
const chatWith = (...proposals: DiagramChat["proposals"]): Partial<DiagramChat> => ({
  messages: [message("m1", "Here")],
  proposals,
});

const SERVER = {
  id: "01JFAKE0000000000000000C01",
  umlType: "node",
  name: "Server",
  stereotype: "",
  description: "",
  tags: [],
  properties: {},
  createdAt: "",
  updatedAt: "",
  revision: "r",
  valuesRevision: "v",
};
const withServer = (c: Call): Answer | undefined =>
  c.url === "/api/diagram-library" ? { status: 200, body: { entries: [SERVER], unreadable: [] } } : undefined;
const picks = (name: string) => within(panel().getByRole("group", { name }));
const write = (user: User, text: string) => user.type(panel().getByLabelText("Message"), text);
const send = (user: User) => user.click(panel().getByRole("button", { name: "Send" }));

describe("sending", () => {
  it("TS-22 asks about the chosen diagram, with the picked targets and components", async () => {
    const [one, two] = [shared(), shared({ title: "Returns" })];
    const { user, sent } = await open([one, two], {}, withServer);
    await choose(user, "Dispatch");
    expect(panel().getByText("About: Dispatch")).toBeInTheDocument();
    await user.click(picks("Other diagrams it may change").getByLabelText("Returns"));
    await user.click(picks("Shared components to use").getByLabelText("Server (node)"));
    const allow = panel().getByLabelText(/Changes that need no tick/);
    await user.selectOptions(allow, two.id);
    await write(user, "Rename it");
    await send(user);
    await waitFor(() => expect(sent("/messages")).toHaveLength(1));
    expect(sent("/messages")[0].body).toEqual({
      text: "Rename it",
      selectedId: one.id,
      targetIds: [two.id],
      componentIds: [SERVER.id],
      allowChanges: two.id,
    });
    await waitFor(() => expect(panel().getByLabelText("Message")).toHaveValue(""));
    expect(allow).toHaveValue("");
  });

  it("keeps the text when it is refused, and sends it once the item is allowed", async () => {
    const item = { kind: "diagram" as const, id: "d1", title: "Visits", revision: "r1", provider: PROVIDER };
    let isAllowed = false;
    const { user, sent } = await open([shared()], {}, (c) => {
      if (c.url.endsWith("/grants")) isAllowed = true;
      return c.url.endsWith("/messages") && !isAllowed ? refused(409, "needs_grant", { items: [item] }) : undefined;
    });
    await write(user, "Look");
    await send(user);
    const asked = within(await panel().findByRole("region", { name: "Not sent" }));
    expect(asked.getByText("Diagram: Visits")).toBeInTheDocument();
    expect(panel().getByLabelText("Message")).toHaveValue("Look");
    await user.click(asked.getByRole("button", { name: "Allow sending" }));
    await waitFor(() => expect(panel().queryByRole("region", { name: "Not sent" })).toBeNull());
    expect(sent("/grants")[0].body).toEqual({ kind: "diagram", id: "d1", revision: "r1", provider: PROVIDER });
    await send(user);
    await waitFor(() => expect(panel().getByLabelText("Message")).toHaveValue(""));
  });

  /** Answer `/messages` only once released. */
  const holdMessages = () => {
    const answer = globalThis.fetch;
    let release = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    globalThis.fetch = async (...args) => {
      if (String(args[0]).endsWith("/messages")) await held;
      return answer(...args);
    };
    return { release, restore: () => void (globalThis.fetch = answer) };
  };
  const ofMessage = { kind: "message" as const, id: null, title: "Your message", revision: "a".repeat(64), provider: PROVIDER };
  const notSent = () => panel().queryByRole("region", { name: "Not sent" });
  const refuses = (items: unknown[]) => (c: Call) =>
    c.url.endsWith("/messages") ? refused(409, "needs_grant", { items }) : undefined;

  it("offers a message's permission only while that text is there", async () => {
    const { user } = await open([shared()], {}, refuses([ofMessage]));
    await write(user, "MRN one");
    await send(user);
    expect(await panel().findByRole("button", { name: "Allow sending" })).toBeInTheDocument();
    await write(user, "!");
    expect(notSent()).toBeNull();
    expect(panel().queryByRole("alert")).toBeNull();
    await user.type(panel().getByLabelText("Message"), "{Backspace}");
    expect(notSent()).not.toBeNull();
  });

  it("offers a diagram's permission only while it is chosen", async () => {
    const [one, two] = [shared(), shared({ title: "Returns" })];
    const item = { kind: "diagram" as const, id: one.id, title: one.title, revision: "r1", provider: PROVIDER };
    const { user } = await open([one, two], {}, refuses([item]));
    await choose(user, "Dispatch");
    await write(user, "Look");
    await send(user);
    await waitFor(() => expect(notSent()).not.toBeNull());
    await write(user, " again");
    expect(notSent()).not.toBeNull();
    await choose(user, "Returns");
    expect(notSent()).toBeNull();
  });

  it("does not offer a late refusal for text that was replaced", async () => {
    const { user, sent } = await open([shared()], {}, refuses([ofMessage]));
    await write(user, "MRN one");
    const held = holdMessages();
    await send(user);
    await user.clear(panel().getByLabelText("Message"));
    await write(user, "Something else");
    held.release();
    await waitFor(() => expect(sent("/messages")).toHaveLength(1));
    await waitFor(() => expect(panel().getByRole("button", { name: "Send" })).toBeEnabled());
    expect(notSent()).toBeNull();
    expect(panel().getByLabelText("Message")).toHaveValue("Something else");
    held.restore();
  });

  it("keeps what was typed while the message before it was sent", async () => {
    const { user, sent } = await open([shared()]);
    await write(user, "First");
    const held = holdMessages();
    await send(user);
    await user.clear(panel().getByLabelText("Message"));
    await write(user, "Second");
    held.release();
    await waitFor(() => expect(sent("/messages")).toHaveLength(1));
    await waitFor(() => expect(panel().getByRole("button", { name: "Send" })).toBeEnabled());
    expect(panel().getByLabelText("Message")).toHaveValue("Second");
    held.restore();
  });

  it("waits for the running turn, then shows the answer", async () => {
    const turn = { messageId: "m0", startedAt: "2026-12-25T00:00:00.000Z", isWaiting: true };
    const { chat, user } = await open([shared()], { turn });
    expect(await panel().findByText("Waiting for a free agent…")).toBeInTheDocument();
    await write(user, "More");
    expect(panel().getByRole("button", { name: "Send" })).toBeDisabled();
    expect(panel().getByText("The helper is answering.")).toBeInTheDocument();
    chat.state.chat = { ...chat.state.chat, turn: null, messages: [message("m1", "All done")] };
    expect(await panel().findByText("All done", {}, { timeout: 4000 })).toBeInTheDocument();
    expect(panel().getByRole("button", { name: "Send" })).toBeEnabled();
    expect(panel().getByLabelText("Message")).toHaveValue("More");
  });

  it("scrolls to a new message where scrolling returns a promise, as in Chrome", async () => {
    const scroll = vi.fn(() => Promise.resolve());
    Element.prototype.scrollIntoView = scroll as unknown as typeof Element.prototype.scrollIntoView;
    try {
      const { chat, user } = await open([shared()]);
      chat.state.chat = { ...chat.state.chat, messages: [message("m1", "First")] };
      await write(user, "Hi");
      await send(user);
      expect(await panel().findByText("First")).toBeInTheDocument();
      expect(scroll.mock.calls.length).toBeGreaterThan(1);
    } finally {
      Reflect.deleteProperty(Element.prototype, "scrollIntoView");
    }
  });

  it("says why the helper cannot run", async () => {
    const { user } = await open([shared()], { provider: null, providerProblem: "claude is not installed." });
    await write(user, "Hi");
    expect(panel().getByText("claude is not installed.")).toBeInTheDocument();
    expect(panel().getByRole("button", { name: "Send" })).toBeDisabled();
  });

  it("TS-30 leaves the rest of the page working where the helper does not run", async () => {
    const why = "The helper does not run on this operating system yet.";
    const { space, user, sent } = await open([shared()], { provider: null, providerProblem: why });
    expect(panel().getByText(why)).toBeInTheDocument();
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await user.type(await screen.findByLabelText("Diagram title"), " two");
    await user.click(screen.getByRole("button", { name: "Save diagram" }));
    const shown = within(screen.getByRole("region", { name: "Diagram" }));
    expect(await shown.findByRole("heading", { name: "Dispatch two" })).toBeInTheDocument();
    expect(space.writes()).toHaveLength(1);
    expect(sent("")).toHaveLength(0);
  });
});

describe("consent", () => {
  it("lists what was withheld, takes a permission back and clears", async () => {
    const base = { kind: "diagram" as const, revision: "r1", provider: PROVIDER, createdAt: "" };
    const { space, user } = await open([shared()], {
      messages: [message("m1", "Answer")],
      withheld: [{ kind: "component", id: "c1", title: "Ward list", revision: "r1", provider: PROVIDER }],
      grants: [
        { ...base, id: "g1", itemId: "d1", endedAt: "", endedWhy: "changed" },
        { ...base, id: "g2", itemId: "d2", endedAt: "", endedWhy: "revoked" },
      ],
    });
    expect(panel().getByText("Component: Ward list")).toBeInTheDocument();
    const given = within(panel().getByRole("list", { name: "Permissions" }));
    const takeBack = given.getAllByRole("button", { name: "Take back" });
    expect(takeBack).toHaveLength(1);
    await user.click(takeBack[0]);
    await waitFor(() => expect(space.calls.some((c) => c.method === "DELETE" && c.url === `${ROOT}/grants/g1`)).toBe(true));
    await user.click(panel().getByRole("button", { name: "Clear" }));
    expect(space.calls.some((c) => c.method === "DELETE" && c.url === ROOT)).toBe(false);
    await user.click(panel().getByRole("button", { name: "Confirm clear" }));
    await waitFor(() => expect(panel().queryByText("Answer")).toBeNull());
  });
});

describe("deciding (TS-20)", () => {
  it("needs every tick, with nothing ticked and no way to tick all", async () => {
    const stored = shared({ id: "d1" });
    const parts = [part("a"), part("b", { action: "removed", after: undefined }), part("c", { action: "added", needsApproval: false })];
    const { chat, space, user, sent } = await open([stored], chatWith(proposal({ parts })));
    expect(card().getByText("Change to: Dispatch")).toBeInTheDocument();
    expect(card().getByRole("figure", { name: "Diagram: Dispatch (proposed)" })).toBeInTheDocument();
    const boxes = card().getAllByRole("checkbox");
    expect(boxes).toHaveLength(2);
    for (const box of boxes) expect(box).not.toBeChecked();
    expect(card().queryByText(/all/i)).toBeNull();
    expect(card().getByText("Removes line b")).toBeInTheDocument();
    expect(card().getByText("Adds line c")).toBeInTheDocument();
    await waitFor(() => expect(reason()).toBe("2 changes are not ticked."));
    await user.click(boxes[0]);
    expect(applyButton()).toBeDisabled();
    await user.click(boxes[1]);
    expect(applyButton()).toBeEnabled();

    space.change({ ...stored, body: UML_BODY.replace("Van", "Truck"), revision: "r2" });
    await user.click(applyButton());
    await waitFor(() => expect(card().getByText("Applied")).toBeInTheDocument());
    expect(sent("/apply")[0].body).toEqual({
      bodyHash: "h1",
      approvedChangeIds: ["a", "b"],
      confirmSensitive: false,
      confirmUnrequested: false,
    });
    // The page shows what was saved.
    const shown = within(screen.getByRole("region", { name: "Diagram" }));
    expect(await shown.findByRole("heading", { name: "Dispatch" })).toBeInTheDocument();
    expect(chat.state.chat.proposals[0].state).toBe("applied");
  });

  it("asks before it changes a diagram that was not picked, or saves sensitive text", async () => {
    const { user, sent } = await open([shared()], chatWith(proposal({ parts: [], isUnrequested: true, sensitive: ["mrn"] })));
    await waitFor(() => expect(reason()).toBe("Confirm that this diagram may be changed."));
    await user.click(card().getByLabelText(/You did not pick this diagram/));
    expect(reason()).toBe("Confirm that the sensitive text may be saved.");
    await user.click(card().getByLabelText(/sensitive text \(mrn\)/));
    await user.click(applyButton());
    await waitFor(() => expect(sent("/apply")).toHaveLength(1));
    expect(sent("/apply")[0].body).toMatchObject({ confirmSensitive: true, confirmUnrequested: true });
  });

  it("asks when only the daemon finds sensitive text", async () => {
    let first = true;
    const { user } = await open([shared()], chatWith(proposal({ parts: [] })), (c) => {
      if (!c.url.endsWith("/apply") || !first) return undefined;
      first = false;
      return refused(422, "sensitive_content", { findings: [{ category: "likely_phi", kind: "ssn", location: "title" }] });
    });
    await waitFor(() => expect(applyButton()).toBeEnabled());
    await user.click(applyButton());
    await user.click(await card().findByLabelText(/sensitive text \(ssn\)/));
    await user.click(applyButton());
    await waitFor(() => expect(card().getByText("Applied")).toBeInTheDocument());
  });

  it("is ignored, and refused or stale ones only give their reason", async () => {
    const others = [
      proposal({ id: "p2", title: "Two", state: "refused", body: null, parts: [], reason: "It cannot be used: it changes nothing." }),
      proposal({ id: "p3", title: "Three", state: "stale", body: null, parts: [], reason: "The diagram changed." }),
    ];
    const { user } = await open([shared()], chatWith(proposal(), ...others));
    for (const [name, text] of [["Two", /changes nothing/], ["Three", /The diagram changed/]] as const) {
      expect(card(name).getByText(text)).toBeInTheDocument();
      expect(card(name).queryByRole("button")).toBeNull();
    }
    await user.click(card().getByRole("button", { name: "Ignore" }));
    await waitFor(() => expect(card().getByText("Ignored")).toBeInTheDocument());
  });

  it("waits for unsaved changes in the open editor, and keeps the typed message", async () => {
    const stored = shared({ id: "d1" });
    const { user } = await open([stored], chatWith(proposal({ parts: [] })));
    await choose(user, "Dispatch");
    await write(user, "Later");
    await waitFor(() => expect(applyButton()).toBeEnabled());
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    const title = await screen.findByLabelText("Diagram title");
    expect(applyButton()).toBeEnabled();
    await user.type(title, "!");
    await waitFor(() => expect(reason()).toBe("Save or discard your changes to this diagram first."));
    expect(applyButton()).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    await user.click(screen.getByRole("button", { name: "Discard" }));
    await waitFor(() => expect(applyButton()).toBeEnabled());
    expect(panel().getByLabelText("Message")).toHaveValue("Later");
    await user.click(screen.getByRole("button", { name: "Helper" }));
    await user.click(screen.getByRole("button", { name: "Helper" }));
    expect(panel().getByLabelText("Message")).toHaveValue("Later");
  });

  const assessed = SAVED_PROCESS.replace('name="Triage"', 'name="Assess"');
  it.each([
    { type: "uml" as const, before: UML_BODY, after: UML_BODY.replace("Van", "Truck"), old: "Van", now: "Truck", save: /Truck/ },
    { type: "diagram" as const, before: SAVED_PROCESS, after: assessed, old: "Triage", now: "Assess", save: /Assess/ },
  ])("keeps the $type editor open, on what was applied", async ({ type, before, after, old, now, save }) => {
    const stored = shared({ id: "d1", type, body: before });
    const { space, user } = await open([stored], chatWith(proposal({ type, body: after, parts: [] })));
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    const main = within(screen.getByRole("main"));
    await waitFor(() => expect(main.getAllByText(old).length).toBeGreaterThan(0));
    await waitFor(() => expect(applyButton()).toBeEnabled());

    space.change({ ...stored, title: "Dispatch two", body: after, revision: "r2" });
    await user.click(applyButton());
    await waitFor(() => expect(screen.getByLabelText("Diagram title")).toHaveValue("Dispatch two"));
    await waitFor(() => expect(main.getAllByText(now).length).toBeGreaterThan(0));
    expect(panel().getByText("About: Dispatch two")).toBeInTheDocument();

    // Nothing is unsaved, and the next save replaces what was applied.
    await user.type(screen.getByLabelText("Description"), "!");
    await user.click(screen.getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(space.writes()).toHaveLength(1));
    expect(space.writes()[0].body).toMatchObject({ title: "Dispatch two", expectedRevision: "r2" });
    expect(String(space.writes()[0].body?.body)).toMatch(save);
  });

  const UNSAVED = "Save or discard your changes to this diagram first.";
  const typeLabel = async () => {
    const task = await waitFor(() => {
      const found = document.querySelector('main [data-element-id="Task_1"]');
      expect(found).not.toBeNull();
      return found!;
    });
    mouse("dblclick", task, 240, 118);
    const label = document.querySelector<HTMLElement>("main .djs-direct-editing-content")!;
    label.innerText = "Half typed";
    return label;
  };

  it.each([
    { type: "uml" as const, body: "classDiagram\n  class Parcel\n", edit: (user: User) => user.click(screen.getByRole("button", { name: "+ Class" })) },
    { type: "diagram" as const, body: SAVED_PROCESS, edit: async () => paletteCreate(document.querySelector("main")!, "create.task", 420, 310) },
  ])("does not apply over a $type drawing with unsaved edits", async ({ type, body, edit }) => {
    // Its own preview need not draw: unsaved edits are named first.
    const { sent, user } = await open([shared({ id: "d1", type, body })], chatWith(proposal({ type, body, parts: [] })));
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    if (type === "uml") await screen.findByRole("button", { name: "+ Class" });
    else await waitFor(() => expect(document.querySelector('main [data-element-id="Task_1"]')).not.toBeNull());
    expect(reason()).not.toBe(UNSAVED);
    await edit(user);
    await waitFor(() => expect(reason()).toBe(UNSAVED));
    await user.click(applyButton());
    expect(sent("/apply")).toHaveLength(0);
    expect(screen.getByLabelText("Diagram title")).toBeInTheDocument();
  });

  it("does not apply while a BPMN name is being typed", async () => {
    const after = assessed;
    const { sent, user } = await open(
      [shared({ id: "d1", type: "diagram", body: SAVED_PROCESS })],
      chatWith(proposal({ type: "diagram", body: after, parts: [] })),
    );
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    await waitFor(() => expect(applyButton()).toBeEnabled());
    const label = await typeLabel();
    await waitFor(() => expect(reason()).toBe(UNSAVED));
    await user.click(applyButton());
    expect(sent("/apply")).toHaveLength(0);
    expect(document.querySelector("main .djs-direct-editing-content")).toBe(label);

    // Escape gives the name up, and Apply is offered again.
    label.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", keyCode: 27, bubbles: true } as KeyboardEventInit));
    await waitFor(() => expect(applyButton()).toBeEnabled());
  });

  it("waits for a UML name being typed before it shows what was applied", async () => {
    const stored = shared({ id: "d1" });
    const { space, user } = await open([stored], chatWith(proposal({ parts: [] })));
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    await waitFor(() => expect(applyButton()).toBeEnabled());
    const answer = globalThis.fetch;
    let release = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    globalThis.fetch = async (...args) => {
      await held;
      return answer(...args);
    };
    space.change({ ...stored, body: UML_BODY.replace("Van", "Truck"), revision: "r2" });
    await user.click(applyButton());
    fireEvent.doubleClick(within(screen.getByRole("dialog", { name: "Diagram editor" })).getByText("Parcel"));
    const name = screen.getByLabelText("Node label");
    await user.clear(name);
    await user.type(name, "Crate");
    release();
    await waitFor(() => expect(card().getByText("Applied")).toBeInTheDocument());
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(screen.getByLabelText("Node label")).toHaveValue("Crate");
    await user.keyboard("{Enter}");
    await user.click(screen.getByRole("button", { name: "Save diagram" }));
    expect(await screen.findByText(/changed since you opened it/)).toBeInTheDocument();
    expect(String(space.writes()[0].body?.body)).toMatch(/Crate/);
    globalThis.fetch = answer;
  });

  it("shows what was applied once a field is left unchanged", async () => {
    const stored = shared({ id: "d1" });
    const { space, user } = await open([stored], chatWith(proposal({ parts: [] })));
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    await waitFor(() => expect(applyButton()).toBeEnabled());
    space.change({ ...stored, title: "Dispatch two", revision: "r2" });
    applyButton().click();
    await user.click(screen.getByLabelText("Diagram title"));
    await waitFor(() => expect(card().getByText("Applied")).toBeInTheDocument());
    await user.tab();
    await waitFor(() => expect(screen.getByLabelText("Diagram title")).toHaveValue("Dispatch two"));
  });

  it.each([
    { type: "uml" as const, body: UML_BODY },
    { type: "diagram" as const, body: SAVED_PROCESS },
  ])("shows a proposed $type change full screen before it is applied", async ({ type, body }) => {
    const { sent, user } = await open([shared({ id: "d1", type, body })], chatWith(proposal({ type, body, parts: [part("a")] })));
    await user.click(card().getByRole("checkbox"));
    await waitFor(() => expect(applyButton()).toBeEnabled());
    const preview = () => card().getByRole("figure", { name: "Diagram: Dispatch (proposed)" });
    expect(preview()).toHaveAttribute("data-fullscreen", "false");
    await user.click(within(preview()).getByRole("button", { name: "Full screen" }));
    expect(preview()).toHaveAttribute("data-fullscreen", "true");
    expect(within(preview()).getByText("Dispatch (proposed)")).toBeInTheDocument();
    await user.keyboard("{Escape}");
    expect(preview()).toHaveAttribute("data-fullscreen", "false");
    // Looking decides nothing, and forgets nothing.
    expect(card().getByRole("checkbox")).toBeChecked();
    expect(applyButton()).toBeEnabled();
    expect(sent("/apply")).toHaveLength(0);
  });

  it("keeps the editor full screen when a proposal is applied, until it is closed", async () => {
    const stored = shared({ id: "d1", type: "diagram", body: SAVED_PROCESS });
    const { space, user } = await open([stored], chatWith(proposal({ type: "diagram", body: assessed, parts: [] })));
    const editor = () => screen.getByRole("region", { name: /^Diagram editor/ });
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    await user.click(within(editor()).getByRole("button", { name: "Full screen" }));
    await waitFor(() => expect(applyButton()).toBeEnabled());
    space.change({ ...stored, title: "Dispatch two", body: assessed, revision: "r2" });
    await user.click(applyButton());
    await waitFor(() => expect(screen.getByLabelText("Diagram title")).toHaveValue("Dispatch two"));
    expect(editor()).toHaveAttribute("data-fullscreen", "true");
    await user.click(within(editor()).getByRole("button", { name: "Exit full screen" }));
    expect(editor()).toHaveAttribute("data-fullscreen", "false");
    await user.click(within(editor()).getByRole("button", { name: "Full screen" }));
    await user.click(screen.getByRole("button", { name: "Close editor" }));
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    expect(editor()).toHaveAttribute("data-fullscreen", "false");
  });

  it("keeps an edit made while a proposal is being applied", async () => {
    const stored = shared({ id: "d1" });
    const { space, user } = await open([stored], chatWith(proposal({ parts: [] })));
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    const title = await screen.findByLabelText("Diagram title");
    await waitFor(() => expect(applyButton()).toBeEnabled());

    // Hold the answers back until the edit is made.
    let release = () => {};
    const held = new Promise<void>((resolve) => (release = resolve));
    const answer = globalThis.fetch;
    globalThis.fetch = async (...args) => {
      await held;
      return answer(...args);
    };
    space.change({ ...stored, body: UML_BODY.replace("Van", "Truck"), revision: "r2" });
    await user.click(applyButton());
    await user.type(title, " mine");
    release();
    await waitFor(() => expect(card().getByText("Applied")).toBeInTheDocument());
    await waitFor(() => expect(space.calls.filter((c) => c.url === "/api/diagrams/d1").length).toBeGreaterThan(1));
    expect(screen.getByLabelText("Diagram title")).toHaveValue("Dispatch mine");
    await user.click(screen.getByRole("button", { name: "Save diagram" }));
    expect(await screen.findByText(/changed since you opened it/)).toBeInTheDocument();
    globalThis.fetch = answer;
  });

  it("closes the editor when what was applied cannot be read", async () => {
    let gone = false;
    const { user } = await open([shared({ id: "d1" })], chatWith(proposal({ parts: [] })), (c) =>
      gone && c.url === "/api/diagrams/d1" ? refused(500, "diagrams_unavailable") : undefined,
    );
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Edit" }));
    await screen.findByLabelText("Diagram title");
    await waitFor(() => expect(applyButton()).toBeEnabled());
    gone = true;
    await user.click(applyButton());
    await waitFor(() => expect(screen.queryByLabelText("Diagram title")).toBeNull());
    const shown = within(screen.getByRole("region", { name: "Diagram" }));
    expect(await shown.findByRole("alert")).toBeInTheDocument();
  });

  const address = "https://evil.invalid/x";
  it.each([
    ["uml", "a remote image", `flowchart LR\n  A@{ img: "${address}" }`],
    ["uml", "text that is no diagram", "nonsense {"],
    ["diagram", "a remote colour", SAVED_PROCESS.replace('bpmnElement="Task_1">', `bpmnElement="Task_1" xmlns:c="http://bpmn.io/schema/bpmn/biocolor/1.0" c:fill="url(${address})">`)],
    ["diagram", "text that is not BPMN", "<script>window.__pwned=1</script>"],
  ])("does not apply %s with %s", async (type, _name, body) => {
    await open([shared()], chatWith(proposal({ type, body, parts: [] })));
    await waitFor(() => expect(reason()).toMatch(/preview could not be drawn/));
    expect(applyButton()).toBeDisabled();
    expect(document.querySelector("article script, article img, article image")).toBeNull();
    for (const el of document.querySelectorAll("*")) {
      for (const a of el.attributes) expect(a.value).not.toContain("evil.invalid");
    }
  });
});

describe("a new BPMN diagram without layout (TS-13)", () => {
  it.each(["flat", "subprocess", "nested"])("%s: is previewed and applied with positions", async (name) => {
    const body = readFileSync(join(LAYOUTS, `${name}.bpmn`), "utf8");
    const made = proposal({ type: "diagram", isNew: true, title: "Fresh", body, parts: [], needsLayout: true });
    const { user, sent } = await open([shared()], chatWith(made));
    expect(card("Fresh").getByText("New diagram: Fresh")).toBeInTheDocument();
    const apply = card("Fresh").getByRole("button", { name: "Apply" });
    await waitFor(() => expect(apply).toBeEnabled());
    expect(document.querySelector('article [data-element-id="End_1"]')).not.toBeNull();
    await user.click(apply);
    await waitFor(() => expect(sent("/apply")).toHaveLength(1));
    expect(sent("/apply")[0].body?.positions).toEqual(JSON.parse(readFileSync(join(LAYOUTS, `${name}.json`), "utf8")));
  });

  it("says why it cannot be laid out", async () => {
    const body = SAVED_PROCESS.replace("<bpmn:process", '<bpmn:process id="q"/><bpmn:process');
    await open([shared()], chatWith(proposal({ type: "diagram", isNew: true, body, parts: [], needsLayout: true })));
    await waitFor(() => expect(reason()).toMatch(/could not be laid out: the file has 2 processes/));
    expect(applyButton()).toBeDisabled();
  });
});

describe("text from a model or a diagram (TS-35)", () => {
  it("is shown as it is", async () => {
    const hostile = '<img src=x onerror=1> [link](https://evil.invalid) **bold** <script>1</script>';
    const hostilePart = part("a", { name: hostile, before: hostile, after: hostile });
    await open([shared()], {
      messages: [message("m1", hostile), message("m2", hostile, { author: "error" })],
      proposals: [
        proposal({ title: hostile, parts: [hostilePart] }),
        proposal({ id: "p2", title: hostile, state: "refused", reason: hostile, body: null, parts: [] }),
      ],
      withheld: [{ kind: "diagram", id: "d", title: hostile, revision: "r", provider: PROVIDER }],
    });
    const aside = screen.getByRole("complementary", { name: "Diagram helper" });
    expect(panel().getAllByText(hostile, { exact: true }).length).toBeGreaterThanOrEqual(5);
    expect(aside.querySelector("a, img, script, strong")).toBeNull();
  });
});
