// The shared UML and BPMN editors against the real canvases and a fake daemon.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { SharedDiagram } from "../../api";
import { installSvgShims } from "../bpmn/svgShim";
import { NO_DI_PROCESS, paletteCreate, resetFakeDaemon, SAVED_PROCESS, type Answer } from "../bpmn/testHarness";
import SharedBpmnEditor from "./SharedBpmnEditor";
import SharedUmlEditor from "./SharedUmlEditor";
import { fakeSpace, refused, SENSITIVE, shared } from "./testSpace";

beforeAll(() => installSvgShims());
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  vi.restoreAllMocks();
});

const button = (name: string | RegExp) => screen.getByRole("button", { name });
const save = (user: ReturnType<typeof userEvent.setup>) => user.click(button("Save diagram"));

/** One editor, driven the same way whichever canvas it has. */
interface Kind {
  name: string;
  type: SharedDiagram["type"];
  body: string;
  theirs: string;
  open: (diagram?: SharedDiagram) => { onsaved: ReturnType<typeof vi.fn>; onclose: ReturnType<typeof vi.fn> };
  ready: () => Promise<unknown>;
  /** Make one unsaved edit on the canvas. */
  draw: (user: ReturnType<typeof userEvent.setup>) => Promise<void>;
  /** How many elements that edit adds are on the canvas. */
  drawn: () => number;
  closeLabel: string;
  discardLabel: string;
  edited: RegExp;
}

function open(Editor: typeof SharedBpmnEditor, diagram?: SharedDiagram) {
  const onsaved = vi.fn();
  const onclose = vi.fn();
  render(<Editor diagram={diagram} onsaved={onsaved} onclose={onclose} />);
  return { onsaved, onclose };
}

const KINDS: Kind[] = [
  {
    name: "UML",
    type: "uml",
    body: "classDiagram\n  class Parcel\n",
    theirs: "classDiagram\n  class Depot\n",
    open: (d) => open(SharedUmlEditor, d),
    ready: () => screen.findByRole("button", { name: "+ Class" }),
    draw: (user) => user.click(button("+ Class")),
    drawn: () => document.querySelectorAll(".react-flow__node").length - 1,
    closeLabel: "Cancel",
    discardLabel: "Discard",
    edited: /class Parcel[\s\S]*class /,
  },
  {
    name: "BPMN",
    type: "diagram",
    body: SAVED_PROCESS,
    theirs: SAVED_PROCESS.replace('name="Triage"', 'name="Assess"'),
    open: (d) => open(SharedBpmnEditor, d),
    ready: () => waitFor(() => expect(document.querySelector('[data-element-id="Task_1"]')).not.toBeNull()),
    draw: async () => paletteCreate(document.body, "create.task", 420, 310),
    drawn: () => document.querySelectorAll(".djs-element[data-element-id^='Activity_']").length,
    closeLabel: "Close editor",
    discardLabel: "Discard changes",
    edited: /Triage[\s\S]*Activity_/,
  },
];

