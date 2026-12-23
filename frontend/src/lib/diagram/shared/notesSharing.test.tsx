// Importing a shared diagram into an item's notes, and saving a note to the
// shared diagrams, against a fake daemon.
import { useState } from "react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { InboxNote, SharedDiagram } from "../../api";
import NotesPanel from "../../NotesPanel";
import { OPERATOR_REQUIRED_MESSAGE } from "../../operator";
import { installSvgShims } from "../bpmn/svgShim";
import { fakeDaemon, preloadViewerChunk, resetFakeDaemon, SAVED_PROCESS, type Answer, type Call } from "../bpmn/testHarness";
import { resetDiagramLibrary } from "../useDiagramLibrary";
import { fakeSpace, refused, SENSITIVE, shared } from "./testSpace";

beforeAll(async () => {
  installSvgShims();
  await preloadViewerChunk();
});
beforeEach(() => resetDiagramLibrary());
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  vi.restoreAllMocks();
});

type User = ReturnType<typeof userEvent.setup>;
const TEXT: InboxNote = { id: "n1", type: "general", title: "Problem", body: "words", hash: "h1" };
const FLOW: InboxNote = { id: "dg1", type: "diagram", title: "Flow", body: SAVED_PROCESS, hash: "h2" };
const NOTES = "/api/inbox/01D/notes";

/** The notes panel over notes the daemon keeps, reloaded when stale. */
function item(stored: SharedDiagram[], options: { notes?: InboxNote[]; before?: (c: Call) => Answer | undefined; closed?: boolean } = {}) {
  const state = { notes: options.notes ?? [TEXT, FLOW], hash: "lh1" };
  const space = fakeSpace(stored, (call) => {
    const own = options.before?.(call);
    if (own) return own;
    if (call.url !== NOTES || call.method !== "POST") return undefined;
    if (call.body?.expectedListHash !== state.hash) return { status: 409, body: { error: "stale", current: null, listHash: state.hash } };
    const { type, title, body } = call.body as Record<string, string>;
    const note = { id: `new${state.notes.length}`, type, title, body, hash: "hn" };
    state.notes = [...state.notes, note];
    state.hash += "+";
    return { status: 201, body: { notes: state.notes, listHash: state.hash, note } };
  });
  function Item() {
    const [shown, setShown] = useState({ ...state });
    return (
      <fieldset disabled={options.closed}>
        <NotesPanel
          draftId="01D"
          notes={shown.notes}
          listHash={shown.hash}
          onchange={(notes, hash) => setShown({ notes, hash })}
          onstale={() => setShown({ ...state })}
        />
      </fieldset>
    );
  }
  render(<Item />);
  const added = () => space.calls.filter((c) => c.method === "POST" && c.url === NOTES);
  return { space, state, added, user: userEvent.setup() };
}

const cards = () => screen.getAllByRole("region", { name: /^Note: / }).map((c) => c.getAttribute("aria-label"));
const picker = () => screen.getByRole("region", { name: "Import diagram" });
const press = (user: User, name: string, root: HTMLElement = document.body) =>
  user.click(within(root).getByRole("button", { name }));

async function choose(user: User, title = "Dispatch") {
  await press(user, "Import diagram");
  await user.click(await within(picker()).findByRole("button", { name: new RegExp(title) }));
}
async function chooseLoaded(user: User, title?: string) {
  await choose(user, title);
  await within(picker()).findByLabelText("Title of the new note");
}

