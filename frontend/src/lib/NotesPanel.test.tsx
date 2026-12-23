import { afterEach, describe, expect, it, vi, beforeAll, beforeEach } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import NotesPanel, { NoteAdder, isDefaultOnly, notesChangedSinceConversion } from "./NotesPanel";
import {
  addInboxNote,
  deleteInboxNote,
  reorderInboxNotes,
  updateInboxNote,
  type InboxNote,
} from "./api";

import { installSvgShims } from "./diagram/bpmn/svgShim";
import { paletteCreate, preloadViewerChunk, SAVED_IDS, SAVED_PROCESS } from "./diagram/bpmn/testHarness";

const modelerBuilt = vi.hoisted(() => vi.fn());
vi.mock("bpmn-js/lib/Modeler", () => ({ default: modelerBuilt }));

vi.mock("./api", () => ({
  addInboxNote: vi.fn(),
  updateInboxNote: vi.fn(),
  deleteInboxNote: vi.fn(),
  reorderInboxNotes: vi.fn(),
}));

const note = (over: Partial<InboxNote>): InboxNote => ({
  id: "n1",
  type: "general",
  title: "Note",
  body: "",
  hash: "h1",
  ...over,
});

const A = note({ id: "n1", title: "Problem", body: "Graph view", hash: "ha" });
const B = note({ id: "ac11", type: "acceptance_criteria", title: "Acceptance Criteria", body: "- AC", hash: "hb" });

function setup(over: Partial<Parameters<typeof NotesPanel>[0]> = {}) {
  const onchange = vi.fn();
  const onhelp = vi.fn();
  render(
    <NotesPanel
      draftId="01D"
      notes={[A, B]}
      listHash="lh"
      onchange={onchange}
      onhelp={onhelp}
      {...over}
    />,
  );
  return { onchange, onhelp };
}

const card = (title: string) => screen.getByRole("region", { name: `Note: ${title}` });

beforeEach(() => vi.clearAllMocks());

describe("NotesPanel", () => {
  it("shows every note with its title and type", () => {
    setup();
    expect(within(card("Problem")).getByLabelText("Note title")).toHaveValue("Problem");
    expect(within(card("Acceptance Criteria")).getByLabelText("Note type")).toHaveValue(
      "acceptance_criteria",
    );
  });

  // TS-21: a conflict on one note shows only on that note; others stay editable.
  it("keeps a conflict to the note that has it", async () => {
    const user = userEvent.setup();
    vi.mocked(updateInboxNote).mockResolvedValueOnce({
      kind: "conflict",
      current: { ...A, body: "Theirs", hash: "ha2" },
      listHash: "lh2",
    });
    setup();
    const a = card("Problem");
    await user.type(within(a).getByLabelText("Note body: Problem"), "!");
    await user.click(within(a).getByRole("button", { name: "Save note" }));
    expect(updateInboxNote).toHaveBeenCalledWith("01D", "n1", { type: "general", title: "Problem", body: "Graph view!" }, "ha");
    expect(within(a).getByRole("alert")).toHaveTextContent(/changed since you opened it/i);
    expect(within(card("Acceptance Criteria")).queryByRole("alert")).toBeNull();
    expect(within(card("Acceptance Criteria")).getByLabelText("Note body: Acceptance Criteria")).toBeEnabled();

    vi.mocked(updateInboxNote).mockResolvedValueOnce({
      kind: "ok",
      notes: [{ ...A, body: "Graph view!", hash: "ha3" }, B],
      listHash: "lh3",
    });
    await user.click(within(a).getByRole("button", { name: "Keep mine" }));
    expect(updateInboxNote).toHaveBeenLastCalledWith("01D", "n1", { type: "general", title: "Problem", body: "Graph view!" }, "ha2");
  });

  // TS-27: deleting asks first and sends nothing until confirmed.
  it("deletes only after confirmation", async () => {
    const user = userEvent.setup();
    vi.mocked(deleteInboxNote).mockResolvedValue({ kind: "ok", notes: [A], listHash: "lh2" });
    const { onchange } = setup();
    const b = card("Acceptance Criteria");
    await user.click(within(b).getByRole("button", { name: "Delete note" }));
    expect(deleteInboxNote).not.toHaveBeenCalled();
    await user.click(within(b).getByRole("button", { name: "Confirm delete" }));
    expect(deleteInboxNote).toHaveBeenCalledWith("01D", "ac11", "lh");
    expect(onchange).toHaveBeenCalledWith([A], "lh2");
  });

  it("reorders with move buttons against the list hash", async () => {
    const user = userEvent.setup();
    vi.mocked(reorderInboxNotes).mockResolvedValue({ kind: "ok", notes: [B, A], listHash: "lh2" });
    const { onchange } = setup();
    await user.click(within(card("Problem")).getByRole("button", { name: "Move note down" }));
    expect(reorderInboxNotes).toHaveBeenCalledWith("01D", ["ac11", "n1"], "lh");
    expect(onchange).toHaveBeenCalledWith([B, A], "lh2");
  });

  // TS-72: draft help is aimed at one note.
  it("asks the agent to improve one note", async () => {
    const user = userEvent.setup();
    const { onhelp } = setup();
    await user.click(within(card("Acceptance Criteria")).getByRole("button", { name: "Improve with agent" }));
    expect(onhelp).toHaveBeenCalledWith(B);
  });
});

