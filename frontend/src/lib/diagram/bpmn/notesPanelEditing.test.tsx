// The notes panel wires the editor, versions and the sensitive-content
// confirmation in (UC-01, UC-01c, UC-03, UC-03a), against a fake daemon:
// - TS-48: "New diagram" (on a solution item's notes, or a note item's
//   adder) opens the lazy editor, and a save adds a `diagram` note.
// - TS-50: a text-note save that hits the scan asks the operator to confirm
//   and resends with `confirmSensitive` and the operator token.
// - TS-53: "Versions" opens a note's version list; "Deleted notes" lists
//   ended generations, each with its versions.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import NotesPanel, { NoteAdder } from "../../NotesPanel";
import type { InboxNote } from "../../api";
import { OPERATOR_REQUIRED_MESSAGE } from "../../operator";
import { NEW_DIAGRAM_ROOT } from "./newDiagram";
import { installSvgShims } from "./svgShim";
import { type Answer, type Call, fakeDaemon, paletteCreate, resetFakeDaemon, SAVED_PROCESS } from "./testHarness";

beforeAll(() => installSvgShims());
afterEach(() => {
  cleanup();
  resetFakeDaemon();
});

const A: InboxNote = { id: "n1", type: "general", title: "Problem", body: "Graph view", hash: "ha" };
const D: InboxNote = { id: "dg1", type: "diagram", title: "Flow", body: SAVED_PROCESS, hash: "hd" };

function panel(notes: InboxNote[] = [A, D]) {
  const onchange = vi.fn();
  render(<NotesPanel draftId="01D" notes={notes} listHash="lh" onchange={onchange} onstale={vi.fn()} />);
  return { onchange };
}

const card = (title: string) => screen.getByRole("region", { name: `Note: ${title}` });

const listOf = (call: Call): Answer => {
  const note = { id: "dg9", type: "diagram", title: String(call.body?.title), body: String(call.body?.body), hash: "h9" };
  return { status: call.method === "POST" ? 201 : 200, body: { notes: [A, D, note], listHash: "lh2", note } };
};

async function openNewDiagram() {
  await userEvent.click(screen.getByRole("button", { name: "New diagram" }));
  await userEvent.click(await screen.findByRole("button", { name: /^BPMN process/ }));
  const editor = await screen.findByRole("region", { name: /^Diagram editor/ });
  await waitFor(() => expect(editor.querySelector(".djs-palette")).not.toBeNull());
  return editor;
}

describe("New diagram (TS-48)", () => {
  it("opens the editor from the notes panel and adds the saved diagram", async () => {
    const calls = fakeDaemon(listOf);
    const { onchange } = panel();
    expect(document.querySelector(".djs-palette")).toBeNull();
    const editor = await openNewDiagram();
    paletteCreate(editor, "create.start-event", 150, 150, NEW_DIAGRAM_ROOT);
    await userEvent.click(within(editor).getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    expect(calls).toHaveLength(1);
    expect([calls[0].method, calls[0].url, calls[0].body?.type]).toEqual(["POST", "/api/inbox/01D/notes", "diagram"]);
    expect(String(calls[0].body?.body)).toMatch(/<bpmn:startEvent id="([^"]+)"[\s\S]*<bpmndi:BPMNShape id="\1_di" bpmnElement="\1">/);
    expect(onchange).toHaveBeenCalledWith(expect.arrayContaining([expect.objectContaining({ id: "dg9" })]), "lh2");
    await waitFor(() => expect(screen.queryByRole("region", { name: /^Diagram editor/ })).toBeNull());
  });

  it("is offered by the note adder an item with only its default note uses", async () => {
    fakeDaemon(listOf);
    render(<NoteAdder draftId="01D" listHash="lh" onchange={vi.fn()} />);
    const editor = await openNewDiagram();
    await userEvent.click(within(editor).getByRole("button", { name: "Close editor" }));
    expect(screen.queryByRole("region", { name: /^Diagram editor/ })).toBeNull();
  });
});