describe("importing (TS-19)", () => {
  it.each([
    ["uml", undefined],
    ["diagram", SAVED_PROCESS],
  ] as const)("adds a copy of a %s diagram as the last note", async (type, body) => {
    const d = shared({ type, ...(body ? { body } : {}) });
    const { added, space, user } = item([d]);
    await chooseLoaded(user);
    expect(await within(picker()).findByRole("figure", { name: "Diagram: Dispatch" })).toBeInTheDocument();
    const title = within(picker()).getByLabelText("Title of the new note");
    await user.clear(title);
    expect(within(picker()).getByRole("button", { name: "Import" })).toBeDisabled();
    await user.type(title, "Our dispatch");
    await press(user, "Import", picker());
    await waitFor(() => expect(cards()).toEqual(["Note: Problem", "Note: Flow", "Note: Our dispatch"]));
    expect(added()).toHaveLength(1);
    expect(added()[0].body).toEqual({ type, title: "Our dispatch", body: d.body, expectedListHash: "lh1" });
    expect(space.writes()).toHaveLength(0);
    expect(screen.queryByRole("region", { name: "Import diagram" })).toBeNull();
  });

  it("TS-20 stays open when the notes changed, and adds one note on the second try", async () => {
    const { added, state, user } = item([shared()]);
    await chooseLoaded(user);
    await user.type(within(picker()).getByLabelText("Title of the new note"), " 2");
    state.notes = [...state.notes, { ...TEXT, id: "n9", title: "Theirs" }];
    state.hash = "lh9";
    await press(user, "Import", picker());
    expect(await within(picker()).findByText(/notes changed since you opened them/)).toBeInTheDocument();
    expect(cards()).toEqual(["Note: Problem", "Note: Flow", "Note: Theirs"]);
    await press(user, "Import", picker());
    await waitFor(() => expect(cards()).toEqual(["Note: Problem", "Note: Flow", "Note: Theirs", "Note: Dispatch 2"]));
    expect(added()).toHaveLength(2);
  });

  it.each([
    ["TS-21 the item's budget", 422, "item_budget_exceeded", /context budget/],
    ["TS-22 a solution closed elsewhere", 409, "solution_closed", /solution is closed/],
  ])("shows %s and stays open", async (_name, status, code, text) => {
    const { user } = item([shared()], { before: (c) => (c.url === NOTES ? refused(status, code) : undefined) });
    await chooseLoaded(user);
    await press(user, "Import", picker());
    expect(await within(picker()).findByText(text)).toBeInTheDocument();
    expect(within(picker()).queryByText(/notes changed/)).toBeNull();
    expect(cards()).toHaveLength(2);
  });

  it("TS-22 is disabled, like Save to shared, on a closed solution", () => {
    item([shared()], { closed: true });
    expect(screen.getByRole("button", { name: "Import diagram" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Save to shared" })).toBeDisabled();
  });

  it("TS-23 says why a diagram deleted since listing cannot be imported", async () => {
    const d = shared();
    const { space, added, user } = item([d]);
    await press(user, "Import diagram");
    const entry = await within(picker()).findByRole("button", { name: /Dispatch/ });
    space.remove(d.id);
    await user.click(entry);
    expect(await within(picker()).findByText(/no longer there/)).toBeInTheDocument();
    expect(within(picker()).getByRole("button", { name: "Import" })).toBeDisabled();
    expect(added()).toHaveLength(0);
  });

  it("TS-08 offers a retry and an empty state", async () => {
    let down = true;
    const { user } = item([], { before: (c) => (down && c.url === "/api/diagrams" ? refused(500, "diagrams_unavailable") : undefined) });
    await press(user, "Import diagram");
    const retry = await within(picker()).findByRole("button", { name: "Try again" });
    down = false;
    await user.click(retry);
    expect(await within(picker()).findByText("There are no shared diagrams yet.")).toBeInTheDocument();
  });

  const flagged = (c: Call) => (c.url === NOTES && !c.body?.confirmSensitive ? SENSITIVE : undefined);

  it("TS-24 adds flagged text only once the operator confirms", async () => {
    const { added, user } = item([shared()], { before: flagged });
    await chooseLoaded(user);
    await press(user, "Import", picker());
    await press(user, "Cancel", await screen.findByRole("alertdialog"));
    expect(cards()).toHaveLength(2);
    await press(user, "Import", picker());
    await user.click(await screen.findByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(cards()).toHaveLength(3));
    expect(added().at(-1)?.body?.confirmSensitive).toBe(true);
    expect(added().at(-1)?.headers.authorization).toBe("Bearer op-token");
  });

  it("TS-24 drops the question when another title or diagram is chosen", async () => {
    const { user } = item([shared(), shared({ title: "Returns" })], { before: flagged });
    await chooseLoaded(user);
    await press(user, "Import", picker());
    await screen.findByRole("alertdialog");
    await user.type(within(picker()).getByLabelText("Title of the new note"), "x");
    expect(screen.queryByRole("alertdialog")).toBeNull();
    await press(user, "Import", picker());
    await screen.findByRole("alertdialog");
    await user.click(within(picker()).getByRole("button", { name: /Returns/ }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    await waitFor(() => expect(within(picker()).getByLabelText("Title of the new note")).toHaveValue("Returns"));
  });

  it("TS-24 cannot be confirmed without an operator", async () => {
    const d = shared();
    const { body: _b, revision: _r, ...entry } = d;
    const calls = fakeDaemon(
      (c) => {
        if (c.url === "/api/diagrams") return { status: 200, body: { entries: [entry], unreadable: [] } };
        if (c.url.startsWith("/api/diagrams/")) return { status: 200, body: d };
        return c.method === "POST" ? SENSITIVE : { status: 200, body: { entries: [], unreadable: [] } };
      },
      { operator: false },
    );
    render(<NotesPanel draftId="01D" notes={[TEXT]} listHash="lh1" onchange={vi.fn()} />);
    const user = userEvent.setup();
    await chooseLoaded(user);
    await press(user, "Import", picker());
    await user.click(await screen.findByRole("button", { name: "Save anyway" }));
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
    expect(calls.some((c) => c.body?.confirmSensitive)).toBe(false);
  });

  it("TS-36 previews no remote address", async () => {
    const { user } = item([shared({ body: 'flowchart LR\n  A@{ img: "https://evil.invalid/x" }' })]);
    await chooseLoaded(user);
    expect(await within(picker()).findByText(/could load content from another site/)).toBeInTheDocument();
    for (const el of document.querySelectorAll("*")) {
      for (const a of el.attributes) expect(a.value).not.toContain("evil.invalid");
    }
  });
});

describe("component links (TS-26)", () => {
  const COMPONENT = "01JFAKE0000000000000000001";
  const linked = [
    "flowchart TB",
    "  %% sebenza:kind activity",
    "  %% sebenza:format 1",
    '  subgraph l1 ["«swimlane» Lane one"]',
    '    a1("«action» Greet")',
    "  end",
    '  %% sebenza:layout {"l1":[0,0,240,400],"a1":[40,60]}',
    `  %% sebenza:element l1 {"component":{"id":"${COMPONENT}","valuesRevision":"${"b".repeat(40)}"}}`,
  ].join("\n");
  const component = {
    id: COMPONENT, umlType: "swimlane", name: "Renamed", stereotype: "", description: "", tags: [], properties: {},
    createdAt: "", updatedAt: "", revision: "a".repeat(40), valuesRevision: "c".repeat(40),
  };

  it.each([
    ["update", [component]],
    ["unlinked", []],
  ])("imports the body as it is and marks the element %s", async (mark, entries) => {
    const { added, user } = item([shared({ body: linked })], {
      before: (c) => (c.url === "/api/diagram-library" ? { status: 200, body: { entries, unreadable: [] } } : undefined),
    });
    await chooseLoaded(user);
    await press(user, "Import", picker());
    await waitFor(() => expect(cards()).toHaveLength(3));
    expect(added()[0].body?.body).toBe(linked);
    const card = screen.getByRole("region", { name: "Note: Dispatch" });
    await waitFor(() => expect(card.querySelector("[data-library]")?.getAttribute("data-library")).toBe(mark), { timeout: 5000 });
  });
});

describe("Save to shared (TS-27, TS-28)", () => {
  const dialog = () => screen.getByRole("region", { name: "Save to shared diagrams" });
  const UML: InboxNote = { id: "u1", type: "uml", title: "Visit", body: "flowchart LR\n  a --> b\n", hash: "h3" };

  it.each([
    ["uml", UML],
    ["diagram", FLOW],
  ])("adds a %s note as a new shared diagram and leaves the note", async (type, note) => {
    const { space, user } = item([], { notes: [TEXT, note] });
    await press(user, "Save to shared");
    expect(await within(dialog()).findByRole("figure", { name: `Diagram: ${note.title}` })).toBeInTheDocument();
    await user.type(within(dialog()).getByLabelText("Title"), " v1");
    await user.type(within(dialog()).getByLabelText("Description"), "Reusable");
    await user.type(within(dialog()).getByLabelText(/^Tags/), "clinic, visits");
    await press(user, "Save to shared", dialog());
    expect(await screen.findByText("Saved to the shared diagrams.")).toBeInTheDocument();
    expect(space.writes()).toHaveLength(1);
    expect(space.writes()[0]).toMatchObject({ method: "POST", url: "/api/diagrams" });
    expect(space.writes()[0].body).toEqual({
      type, title: `${note.title} v1`, description: "Reusable", tags: ["clinic", "visits"], body: note.body,
    });
    expect(space.calls.filter((c) => c.method !== "GET" && c.url.startsWith("/api/inbox"))).toHaveLength(0);
    expect(cards()).toEqual(["Note: Problem", `Note: ${note.title}`]);
  });

  it("shows a full space, and creates flagged text only once confirmed", async () => {
    let answer = refused(409, "space_full");
    const { space, user } = item([], {
      before: (c) => (c.url === "/api/diagrams" && c.method === "POST" && !c.body?.confirmSensitive ? answer : undefined),
    });
    await press(user, "Save to shared");
    await press(user, "Save to shared", dialog());
    expect(await within(dialog()).findByText(/no room for another/)).toBeInTheDocument();
    answer = SENSITIVE;
    await press(user, "Save to shared", dialog());
    await press(user, "Cancel", await screen.findByRole("alertdialog"));
    expect(space.writes().some((c) => c.body?.confirmSensitive)).toBe(false);
    await press(user, "Save to shared", dialog());
    await user.click(await screen.findByRole("button", { name: "Save anyway" }));
    expect(await screen.findByText("Saved to the shared diagrams.")).toBeInTheDocument();
    expect(space.writes().at(-1)?.body?.confirmSensitive).toBe(true);
  });
});
