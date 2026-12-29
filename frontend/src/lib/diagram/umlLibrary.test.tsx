// The component library on the canvas and in the notes panel.
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { InboxNote, LibraryComponent } from "../api";
import NotesPanel from "../NotesPanel";
import RequestFullscreen from "../RequestFullscreen";
import { installSvgShims } from "./bpmn/svgShim";
import { fakeDaemon, resetFakeDaemon, type Answer, type Call } from "./bpmn/testHarness";
import { resetDiagramLibrary } from "./useDiagramLibrary";

const ID = "01JFAKE0000000000000000001";
const NEW_ID = "01JFAKE0000000000000000009";
const rev = (c: string) => c.repeat(40);
const entry = (over: Partial<LibraryComponent> = {}): LibraryComponent => ({
  id: ID, umlType: "swimlane", name: "Sangoma", stereotype: "", description: "Healer", tags: ["people"],
  properties: { site: "Demo" }, createdAt: "", updatedAt: "", revision: rev("a"), valuesRevision: rev("b"), ...over,
});

const activity = (extra: string[] = []) =>
  [
    "flowchart TB",
    "  %% sebenza:kind activity",
    "  %% sebenza:format 1",
    '  subgraph l1 ["«swimlane» Lane one"]',
    '    a1("«action» Greet")',
    "  end",
    '  d1{"Serious?"}',
    "  a1 --> d1",
    '  %% sebenza:layout {"l1":[0,0,240,400],"a1":[40,60],"d1":[300,100]}',
    ...extra,
  ].join("\n");
const LINKED = activity([`  %% sebenza:element l1 {"properties":["site: Old"],"component":{"id":"${ID}","valuesRevision":"${rev("b")}"}}`]);
const uml = (body: string, id = "u1", title = "Visit"): InboxNote => ({ id, type: "uml", title, body, hash: `h-${id}` });

/** A daemon with a library in memory. `refuse` may answer a write first. */
function daemon(start: LibraryComponent[], refuse: (call: Call) => Answer | null = () => null) {
  const state = { entries: start, unreadable: [] as { id: string; reason: string }[], down: false };
  const calls = fakeDaemon((call) => {
    const { method, url } = call;
    if (!url.startsWith("/api/diagram-library")) {
      if (method === "GET") return { status: 200, body: {} };
      return { status: method === "POST" ? 201 : 200, body: { notes: [], listHash: "lh2" } };
    }
    if (method === "GET") return state.down ? { status: 500, body: { error: "disk" } } : { status: 200, body: { entries: state.entries, unreadable: state.unreadable } };
    const refused = refuse(call);
    if (refused) return refused;
    const id = url.split("/")[3]?.split("?")[0];
    const { expectedRevision: _r, confirmSensitive: _c, ...fields } = (call.body ?? {}) as Record<string, unknown>;
    if (method === "POST") {
      const saved = entry({ id: NEW_ID, ...fields, valuesRevision: rev("e") } as Partial<LibraryComponent>);
      state.entries = [...state.entries, saved];
      return { status: 201, body: saved };
    }
    if (method === "PUT") {
      const saved = { ...state.entries.find((e) => e.id === id)!, ...fields, revision: rev("f"), valuesRevision: rev("f") } as LibraryComponent;
      state.entries = state.entries.map((e) => (e.id === id ? saved : e));
      return { status: 200, body: saved };
    }
    state.entries = state.entries.filter((e) => e.id !== id);
    return { status: 204, body: null };
  });
  return { calls, state };
}

beforeAll(() => installSvgShims());
beforeEach(() => resetDiagramLibrary());
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetFakeDaemon();
});

type User = ReturnType<typeof userEvent.setup>;
const LONG = { timeout: 5000 };
const writes = (calls: Call[], path: string) => calls.filter((c) => c.method !== "GET" && c.url.startsWith(path));