describe.each(KINDS)("the shared $name editor", (kind) => {
  const stored = () => shared({ type: kind.type, body: kind.body });

  it("TS-10 saves the drawing over the revision that was opened", async () => {
    const d = stored();
    const space = fakeSpace([d]);
    const user = userEvent.setup();
    const { onsaved } = kind.open(d);
    await kind.ready();
    await kind.draw(user);
    await save(user);
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    const [put] = space.writes();
    expect(put).toMatchObject({ method: "PUT", url: `/api/diagrams/${d.id}` });
    expect(put.body).toMatchObject({ type: kind.type, title: d.title, description: d.description, tags: d.tags, expectedRevision: d.revision });
    expect(String(put.body?.body)).toMatch(kind.edited);
    expect(put.headers.authorization).toBe("Bearer op-token");
  });

  it("TS-10 saves changed details alone, and asks before dropping them", async () => {
    const d = stored();
    const space = fakeSpace([d]);
    const user = userEvent.setup();
    const { onsaved, onclose } = kind.open(d);
    await kind.ready();
    await user.type(screen.getByLabelText("Description"), " today");
    await user.click(button(kind.closeLabel));
    expect(onclose).not.toHaveBeenCalled();
    expect(button(kind.discardLabel)).toBeInTheDocument();
    await user.click(button("Keep editing"));
    const tags = screen.getByLabelText(/^Tags/);
    await user.clear(tags);
    await user.type(tags, "vans, depots");
    await save(user);
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(space.writes()[0].body).toMatchObject({ description: "How parcels move today", tags: ["vans", "depots"] });
  });

  it("closes at once when nothing changed", async () => {
    fakeSpace([]);
    const user = userEvent.setup();
    const { onclose } = kind.open(stored());
    await kind.ready();
    await user.click(button(kind.closeLabel));
    expect(onclose).toHaveBeenCalled();
  });

  it("TS-11 offers theirs or mine on a stale save; mine keeps later edits", async () => {
    const d = stored();
    const space = fakeSpace([d]);
    const user = userEvent.setup();
    const { onsaved } = kind.open(d);
    await kind.ready();
    await kind.draw(user);
    space.change({ ...d, title: "Theirs", body: kind.theirs, revision: "newer" });
    await save(user);
    expect(await screen.findByText(/changed since you opened it/)).toBeInTheDocument();
    expect(kind.drawn()).toBeGreaterThan(0);
    await user.type(screen.getByLabelText("Diagram title"), " mine");
    await user.click(button("Keep mine"));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    const last = space.writes().at(-1)!;
    expect(last.body).toMatchObject({ title: "Dispatch mine", expectedRevision: "newer" });
    expect(String(last.body?.body)).toMatch(kind.edited);
  });

  it("TS-11 loads theirs into the canvas, the title and the details", async () => {
    const d = stored();
    const space = fakeSpace([d]);
    const user = userEvent.setup();
    const { onsaved, onclose } = kind.open(d);
    await kind.ready();
    await kind.draw(user);
    space.change({ ...d, title: "Theirs", description: "New words", tags: ["t"], body: kind.theirs, revision: "newer" });
    await save(user);
    await user.click(await screen.findByRole("button", { name: "Load theirs" }));
    await waitFor(() => expect(kind.drawn()).toBe(0));
    expect(screen.getByLabelText("Diagram title")).toHaveValue("Theirs");
    expect(screen.getByLabelText("Description")).toHaveValue("New words");
    expect(screen.getByLabelText(/^Tags/)).toHaveValue("t");
    expect(screen.queryByRole("alert")).toBeNull();
    await user.type(screen.getByLabelText("Description"), "!");
    await save(user);
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(space.writes().at(-1)?.body).toMatchObject({ title: "Theirs", description: "New words!", expectedRevision: "newer" });
    expect(onclose).not.toHaveBeenCalled();
  });

  it("TS-12 keeps the canvas of a deleted diagram and saves it as a new one", async () => {
    const d = stored();
    const space = fakeSpace([d]);
    const user = userEvent.setup();
    const { onsaved } = kind.open(d);
    await kind.ready();
    await kind.draw(user);
    space.remove(d.id);
    await save(user);
    await user.click(await screen.findByRole("button", { name: "Save as new" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    const last = space.writes().at(-1)!;
    expect(last.method).toBe("POST");
    expect(last.body).not.toHaveProperty("expectedRevision");
    expect(String(last.body?.body)).toMatch(kind.edited);
    expect(onsaved.mock.calls[0][0].id).not.toBe(d.id);
  });

  it("TS-03 names every field with a hit, and saves only once confirmed", async () => {
    const d = stored();
    const space = fakeSpace([d], (c) => (c.method === "PUT" && !c.body?.confirmSensitive ? SENSITIVE : undefined));
    const user = userEvent.setup();
    const { onsaved } = kind.open(d);
    await kind.ready();
    await kind.draw(user);
    await save(user);
    const ask = await screen.findByRole("alertdialog", { name: "Sensitive content" });
    expect(within(ask).getByText("body line 1, title line 1")).toBeInTheDocument();
    expect(within(ask).getByText(/imported into any item/)).toBeInTheDocument();
    await user.click(within(ask).getByRole("button", { name: "Cancel" }));
    expect(kind.drawn()).toBeGreaterThan(0);
    expect(onsaved).not.toHaveBeenCalled();
    await save(user);
    await user.click(await screen.findByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    // The next edit is asked about again: nothing remembers the answer.
    expect(space.writes().map((c) => c.body?.confirmSensitive)).toEqual([undefined, undefined, true]);
  });

  it.each([
    [413, "too_large", /128 KiB/],
    [422, "schema_invalid", /not valid BPMN/],
    [422, "invalid_diagram", /not accepted/],
    [500, "diagrams_unavailable", /could not be read or written/],
  ])("TS-04 keeps the canvas on %s %s", async (status, code, text) => {
    const d = stored();
    fakeSpace([d], (c) => (c.method === "PUT" ? refused(status, code) : undefined));
    const user = userEvent.setup();
    const { onsaved } = kind.open(d);
    await kind.ready();
    await kind.draw(user);
    await save(user);
    expect(await screen.findByText(text)).toBeInTheDocument();
    expect(kind.drawn()).toBeGreaterThan(0);
    expect(onsaved).not.toHaveBeenCalled();
  });
});

describe("a .bpmn file in the shared editor (TS-41)", () => {
  const upload = (user: ReturnType<typeof userEvent.setup>, text: string) =>
    user.upload(screen.getByLabelText("Import .bpmn file"), new File([text], "x.bpmn", { type: "application/xml" }));
  const validate = (answer: (xml: string) => Answer) => (c: { url: string; body?: Record<string, unknown> }) =>
    c.url === "/api/diagrams/validate" ? answer(String(c.body?.xml)) : undefined;

  it("is laid out, checked without an item, then saved", async () => {
    const space = fakeSpace([], validate((xml) => (xml.includes("BPMNShape") ? { status: 200, body: { ok: true } } : refused(422, "di_missing"))));
    const user = userEvent.setup();
    const { onsaved } = open(SharedBpmnEditor);
    await waitFor(() => expect(document.querySelector(".djs-palette")).not.toBeNull());
    await upload(user, NO_DI_PROCESS);
    await waitFor(() => expect(document.querySelector('[data-element-id="Imp_Task"]')).not.toBeNull());
    await save(user);
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(space.writes()[0]).toMatchObject({ method: "POST", body: { type: "diagram" } });
    expect(String(space.writes()[0].body?.body)).toContain("Imp_Task");
    expect(space.calls.every((c) => !c.url.startsWith("/api/inbox/"))).toBe(true);
  });

  it("changes nothing when it is refused", async () => {
    const d = shared({ type: "diagram", body: SAVED_PROCESS });
    const space = fakeSpace([d], validate(() => refused(422, "schema_invalid", { reasons: ["line 3 model: nope"] })));
    const user = userEvent.setup();
    open(SharedBpmnEditor, d);
    await waitFor(() => expect(document.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    await upload(user, NO_DI_PROCESS);
    expect(await screen.findByText("line 3 model: nope")).toBeInTheDocument();
    expect(document.querySelector('[data-element-id="Task_1"]')).not.toBeNull();
    expect(document.querySelector('[data-element-id="Imp_Task"]')).toBeNull();
    expect(space.writes()).toHaveLength(0);
  });
});