describe("diagram note full screen and edit", () => {
  it("shows a saved diagram full screen, and edits it full screen too", async () => {
    fakeDaemon(listOf);
    panel();
    const fig = await screen.findByRole("figure", { name: "Diagram: Flow" });
    await userEvent.click(within(fig).getByRole("button", { name: "Full screen" }));
    expect(fig).toHaveAttribute("data-fullscreen", "true");
    await userEvent.keyboard("{Escape}");
    expect(fig).toHaveAttribute("data-fullscreen", "false");

    await userEvent.click(within(card("Flow")).getByRole("button", { name: "Edit" }));
    const editor = await screen.findByRole("region", { name: /^Diagram editor/ });
    await waitFor(() => expect(editor.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    await userEvent.click(within(editor).getByRole("button", { name: "Full screen" }));
    expect(editor).toHaveAttribute("data-fullscreen", "true");
  });
});

const SENSITIVE: Answer = {
  status: 422,
  body: {
    error: "the note's body looks like it contains sensitive content (ssn); the operator must confirm it",
    code: "sensitive_content",
    category: "likely_phi",
    location: "body line 1",
  },
};

function sensitiveThen(next: Answer | ((call: Call) => Answer)) {
  let first = true;
  return (call: Call): Answer => {
    if (first) {
      first = false;
      return SENSITIVE;
    }
    return typeof next === "function" ? next(call) : next;
  };
}

const saved: Answer = { status: 200, body: { notes: [{ ...A, body: "Graph view!", hash: "ha2" }, D], listHash: "lh2" } };

async function saveEditedText() {
  const a = card("Problem");
  await userEvent.type(within(a).getByLabelText("Note body: Problem"), "!");
  await userEvent.click(within(a).getByRole("button", { name: "Save note" }));
  return screen.findByRole("alertdialog", { name: /sensitive content/i });
}

describe("text-note sensitive content (TS-50)", () => {
  it("names category and location, and resends confirmed with the operator token", async () => {
    const calls = fakeDaemon(sensitiveThen(saved));
    const { onchange } = panel();
    const dialog = await saveEditedText();
    expect(dialog).toHaveTextContent("likely_phi");
    expect(dialog).toHaveTextContent("body line 1");
    await userEvent.click(within(dialog).getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(onchange).toHaveBeenCalledWith([{ ...A, body: "Graph view!", hash: "ha2" }, D], "lh2"));
    expect(calls.map((c) => [c.method, c.url, c.body?.expectedHash, c.body?.confirmSensitive])).toEqual([
      ["PUT", "/api/inbox/01D/notes/n1", "ha", undefined],
      ["PUT", "/api/inbox/01D/notes/n1", "ha", true],
    ]);
    expect(calls[1].body?.body).toBe("Graph view!");
    expect(calls[0].headers.authorization).toBe("Bearer ctl-token");
    expect(calls[1].headers.authorization).toBe("Bearer op-token");
  });

  it("keeps the edit and sends nothing more on Cancel", async () => {
    const calls = fakeDaemon(sensitiveThen(saved));
    const { onchange } = panel();
    const dialog = await saveEditedText();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(calls).toHaveLength(1);
    expect(onchange).not.toHaveBeenCalled();
    expect(within(card("Problem")).getByLabelText("Note body: Problem")).toHaveValue("Graph view!");
    expect(within(card("Problem")).getByText(/unsaved changes/i)).toBeInTheDocument();
  });

  it("says the operator is needed without an operator session", async () => {
    const calls = fakeDaemon(sensitiveThen(saved), { operator: false });
    panel();
    const dialog = await saveEditedText();
    await userEvent.click(within(dialog).getByRole("button", { name: "Save anyway" }));
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
    expect(calls).toHaveLength(1);
    expect(within(card("Problem")).getByLabelText("Note body: Problem")).toHaveValue("Graph view!");
  });

  it("shows any other refusal by its code and keeps the edit", async () => {
    fakeDaemon(() => ({ status: 422, body: { error: "the brief would not fit", code: "item_budget_exceeded" } }));
    panel();
    const a = card("Problem");
    await userEvent.type(within(a).getByLabelText("Note body: Problem"), "!");
    await userEvent.click(within(a).getByRole("button", { name: "Save note" }));
    expect(await within(a).findByText(/item_budget_exceeded/)).toBeInTheDocument();
    expect(within(a).getByLabelText("Note body: Problem")).toHaveValue("Graph view!");
  });
});

describe("versions (TS-53)", () => {
  const version = {
    version: 1,
    generation: 0,
    note_hash: "s1",
    sha256: "s256",
    at: "2026-12-11T10:00:00Z",
    author: "operator",
    caller: "dashboard",
    bytes: 812,
    kind: "replaced",
    duplicate: false,
    withheld: false,
  };

  it.each([
    ["Flow", "dg1"],
    ["Problem", "n1"],
  ])("opens the %s note's versions", async (title, id) => {
    const calls = fakeDaemon(() => ({ status: 200, body: [version] }));
    panel();
    await userEvent.click(within(card(title)).getByRole("button", { name: "Versions" }));
    const list = await screen.findByRole("region", { name: `Versions: ${title}` });
    expect(await within(list).findByRole("button", { name: "Open version 1" })).toBeInTheDocument();
    expect(calls.map((c) => c.url)).toEqual([`/api/inbox/01D/notes/${id}/versions`]);
  });

  it("lists deleted notes and opens an ended generation's versions", async () => {
    const calls = fakeDaemon((call) =>
      call.url.endsWith("/deleted-notes")
        ? { status: 200, body: [{ note_id: "old1", generation: 3, title: "Old flow", deleted_at: "2026-12-10T09:00:00Z" }] }
        : { status: 200, body: [{ ...version, kind: "deleted", generation: 3 }] },
    );
    panel();
    await userEvent.click(screen.getByRole("button", { name: "Deleted notes" }));
    const list = await screen.findByRole("region", { name: "Deleted notes" });
    expect(await within(list).findByText("Old flow")).toBeInTheDocument();
    await userEvent.click(within(list).getByRole("button", { name: "Versions of Old flow" }));
    await screen.findByRole("region", { name: "Versions: Old flow" });
    expect(calls.map((c) => c.url)).toEqual([
      "/api/inbox/01D/deleted-notes",
      "/api/inbox/01D/notes/old1/versions?generation=3",
    ]);
  });
});