function show(notes: InboxNote[], readOnly = false) {
  render(<NotesPanel draftId="01D" notes={notes} listHash="lh" onchange={vi.fn()} readOnly={readOnly} />);
  return userEvent.setup();
}
async function open(body: string) {
  const user = show([uml(body)]);
  await user.click(within(screen.getByRole("region", { name: "Note: Visit" })).getByRole("button", { name: "Edit" }));
  const box = await screen.findByRole("dialog", { name: "Diagram editor" }, LONG);
  return { user, box };
}
const element = (box: HTMLElement, id: string) => box.querySelector<HTMLElement>(`.react-flow__node[data-id="${id}"]`)!;
const select = (box: HTMLElement, id: string) => fireEvent.click(element(box, id));
const inspector = () => screen.getByRole("complementary", { name: "Inspector" });
const library = (box: HTMLElement) => within(within(box).getByRole("complementary", { name: "Component library" }));
async function savedBody(user: User, calls: Call[]) {
  await user.click(screen.getByRole("button", { name: "Save diagram" }));
  await waitFor(() => expect(writes(calls, "/api/inbox")).toHaveLength(1));
  return String(writes(calls, "/api/inbox")[0].body?.body);
}

describe("saving to the library", () => {
  it("TS-24 saves the element and links it", async () => {
    const { calls } = daemon([]);
    const { user, box } = await open(activity());
    select(box, "l1");
    await user.click(within(inspector()).getByRole("button", { name: "Save to library" }));
    const form = within(within(inspector()).getByRole("form", { name: "Save to library" }));
    expect(form.getByLabelText("Component name")).toHaveValue("Lane one");
    await user.clear(form.getByLabelText("Component name"));
    await user.type(form.getByLabelText("Component name"), "Sangoma");
    await user.type(form.getByLabelText("Description"), "Healer");
    await user.type(form.getByLabelText("Tags"), "people, clinic");
    await user.click(form.getByRole("button", { name: "+ Property" }));
    await user.type(form.getByLabelText("Property 1 name"), "site");
    await user.type(form.getByLabelText("Property 1 value"), "Demo");
    await user.click(form.getByRole("button", { name: "Save component" }));
    await waitFor(() => expect(within(inspector()).getByText(/linked to the library/i)).toBeInTheDocument());
    const sent = writes(calls, "/api/diagram-library");
    expect(sent).toHaveLength(1);
    expect(sent[0].body).toEqual({ umlType: "swimlane", name: "Sangoma", stereotype: "", description: "Healer", tags: ["people", "clinic"], properties: { site: "Demo" } });
    const body = await savedBody(user, calls);
    expect(body).toContain("«swimlane» Sangoma");
    expect(body).toContain(`"component":{"id":"${NEW_ID}","valuesRevision":"${rev("e")}"}`);
    expect(body).not.toContain("Healer");
  });

  it("TS-25 is not offered for a decision", async () => {
    daemon([]);
    const { box } = await open(activity());
    select(box, "d1");
    expect(within(inspector()).getByLabelText("Name")).toHaveValue("Serious?");
    expect(within(inspector()).queryByRole("button", { name: "Save to library" })).toBeNull();
  });

  async function taken() {
    const existing = entry({ stereotype: "healer" });
    const d = daemon([existing, entry({ id: "01JFAKE0000000000000000002", umlType: "action", name: "Lane one" })], (c) =>
      c.method === "POST" && c.body?.name === "Sangoma" ? { status: 409, body: { error: "taken", code: "name_taken", existing } } : null,
    );
    const o = await open(activity());
    await library(o.box).findByText("Sangoma");
    select(o.box, "l1");
    await o.user.click(within(inspector()).getByRole("button", { name: "Save to library" }));
    const form = within(within(inspector()).getByRole("form", { name: "Save to library" }));
    const name = form.getByLabelText("Component name");
    return { ...d, ...o, form, name };
  }

  it("TS-27 links the existing component after showing what it replaces", async () => {
    const { calls, user, form, name } = await taken();
    expect(form.getByText(/already the name of/i)).toHaveTextContent(/action/i);
    await user.clear(name);
    await user.type(name, "Sangoma");
    await user.click(form.getByRole("button", { name: "Save component" }));
    const alert = await form.findByRole("alert");
    expect(alert).toHaveTextContent("Lane one");
    expect(alert).toHaveTextContent("healer");
    expect(alert).toHaveTextContent("Demo");
    await user.click(within(alert).getByRole("button", { name: "Use existing" }));
    const body = await savedBody(user, calls);
    expect(body).toContain("«swimlane, healer» Sangoma");
    expect(body).toContain(ID);
    expect(writes(calls, "/api/diagram-library")).toHaveLength(1);
  });

  it("TS-27 saves once under another name", async () => {
    const { state, user, form, name } = await taken();
    await user.clear(name);
    await user.type(name, "Sangoma");
    await user.click(form.getByRole("button", { name: "Save component" }));
    await form.findByRole("alert");
    await user.type(name, " two");
    await user.click(form.getByRole("button", { name: "Save component" }));
    await waitFor(() => expect(state.entries.filter((e) => e.name === "Sangoma two")).toHaveLength(1));
  });

  it("TS-66 stores sensitive content only when confirmed, and keeps the input", async () => {
    const { calls, state } = daemon([], (c) => (c.method === "POST" && !c.body?.confirmSensitive ? { status: 422, body: { error: "phi", code: "sensitive_content", category: "likely_phi", location: "component line 2" } } : null));
    const { user, box } = await open(activity());
    select(box, "l1");
    await user.click(within(inspector()).getByRole("button", { name: "Save to library" }));
    const form = within(within(inspector()).getByRole("form", { name: "Save to library" }));
    await user.type(form.getByLabelText("Description"), "words");
    await user.click(form.getByRole("button", { name: "Save component" }));
    await user.click(within(await form.findByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
    expect(state.entries).toHaveLength(0);
    expect(form.getByLabelText("Description")).toHaveValue("words");
    await user.click(form.getByRole("button", { name: "Save component" }));
    await user.click(within(await form.findByRole("alertdialog")).getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(state.entries).toHaveLength(1));
    expect(writes(calls, "/api/diagram-library").map((c) => c.body?.confirmSensitive)).toEqual([undefined, undefined, true]);
  });
});

describe("placing components", () => {
  const entries = [entry(), entry({ id: "01JFAKE0000000000000000002", umlType: "device", name: "Tablet", tags: ["clinic"] }), entry({ id: "01JFAKE0000000000000000003", umlType: "artifact", name: "app.jar", tags: [] })];

  it("TS-28 and TS-31 searches, shows the saved type and places a linked copy", async () => {
    const { calls } = daemon(entries);
    const { user, box } = await open(activity());
    const lib = library(box);
    await lib.findByText("Sangoma");
    expect(lib.queryByText("app.jar")).toBeNull();
    expect(lib.getByText(/1 more/)).toHaveTextContent(/deployment/i);
    await user.type(lib.getByRole("searchbox"), "clinic");
    expect(lib.queryByText("Sangoma")).toBeNull();
    const place = lib.getByRole("button", { name: /^Place Tablet/ });
    expect(place).toHaveTextContent("Device");
    await user.click(place);
    const body = await savedBody(user, calls);
    expect(body).toMatch(/«swimlane» Tablet/);
    expect(body).toContain("01JFAKE0000000000000000002");
    // TS-59: description and tags stay out of what agents read.
    expect(body).not.toMatch(/Healer|clinic/);
  });

  it("TS-28 places a dragged component where it is dropped", async () => {
    const { calls } = daemon([entry({ umlType: "action", name: "Throw the bones" })]);
    const { user, box } = await open(activity());
    const place = await library(box).findByRole("button", { name: /^Place Throw/ });
    const data = new Map<string, string>();
    const dataTransfer = { setData: (t: string, v: string) => data.set(t, v), getData: (t: string) => data.get(t) ?? "", get types() { return [...data.keys()]; }, effectAllowed: "", dropEffect: "" };
    fireEvent.dragStart(place, { dataTransfer });
    const canvas = box.querySelector(".diagram-canvas")!;
    fireEvent.dragOver(canvas, { dataTransfer, clientX: 90, clientY: 200 });
    fireEvent.drop(canvas, { dataTransfer, clientX: 90, clientY: 200 });
    expect(await savedBody(user, calls)).toContain("«action» Throw the bones");
  });

  it("TS-30 offers retry when the list fails, and marks nothing", async () => {
    const { calls, state } = daemon([]);
    state.down = true;
    const { user, box } = await open(LINKED);
    const retry = await library(box).findByRole("button", { name: "Try again" });
    expect(element(box, "l1").querySelector("[data-library]")).toBeNull();
    await user.click(screen.getByRole("button", { name: "+ Action" }));
    state.down = false;
    state.entries = [entry()];
    await user.click(retry);
    expect(await library(box).findByText("Sangoma")).toBeInTheDocument();
    expect(await savedBody(user, calls)).toContain("«action» Action");
  });

  it("offers no library on kinds it does not cover", async () => {
    const { calls } = daemon(entries);
    const { box } = await open("classDiagram\n  class Order");
    expect(within(box).queryByRole("complementary", { name: "Component library" })).toBeNull();
    expect(calls.filter((c) => c.url.includes("diagram-library"))).toHaveLength(0);
  });
});

const mark = (root: HTMLElement) => root.querySelector("[data-library]")?.getAttribute("data-library");
const viewer = () => screen.findByRole("figure", { name: "Diagram: Visit" }, LONG);
const changed = entry({ name: "Isangoma", valuesRevision: rev("c") });

describe("library updates", () => {
  it("TS-33 marks and explains a change in the viewer, without accepting it", async () => {
    daemon([changed]);
    show([uml(LINKED)]);
    const fig = await viewer();
    await waitFor(() => expect(mark(fig)).toBe("update"));
    select(fig, "l1");
    const details = await within(fig).findByRole("complementary", { name: "Details" });
    expect(details).toHaveTextContent("Isangoma");
    expect(within(details).queryByRole("button", { name: /accept|keep|save/i })).toBeNull();
  });

  it("TS-34 and TS-36 accepts new values for this diagram only", async () => {
    const { calls } = daemon([changed]);
    const user = show([uml(LINKED), uml(LINKED, "u2", "Other")]);
    await user.click(within(screen.getByRole("region", { name: "Note: Visit" })).getByRole("button", { name: "Edit" }));
    const box = await screen.findByRole("dialog", { name: "Diagram editor" }, LONG);
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("update"));
    select(box, "l1");
    const table = within(inspector()).getByRole("table", { name: "What changes" });
    for (const v of ["Lane one", "Isangoma", "Old", "Demo"]) expect(table).toHaveTextContent(v);
    await user.click(within(inspector()).getByRole("button", { name: "Accept update" }));
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("current"));
    const body = await savedBody(user, calls);
    expect(body).toBe(LINKED.replace("Lane one", "Isangoma").replace("site: Old", "site: Demo").replace(rev("b"), rev("c")).trim() + (body.endsWith("\n") ? "\n" : ""));
    expect(writes(calls, "/api/inbox").map((c) => c.url)).toEqual(["/api/inbox/01D/notes/u1"]);
  });

  it("TS-35 keeps the copy until the component changes again", async () => {
    const { calls, state } = daemon([changed]);
    const { user, box } = await open(LINKED);
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("update"));
    select(box, "l1");
    await user.click(within(inspector()).getByRole("button", { name: "Keep this copy" }));
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("current"));
    state.entries = [entry({ valuesRevision: rev("d") })];
    await user.click(library(box).getByRole("button", { name: "Reload" }));
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("update"));
    const body = await savedBody(user, calls);
    expect(body.trim()).toBe(LINKED.replace(rev("b"), rev("c")));
  });

  it("TS-37 keeps a copy whose component was deleted", async () => {
    const { calls } = daemon([]);
    const { user, box } = await open(LINKED);
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("unlinked"));
    await user.click(screen.getByRole("button", { name: "+ Action" }));
    expect(await savedBody(user, calls)).toContain(`"component":{"id":"${ID}","valuesRevision":"${rev("b")}"}`);
  });

  it("TS-38 shows an unreadable component as unavailable", async () => {
    const { state } = daemon([]);
    state.unreadable = [{ id: ID, reason: "not valid JSON" }];
    show([uml(LINKED)]);
    const fig = await viewer();
    await waitFor(() => expect(mark(fig)).toBe("unavailable"));
  });

  it("TS-69 shows nothing on a closed solution", async () => {
    const { calls } = daemon([changed]);
    show([uml(LINKED)], true);
    const fig = await viewer();
    await waitFor(() => expect(element(fig, "l1")).not.toBeNull());
    expect(mark(fig)).toBeUndefined();
    expect(calls.filter((c) => c.url.includes("diagram-library"))).toHaveLength(0);
  });

  it.each([[true, "update"], [false, undefined]])("TS-33 and TS-69 full screen, open %s", async (isOpen, expected) => {
    const closedAt = isOpen ? {} : { closedAt: "2026-12-20T10:00:00Z" };
    const answer = { id: "01D", title: "T", body: "", raw: null, notes: [uml(LINKED)], listHash: "l", bodyHash: "b", ...closedAt };
    const calls = fakeDaemon((c) => ({ status: 200, body: c.url.includes("diagram-library") ? { entries: [changed], unreadable: [] } : answer }));
    render(<RequestFullscreen item="01D" doc={null} onClose={vi.fn()} />);
    const fig = await viewer();
    await waitFor(() => expect(element(fig, "l1")).not.toBeNull());
    if (expected) await waitFor(() => expect(mark(fig)).toBe(expected));
    else expect(calls.some((c) => c.url.includes("diagram-library"))).toBe(false);
  });
});

