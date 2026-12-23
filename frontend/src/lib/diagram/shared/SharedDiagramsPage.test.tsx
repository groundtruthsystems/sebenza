// The Diagrams page: find, preview, create, duplicate and delete.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { SharedDiagram } from "../../api";
import { installSvgShims } from "../bpmn/svgShim";
import { paletteCreate, preloadViewerChunk, resetFakeDaemon, SAVED_PROCESS, type Answer, type Call } from "../bpmn/testHarness";
import SharedDiagramsPage from "./SharedDiagramsPage";
import { fakeSpace, refused, SENSITIVE, shared, UML_BODY } from "./testSpace";

beforeAll(async () => {
  installSvgShims();
  await preloadViewerChunk();
  await import("./SharedUmlEditor");
  await import("./SharedBpmnEditor");
});
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  vi.restoreAllMocks();
});

type User = ReturnType<typeof userEvent.setup>;

function page(stored: SharedDiagram[], before?: (call: Call) => Answer | undefined) {
  const space = fakeSpace(stored, before);
  render(<SharedDiagramsPage />);
  return { space, user: userEvent.setup() };
}
const list = () => screen.getByRole("list", { name: "Shared diagrams" });
const titles = () => within(list()).queryAllByRole("button").map((b) => b.querySelector(".font-semibold")?.textContent);
const choose = async (user: User, title: string) =>
  user.click(await within(list()).findByRole("button", { name: new RegExp(title) }));
const detail = () => screen.getByRole("region", { name: "Diagram" });
const press = (user: User, name: string) => user.click(screen.getByRole("button", { name }));