// TS-46: an item view shows a diagram note through the read-only viewer:
// the saved elements are drawn, and nothing edits or saves the diagram.
describe("NotesPanel diagram notes", () => {
  beforeAll(async () => {
    installSvgShims();
    await preloadViewerChunk();
  });

  const D = note({ id: "dg1", type: "diagram", title: "Flow", body: SAVED_PROCESS, hash: "hd" });

  it("shows the saved diagram read-only", async () => {
    setup({ notes: [A, D] });
    const d = card("Flow");
    const fig = await within(d).findByRole("figure", { name: "Diagram: Flow" });
    await waitFor(() => expect(fig.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    for (const id of SAVED_IDS) {
      expect(fig.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    }
    expect(d.querySelector(".djs-palette")).toBeNull();
    expect(within(d).queryByLabelText("Note body: Flow")).toBeNull();
    expect(within(d).queryByLabelText("Note title")).toBeNull();
    expect(within(d).queryByLabelText("Note type")).toBeNull();
    expect(within(d).queryByRole("button", { name: /^save (note|diagram)/i })).toBeNull();
    // The viewer edits nothing: its one control shows the canvas full screen,
    // and the editor opens only on an explicit Edit.
    expect(within(fig).getAllByRole("button").map((b) => b.textContent)).toEqual(["Full screen"]);
    expect(within(d).getByRole("button", { name: "Edit" })).toBeInTheDocument();
    expect(within(d).queryByRole("textbox")).toBeNull();
    expect(within(d).getByText("Flow")).toBeInTheDocument();
    expect(modelerBuilt).not.toHaveBeenCalled();
  });

  it("never shows a diagram body as editable text", async () => {
    setup({ notes: [D] });
    await within(card("Flow")).findByRole("figure", { name: "Diagram: Flow" });
    expect(screen.queryByDisplayValue(/bpmn:definitions/)).toBeNull();
    expect(screen.queryByText(/bpmn:definitions/)).toBeNull();
  });

  it("keeps the other notes editable beside a diagram", async () => {
    setup({ notes: [A, D] });
    await within(card("Flow")).findByRole("figure", { name: "Diagram: Flow" });
    expect(within(card("Problem")).getByLabelText("Note title")).toHaveValue("Problem");
    expect(within(card("Problem")).getByRole("button", { name: "Save note" })).toBeInTheDocument();
  });

  it("still moves and deletes a diagram note as a whole", async () => {
    const user = userEvent.setup();
    vi.mocked(deleteInboxNote).mockResolvedValue({ kind: "ok", notes: [A], listHash: "lh2" });
    setup({ notes: [A, D] });
    const d = card("Flow");
    expect(within(d).getByRole("button", { name: "Move note up" })).toBeEnabled();
    await user.click(within(d).getByRole("button", { name: "Delete note" }));
    await user.click(within(d).getByRole("button", { name: "Confirm delete" }));
    expect(deleteInboxNote).toHaveBeenCalledWith("01D", "dg1", "lh");
  });
});

// UC-02, TS-52: "Edit" on a saved diagram opens it in the real Modeler, and
// a save replaces that note (PUT against its hash), never adds a new one.
describe("NotesPanel editing a saved diagram", () => {
  const D = note({ id: "dg1", type: "diagram", title: "Flow", body: SAVED_PROCESS, hash: "hd" });

  beforeAll(async () => {
    installSvgShims();
    await preloadViewerChunk();
    await import("./diagram/bpmn/BpmnEditor");
  });
  beforeEach(async () => {
    const { default: Real } = await vi.importActual<typeof import("bpmn-js/lib/Modeler")>("bpmn-js/lib/Modeler");
    modelerBuilt.mockImplementation(function (options: ConstructorParameters<typeof Real>[0]) {
      return new Real(options);
    });
  });
  afterEach(() => modelerBuilt.mockReset());

  async function openEditor() {
    await userEvent.click(within(card("Flow")).getByRole("button", { name: "Edit" }));
    const editor = await screen.findByRole("region", { name: "Diagram editor: Flow" });
    await waitFor(() => expect(editor.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    return editor;
  }

  it("opens the saved diagram in the editor", async () => {
    setup({ notes: [A, D] });
    const editor = await openEditor();
    for (const id of SAVED_IDS) expect(editor.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    expect(editor.querySelector(".djs-palette")).not.toBeNull();
    expect(within(editor).getByLabelText("Diagram title")).toHaveValue("Flow");
    expect(within(card("Flow")).queryByRole("figure")).toBeNull();
  });

  it("replaces the note on save and returns to the viewer", async () => {
    const saved = { ...D, hash: "hd2" };
    vi.mocked(updateInboxNote).mockResolvedValue({ kind: "ok", notes: [A, saved], listHash: "lh2" });
    const { onchange } = setup({ notes: [A, D] });
    const editor = await openEditor();
    paletteCreate(editor, "create.start-event", 150, 300, "p");
    await userEvent.click(within(editor).getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onchange).toHaveBeenCalledWith([A, saved], "lh2"));
    expect(addInboxNote).not.toHaveBeenCalled();
    expect(updateInboxNote).toHaveBeenCalledTimes(1);
    const [draftId, noteId, patch, expectedHash] = vi.mocked(updateInboxNote).mock.calls[0];
    expect([draftId, noteId, expectedHash, patch.title]).toEqual(["01D", "dg1", "hd", "Flow"]);
    expect(patch.body).toMatch(/<bpmn:task id="Task_1"/);
    expect(patch.body?.match(/<bpmn:startEvent /g)).toHaveLength(2);
    await waitFor(() => expect(screen.queryByRole("region", { name: /^Diagram editor/ })).toBeNull());
    expect(within(card("Flow")).getByRole("figure", { name: "Diagram: Flow" })).toBeInTheDocument();
  });

  it("closes without writing when nothing changed", async () => {
    setup({ notes: [A, D] });
    const editor = await openEditor();
    await userEvent.click(within(editor).getByRole("button", { name: "Close editor" }));
    expect(screen.queryByRole("region", { name: /^Diagram editor/ })).toBeNull();
    expect(updateInboxNote).not.toHaveBeenCalled();
    expect(await within(card("Flow")).findByRole("figure", { name: "Diagram: Flow" })).toBeInTheDocument();
  });
});

describe("NoteAdder", () => {
  // TS-19 / TS-56: adding a typed note calls the API and shows the PHI notice.
  it("adds a typed note and reports the new list", async () => {
    const user = userEvent.setup();
    const added = note({ id: "ac11", type: "acceptance_criteria", title: "Acceptance Criteria" });
    vi.mocked(addInboxNote).mockResolvedValue({ kind: "ok", notes: [A, added], listHash: "lh2", note: added });
    const onchange = vi.fn();
    render(<NoteAdder draftId="01D" listHash="lh" onchange={onchange} />);
    expect(screen.getByText(/PHI/)).toBeInTheDocument();
    await user.selectOptions(screen.getByLabelText("New note type"), "acceptance_criteria");
    expect(screen.getByLabelText("New note title")).toHaveValue("Acceptance Criteria");
    await user.click(screen.getByRole("button", { name: "Add note" }));
    expect(addInboxNote).toHaveBeenCalledWith(
      "01D",
      { type: "acceptance_criteria", title: "Acceptance Criteria", body: "" },
      "lh",
    );
    expect(onchange).toHaveBeenCalledWith([A, added], "lh2");
  });

  it("says when the list moved underneath it", async () => {
    const user = userEvent.setup();
    vi.mocked(addInboxNote).mockResolvedValue({ kind: "conflict", current: null, listHash: "lh9" });
    render(<NoteAdder draftId="01D" listHash="lh" onchange={vi.fn()} onstale={vi.fn()} />);
    await user.type(screen.getByLabelText("New note title"), "Context");
    await user.click(screen.getByRole("button", { name: "Add note" }));
    expect(screen.getByRole("alert")).toHaveTextContent(/changed/i);
  });
});

describe("note helpers", () => {
  it("treats a lone default note as the plain body", () => {
    expect(isDefaultOnly([note({})])).toBe(true);
    expect(isDefaultOnly([note({ title: "Problem" })])).toBe(false);
    expect(isDefaultOnly([A, B])).toBe(false);
    expect(isDefaultOnly([])).toBe(true);
  });

  // TS-67: notes edited after conversion are flagged against the last wave.
  it("flags notes changed since the last conversion", () => {
    const conv = (h?: string) => ({ outcome: "created", notesListHash: h });
    expect(notesChangedSinceConversion([conv("old")], "new")).toBe(true);
    expect(notesChangedSinceConversion([conv("old"), conv("new")], "new")).toBe(false);
    expect(notesChangedSinceConversion([conv(undefined)], "new")).toBe(false);
    expect(notesChangedSinceConversion([], "new")).toBe(false);
  });
});