describe("managing the library", () => {
  it("TS-39 edits and deletes entries without touching a diagram", async () => {
    const { calls, state } = daemon([entry()]);
    const { user, box } = await open(LINKED);
    const lib = library(box);
    await user.click(await lib.findByRole("button", { name: "Edit Sangoma" }));
    const form = within(lib.getByRole("form", { name: "Edit Sangoma" }));
    await user.clear(form.getByLabelText("Component name"));
    await user.type(form.getByLabelText("Component name"), "Healer");
    await user.click(form.getByRole("button", { name: "Save component" }));
    expect(await lib.findByRole("button", { name: /^Place Healer/ })).toBeInTheDocument();
    expect(writes(calls, "/api/diagram-library")[0].body).toMatchObject({ umlType: "swimlane", name: "Healer", expectedRevision: rev("a"), properties: { site: "Demo" }, tags: ["people"] });
    await waitFor(() => expect(mark(element(box, "l1"))).toBe("update"));
    await user.click(lib.getByRole("button", { name: "Delete Healer" }));
    expect(state.entries).toHaveLength(1);
    await user.click(lib.getByRole("button", { name: "Delete component" }));
    await waitFor(() => expect(lib.queryByText("Healer")).toBeNull());
    expect(state.entries).toHaveLength(0);
    expect(writes(calls, "/api/inbox")).toHaveLength(0);
  });

  it("TS-40 reloads an entry somebody else changed", async () => {
    const theirs = entry({ name: "Theirs", revision: rev("9") });
    const { calls, state } = daemon([entry()], (c) => {
      const sent = c.body?.expectedRevision ?? new URL(c.url, "http://x").searchParams.get("expectedRevision");
      if (sent === rev("9")) return null;
      state.entries = [theirs];
      return { status: 409, body: { error: "stale", code: "stale_revision", current: theirs } };
    });
    const { user, box } = await open(activity());
    const lib = library(box);
    await user.click(await lib.findByRole("button", { name: "Edit Sangoma" }));
    await user.click(lib.getByRole("button", { name: "Save component" }));
    expect(await lib.findByRole("alert")).toHaveTextContent(/changed/i);
    expect(lib.getByLabelText("Component name")).toHaveValue("Theirs");
    await user.click(lib.getByRole("button", { name: "Save component" }));
    await waitFor(() => expect(writes(calls, "/api/diagram-library")).toHaveLength(2));
    expect(writes(calls, "/api/diagram-library")[1].body?.expectedRevision).toBe(rev("9"));
  });
});

describe("TS-60 hostile text in every field", () => {
  it("stays text on the canvas, in the panel and in the comparison", async () => {
    const bad = '<img src=x onerror="window.__pwned=1">';
    const hostile = entry({ name: bad, stereotype: "<b>x</b>", description: bad, tags: [bad, "javascript:window.__pwned=1"], properties: { "<script>k</script>": bad }, valuesRevision: rev("c") });
    daemon([hostile]);
    const { user, box } = await open(LINKED);
    const place = await library(box).findByRole("button", { name: /^Place / });
    select(box, "l1");
    expect(within(inspector()).getByRole("table", { name: "What changes" })).toHaveTextContent(bad);
    await user.click(place);
    expect(box.querySelectorAll(".react-flow__node")).toHaveLength(4);
    expect(box.querySelector("img, script, b, [onerror], a[href^='javascript']")).toBeNull();
    await user.click(screen.getByRole("tab", { name: "preview" }));
    await waitFor(() => expect(box.querySelector(".inbox-preview")?.innerHTML).toBeTruthy());
    expect(box.querySelector("script, [onerror], a[href^='javascript']")).toBeNull();
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });
});