describe("finding (TS-07, TS-08, TS-09)", () => {
  const bpmn = shared({ title: "Returns", type: "diagram", body: SAVED_PROCESS, tags: ["clinic"], description: "" });

  it("searches, filters by type and previews the chosen one", async () => {
    const { user } = page([shared(), bpmn]);
    await waitFor(() => expect(titles()).toEqual(["Dispatch", "Returns"]));
    await user.type(screen.getByLabelText("Search diagrams"), "clinic");
    expect(titles()).toEqual(["Returns"]);
    await user.clear(screen.getByLabelText("Search diagrams"));
    await user.selectOptions(screen.getByLabelText("Diagram type"), "uml");
    expect(titles()).toEqual(["Dispatch"]);
    await choose(user, "Dispatch");
    expect(await within(detail()).findByRole("figure", { name: "Diagram: Dispatch" })).toBeInTheDocument();
    expect(within(detail()).getByText("How parcels move")).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText("Diagram type"), "all");
    await choose(user, "Returns");
    const figure = await within(detail()).findByRole("figure", { name: "Diagram: Returns" });
    await waitFor(() => expect(figure.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
  });

  it("says when there is none, and when none matches", async () => {
    const { user } = page([shared()]);
    await waitFor(() => expect(titles()).toHaveLength(1));
    await user.type(screen.getByLabelText("Search diagrams"), "zzz");
    expect(screen.getByText("No diagram matches.")).toBeInTheDocument();
    cleanup();
    page([]);
    expect(await screen.findByText("There are no shared diagrams yet.")).toBeInTheDocument();
  });

  it("offers a retry when the list fails, and treats a page of HTML as a failure", async () => {
    let answer: Answer | undefined = refused(500, "diagrams_unavailable");
    const { user } = page([shared()], (c) => (c.url === "/api/diagrams" ? answer : undefined));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    answer = { status: 200, body: "<!doctype html>" };
    await press(user, "Try again");
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    answer = undefined;
    await press(user, "Try again");
    await waitFor(() => expect(titles()).toEqual(["Dispatch"]));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("lists unusable files with a reason beside the rest", async () => {
    const { body: _b, revision: _r, ...entry } = shared();
    page([], (c) => (c.url === "/api/diagrams" ? { status: 200, body: { entries: [entry], unreadable: [{ id: "bad1", reason: "is not valid JSON" }] } } : undefined));
    const files = await screen.findByRole("region", { name: "Unusable files" });
    expect(within(files).getByText("bad1 is not valid JSON")).toBeInTheDocument();
    expect(titles()).toEqual(["Dispatch"]);
  });

  it("TS-36 draws no element that carries a remote address", async () => {
    const address = "https://evil.invalid/x";
    const { user } = page([shared({ body: `flowchart LR\n  A@{ img: "${address}" }` })]);
    await choose(user, "Dispatch");
    expect(await within(detail()).findByText(/could load content from another site/)).toBeInTheDocument();
    for (const el of document.querySelectorAll("*")) {
      for (const a of el.attributes) expect(a.value).not.toContain("evil.invalid");
    }
  });
});

describe("creating (TS-02)", () => {
  it("draws a UML diagram with its details and lists it", async () => {
    const { space, user } = page([]);
    await press(user, "New diagram");
    await user.click(await screen.findByRole("button", { name: /^Class diagram/ }));
    await press(user, "+ Class");
    const title = screen.getByLabelText("Diagram title");
    await user.clear(title);
    await user.type(title, "Parcels");
    await user.type(screen.getByLabelText("Description"), "What we ship");
    await user.type(screen.getByLabelText(/^Tags/), "goods, vans");
    await press(user, "Save diagram");
    await waitFor(() => expect(titles()).toEqual(["Parcels"]));
    expect(space.writes()).toHaveLength(1);
    expect(space.writes()[0]).toMatchObject({
      method: "POST",
      body: { type: "uml", title: "Parcels", description: "What we ship", tags: ["goods", "vans"] },
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(await within(detail()).findByRole("heading", { name: "Parcels" })).toBeInTheDocument();
  });

  it("draws a BPMN diagram with its details and lists it", async () => {
    const { space, user } = page([]);
    await press(user, "New diagram");
    await user.click(await screen.findByRole("button", { name: /^BPMN/ }));
    await waitFor(() => expect(document.querySelector(".djs-palette")).not.toBeNull(), { timeout: 5000 });
    paletteCreate(document.body, "create.start-event", 150, 150, "Process_1");
    await user.type(screen.getByLabelText(/^Tags/), "clinic");
    await press(user, "Save diagram");
    await waitFor(() => expect(titles()).toEqual(["Diagram"]));
    expect(space.writes()).toHaveLength(1);
    expect(space.writes()[0].body).toMatchObject({ type: "diagram", tags: ["clinic"] });
    expect(String(space.writes()[0].body?.body)).toContain("bpmn:startEvent");
  });
});

describe("duplicating (TS-13, TS-14)", () => {
  it("opens a copy whose title still fits, and leaves the original", async () => {
    const original = shared({ title: "x".repeat(120) });
    const { space, user } = page([original]);
    await choose(user, "xxx");
    await user.click(await screen.findByRole("button", { name: "Duplicate" }));
    await screen.findByRole("dialog", { name: "Diagram editor" });
    const title = (screen.getByLabelText("Diagram title") as HTMLInputElement).value;
    expect(title).toMatch(/^x+ \(copy\)$/);
    expect(title).toHaveLength(120);
    expect(space.writes()).toHaveLength(1);
    expect(space.writes()[0]).toMatchObject({ method: "POST", body: { body: UML_BODY, tags: ["routes"], description: "How parcels move" } });
    await press(user, "Cancel");
    await waitFor(() => expect(titles()).toHaveLength(2));
  });

  it("shows a full space, and creates nothing flagged until confirmed", async () => {
    let answer = refused(409, "space_full");
    const { space, user } = page([shared()], (c) => (c.method === "POST" && !c.body?.confirmSensitive ? answer : undefined));
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Duplicate" }));
    expect(await screen.findByText(/no room for another/)).toBeInTheDocument();
    answer = SENSITIVE;
    await press(user, "Duplicate");
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Cancel" }));
    expect(titles()).toHaveLength(1);
    await press(user, "Duplicate");
    await user.click(await screen.findByRole("button", { name: "Save anyway" }));
    await screen.findByRole("dialog", { name: "Diagram editor" });
    expect(space.writes().at(-1)?.body?.confirmSensitive).toBe(true);
  });
});

describe("deleting (TS-15, TS-16)", () => {
  it("asks first, and does nothing when cancelled", async () => {
    const d = shared();
    const { space, user } = page([d]);
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    await press(user, "Cancel");
    expect(space.writes()).toHaveLength(0);
    await press(user, "Delete");
    await press(user, "Confirm delete");
    await waitFor(() => expect(titles()).toEqual([]));
    expect(space.writes()[0].url).toBe(`/api/diagrams/${d.id}?expectedRevision=${d.revision}`);
    expect(screen.getByText("Choose a diagram to see it.")).toBeInTheDocument();
  });

  it("refuses a stale delete, showing the diagram as it is now", async () => {
    const d = shared();
    const { space, user } = page([d]);
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    space.change({ ...d, title: "Renamed", revision: "newer" });
    await press(user, "Confirm delete");
    expect(await screen.findByText(/changed since it was opened/)).toBeInTheDocument();
    expect(await within(detail()).findByRole("heading", { name: "Renamed" })).toBeInTheDocument();
    await waitFor(() => expect(titles()).toEqual(["Renamed"]));
  });

  it("says when it is already gone, and drops it from the list", async () => {
    const d = shared();
    const { space, user } = page([d]);
    await choose(user, "Dispatch");
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    space.remove(d.id);
    await press(user, "Confirm delete");
    expect(await screen.findByText(/no longer there/)).toBeInTheDocument();
    await waitFor(() => expect(titles()).toEqual([]));
  });
});
