// The BPMN editor (UC-01, UC-02) against the real bpmn-js Modeler and a
// fake daemon: create through the palette and context pad (TS-48, TS-49),
// every save refusal keeps the draft (TS-50), a sensitive hit asks the
// operator to confirm (TS-50, UC-01c), a conflict retries against the new
// hash (TS-51), and a saved diagram reopens as saved (TS-52). The bpmn.io
// watermark stays visible in the editor (TS-45).
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import Modeler from "bpmn-js/lib/Modeler";
import BpmnEditor, { type BpmnEditorProps } from "./BpmnEditor";
import { NEW_DIAGRAM_ROOT } from "./newDiagram";
import { installSvgShims } from "./svgShim";
import FR02_GOLDEN from "./fixtures/fr02_editor.bpmn?raw";
import {
  type Answer,
  buildFr02,
  type Call,
  captureDownloads,
  FR02_KINDS,
  fakeDaemon,
  paletteCreate,
  resetFakeDaemon,
  SAVED_IDS,
  SAVED_PROCESS,
} from "./testHarness";
import type { InboxNote } from "../../api";
import { OPERATOR_REQUIRED_MESSAGE } from "../../operator";

let imports: MockInstance<Modeler["importXML"]>;

beforeAll(() => installSvgShims());
beforeEach(() => {
  imports = vi.spyOn(Modeler.prototype, "importXML");
});
afterEach(() => {
  cleanup();
  resetFakeDaemon();
  vi.restoreAllMocks();
});

const SAVED_NOTE: InboxNote = { id: "dg1", type: "diagram", title: "Flow", body: SAVED_PROCESS, hash: "hd" };
const NOTES_URL = "/api/inbox/01D/notes";
const NOTE_URL = "/api/inbox/01D/notes/dg1";

const written = (call: Call, status = 201): Answer => {
  const note = { id: "dg9", type: "diagram", title: "Diagram", body: String(call.body?.body ?? ""), hash: "h9" };
  return { status, body: { notes: [note], listHash: "lh2", note } };
};

async function openEditor(props: Partial<BpmnEditorProps> = {}) {
  const onsaved = vi.fn();
  const onclose = vi.fn();
  render(<BpmnEditor draftId="01D" listHash="lh" onsaved={onsaved} onclose={onclose} {...props} />);
  const editor = await screen.findByRole("region", { name: /^Diagram editor/ });
  await waitFor(() => expect(editor.querySelector(".djs-palette")).not.toBeNull());
  return { editor, onsaved, onclose };
}

const has = (editor: HTMLElement, id: string) => editor.querySelector(`[data-element-id="${id}"]`) !== null;
const saveButton = (editor: HTMLElement) => within(editor).getByRole("button", { name: "Save diagram" });

/** Place a start event on a new diagram; returns how many start events the
 *  canvas shows. */
function placeStart(editor: HTMLElement, root = NEW_DIAGRAM_ROOT): number {
  paletteCreate(editor, "create.start-event", 150, 150, root);
  return editor.querySelectorAll(".djs-element[data-element-id^='Event_']").length;
}

async function exportedXml(editor: HTMLElement): Promise<string> {
  const downloads = captureDownloads();
  await userEvent.click(within(editor).getByRole("button", { name: "Export .bpmn" }));
  await waitFor(() => expect(downloads).toHaveLength(1));
  return downloads[0].text();
}

const kinds = (xml: string) =>
  [...xml.matchAll(/<bpmn:(\w+) /g)].map((m) => m[1]).filter((k) => FR02_KINDS.includes(k)).sort();

describe("BpmnEditor create (TS-48, TS-49)", () => {
  // TS-48: a start event placed through the palette is saved as a diagram.
  it("saves a new diagram with the start event the palette placed", async () => {
    const calls = fakeDaemon(written);
    const { editor, onsaved } = await openEditor();
    expect(placeStart(editor)).toBe(1);
    await userEvent.click(saveButton(editor));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls).toHaveLength(1);
    const [post] = calls;
    expect([post.method, post.url]).toEqual(["POST", NOTES_URL]);
    expect(post.headers.authorization).toBe("Bearer ctl-token");
    expect(post.body?.type).toBe("diagram");
    expect(post.body?.expectedListHash).toBe("lh");
    const xml = String(post.body?.body);
    const start = xml.match(/<bpmn:startEvent id="([^"]+)"/)?.[1];
    expect(start).toBeTruthy();
    expect(xml).toContain(`<bpmndi:BPMNShape id="${start}_di" bpmnElement="${start}">`);
    expect(onsaved).toHaveBeenCalledWith([expect.objectContaining({ id: "dg9" })], "lh2");
  });

  // TS-49: every FR-02 element, connected, reaches the server.
  it("saves every FR-02 element placed and connected through the palette and context pad", async () => {
    const calls = fakeDaemon(written);
    const { editor } = await openEditor();
    const made = buildFr02(editor, editorModeler(), NEW_DIAGRAM_ROOT);
    await userEvent.click(saveButton(editor));
    await waitFor(() => expect(calls).toHaveLength(1));
    const xml = String(calls[0].body?.body);
    expect(kinds(xml)).toEqual(kinds(FR02_GOLDEN));
    const chain = [made.start, made.userTask, made.exclusive, made.serviceTask, made.parallel, made.intermediate, made.end];
    for (let i = 1; i < chain.length; i++) {
      expect(xml).toMatch(new RegExp(`<bpmn:sequenceFlow id="[^"]+" sourceRef="${chain[i - 1].id}" targetRef="${chain[i].id}"`));
    }
    for (const el of [...chain, made.pool]) expect(xml).toContain(`bpmnElement="${el.id}"`);
    expect((xml.match(/<bpmn:lane id=/g) ?? []).length).toBe(2);
  });

  // TS-45: the editor shows bpmn-js's watermark, as bpmn-js renders it.
  it("shows the bpmn.io watermark, unaltered", async () => {
    fakeDaemon(written);
    const { editor } = await openEditor();
    const mark = editor.querySelector<HTMLAnchorElement>("a.bjs-powered-by");
    expect(mark).not.toBeNull();
    expect(mark!.getAttribute("href")).toMatch(/^https?:\/\/bpmn\.io$/);
    expect(mark!.querySelector("svg path")).not.toBeNull();
    const style = mark!.getAttribute("style") ?? "";
    expect(style).not.toMatch(/display:\s*none|visibility:\s*hidden|opacity:\s*0(\.0*)?(;|$)/);
    expect(mark!.hidden).toBe(false);
  });

  it("asks before discarding unsaved changes", async () => {
    const calls = fakeDaemon(written);
    const { editor, onclose } = await openEditor();
    placeStart(editor);
    await userEvent.click(within(editor).getByRole("button", { name: "Close editor" }));
    expect(onclose).not.toHaveBeenCalled();
    await userEvent.click(within(editor).getByRole("button", { name: "Keep editing" }));
    await userEvent.click(within(editor).getByRole("button", { name: "Close editor" }));
    await userEvent.click(within(editor).getByRole("button", { name: "Discard changes" }));
    expect(onclose).toHaveBeenCalled();
    expect(calls).toEqual([]);
  });

  it("closes without saving", async () => {
    const calls = fakeDaemon(written);
    const { editor, onclose } = await openEditor();
    await userEvent.click(within(editor).getByRole("button", { name: "Close editor" }));
    expect(onclose).toHaveBeenCalled();
    expect(calls).toEqual([]);
  });
});

describe("BpmnEditor canvas colours", () => {
  // bpmn-js gives context-pad entries a white background but no colour, so
  // under the app's dark theme they would inherit white text: white on white.
  it("draws the context pad, popup menu and label editor in bpmn-js's dark text colour", async () => {
    const { editor } = await openEditor({ note: SAVED_NOTE });
    const container = editor.querySelector(".djs-container");
    expect(container?.closest('[class~="text-[#22242a]"]')).not.toBeNull();
    expect(editor.className).not.toMatch(/text-\[#22242a\]/);
  });
});

describe("BpmnEditor full screen", () => {
  it("opens the canvas full screen and Esc returns it, keeping the unsaved draft", async () => {
    const calls = fakeDaemon(written);
    const { editor, onclose } = await openEditor();
    placeStart(editor);
    await userEvent.click(within(editor).getByRole("button", { name: "Full screen" }));
    expect(editor).toHaveAttribute("data-fullscreen", "true");
    expect(editor.className).toMatch(/\bfixed\b/);
    expect(within(editor).getByRole("button", { name: "Exit full screen" })).toHaveAttribute("aria-pressed", "true");
    expect(within(editor).getByRole("button", { name: "Save diagram" })).toBeEnabled();

    await userEvent.keyboard("{Escape}");
    expect(editor).toHaveAttribute("data-fullscreen", "false");
    expect(editor.className).not.toMatch(/\bfixed\b/);
    expect(onclose).not.toHaveBeenCalled();
    expect(within(editor).getByText("Unsaved changes")).toBeInTheDocument();
    expect(imports).toHaveBeenCalledTimes(1);
    expect(calls).toEqual([]);
  });

  it("leaves full screen from its own button", async () => {
    const { editor } = await openEditor({ note: SAVED_NOTE });
    await userEvent.click(within(editor).getByRole("button", { name: "Full screen" }));
    await userEvent.click(within(editor).getByRole("button", { name: "Exit full screen" }));
    expect(editor).toHaveAttribute("data-fullscreen", "false");
    expect(within(editor).getByRole("button", { name: "Full screen" })).toHaveAttribute("aria-pressed", "false");
  });
});

/** The first Modeler that imported XML: the editor's live canvas. */
function editorModeler(): Modeler {
  const modeler = imports.mock.contexts[0] as Modeler | undefined;
  if (!modeler) throw new Error("no Modeler imported anything");
  return modeler;
}

const REFUSALS: [string, number, Record<string, unknown>][] = [
  ["too_large", 413, { error: "request body too large", code: "too_large" }],
  ["dtd_forbidden", 422, { error: "DTDs and entities are not allowed", code: "dtd_forbidden" }],
  ["not_xml", 422, { error: "the diagram is not well-formed XML", code: "not_xml" }],
  [
    "schema_invalid",
    422,
    { error: "not valid BPMN 2.0", code: "schema_invalid", reasons: ["line 4 model: element 'x' is not expected"] },
  ],
  ["di_unsupported_plane", 422, { error: "two planes", code: "di_unsupported_plane" }],
  ["di_wrong_type", 422, { error: "shape points at a flow", code: "di_wrong_type" }],
  ["di_missing", 422, { error: "Event_1 has no shape", code: "di_missing" }],
  ["di_dangling", 422, { error: "bpmnElement X does not exist", code: "di_dangling" }],
  ["item_budget_exceeded", 422, { error: "the brief for system-analyst would not fit", code: "item_budget_exceeded" }],
];

describe("BpmnEditor save refusals (TS-50)", () => {
  it.each(REFUSALS)("shows %s, keeps the draft and sent plain XML", async (code, status, body) => {
    const calls = fakeDaemon(() => ({ status, body }));
    const { editor, onsaved } = await openEditor();
    placeStart(editor);
    await userEvent.click(saveButton(editor));
    const alert = await within(editor).findByRole("alert");
    expect(alert).toHaveTextContent(code);
    if (code === "schema_invalid") expect(alert).toHaveTextContent("line 4 model: element 'x' is not expected");
    expect(onsaved).not.toHaveBeenCalled();
    expect(editor.querySelectorAll(".djs-element[data-element-id^='Event_']")).toHaveLength(1);
    expect(within(editor).getByText(/unsaved changes/i)).toBeInTheDocument();
    expect(calls).toHaveLength(1);
    expect(Object.keys(calls[0].body ?? {}).sort()).toEqual(["body", "expectedListHash", "title", "type"]);
    expect(String(calls[0].body?.body)).toMatch(/^<\?xml version="1.0" encoding="UTF-8"\?>\n<bpmn:definitions /);
  });
});

const SENSITIVE: Answer = {
  status: 422,
  body: {
    error: "the diagram looks like it contains sensitive content (ssn); the operator must confirm it",
    code: "sensitive_content",
    category: "likely_phi",
    location: "body line 7",
  },
};

/** Answer the first write with a sensitive hit, then `next`. */
function sensitiveThen(next: (call: Call) => Answer) {
  let first = true;
  return (call: Call): Answer => {
    if (first) {
      first = false;
      return SENSITIVE;
    }
    return next(call);
  };
}

describe("BpmnEditor sensitive content (TS-50, UC-01c)", () => {
  it("names the category and location, and resends confirmed with the operator token", async () => {
    const calls = fakeDaemon(sensitiveThen(written));
    const { editor, onsaved } = await openEditor();
    placeStart(editor);
    await userEvent.click(saveButton(editor));
    const dialog = await screen.findByRole("alertdialog", { name: /sensitive content/i });
    expect(dialog).toHaveTextContent("likely_phi");
    expect(dialog).toHaveTextContent("body line 7");
    expect(calls).toHaveLength(1);
    await userEvent.click(within(dialog).getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls).toHaveLength(2);
    const [first, resend] = calls;
    expect([resend.method, resend.url]).toEqual(["POST", NOTES_URL]);
    expect(resend.body?.confirmSensitive).toBe(true);
    expect(resend.body?.body).toBe(first.body?.body);
    expect(resend.headers.authorization).toBe("Bearer op-token");
    expect(first.body?.confirmSensitive).toBeUndefined();
  });

  it("keeps the draft and sends nothing more on Cancel", async () => {
    const calls = fakeDaemon(sensitiveThen(written));
    const { editor, onsaved } = await openEditor();
    placeStart(editor);
    await userEvent.click(saveButton(editor));
    const dialog = await screen.findByRole("alertdialog", { name: /sensitive content/i });
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(calls).toHaveLength(1);
    expect(onsaved).not.toHaveBeenCalled();
    expect(editor.querySelectorAll(".djs-element[data-element-id^='Event_']")).toHaveLength(1);
    expect(within(editor).getByText(/unsaved changes/i)).toBeInTheDocument();
  });

  it("says the operator is needed when there is no operator session", async () => {
    const calls = fakeDaemon(sensitiveThen(written), { operator: false });
    const { editor, onsaved } = await openEditor();
    placeStart(editor);
    await userEvent.click(saveButton(editor));
    const dialog = await screen.findByRole("alertdialog", { name: /sensitive content/i });
    await userEvent.click(within(dialog).getByRole("button", { name: "Save anyway" }));
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
    expect(calls).toHaveLength(1);
    expect(onsaved).not.toHaveBeenCalled();
    expect(editor.querySelectorAll(".djs-element[data-element-id^='Event_']")).toHaveLength(1);
  });

  it("says the operator is needed when the daemon answers 403 operator_required", async () => {
    const calls = fakeDaemon(
      sensitiveThen(() => ({ status: 403, body: { error: OPERATOR_REQUIRED_MESSAGE, code: "operator_required" } })),
    );
    const { editor, onsaved } = await openEditor();
    placeStart(editor);
    await userEvent.click(saveButton(editor));
    const dialog = await screen.findByRole("alertdialog", { name: /sensitive content/i });
    await userEvent.click(within(dialog).getByRole("button", { name: "Save anyway" }));
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
    expect(calls).toHaveLength(2);
    expect(onsaved).not.toHaveBeenCalled();
  });

  it("resends a replace confirmed against the same hash", async () => {
    const calls = fakeDaemon(sensitiveThen((call) => written(call, 200)));
    const { editor, onsaved } = await openEditor({ note: SAVED_NOTE });
    paletteCreate(editor, "create.task", 420, 310);
    await userEvent.click(saveButton(editor));
    const dialog = await screen.findByRole("alertdialog", { name: /sensitive content/i });
    await userEvent.click(within(dialog).getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.map((c) => [c.method, c.url, c.body?.expectedHash, c.body?.confirmSensitive])).toEqual([
      ["PUT", NOTE_URL, "hd", undefined],
      ["PUT", NOTE_URL, "hd", true],
    ]);
    expect(calls[1].headers.authorization).toBe("Bearer op-token");
  });
});

describe("BpmnEditor conflict (TS-51)", () => {
  it("says the diagram changed, keeps the draft and retries against the new hash", async () => {
    let n = 0;
    const calls = fakeDaemon((call) =>
      n++ === 0
        ? { status: 409, body: { error: "conflict", current: { ...SAVED_NOTE, hash: "hd2" }, listHash: "lh2" } }
        : written(call, 200),
    );
    const { editor, onsaved } = await openEditor({ note: SAVED_NOTE });
    paletteCreate(editor, "create.task", 420, 310);
    const tasks = editor.querySelectorAll(".djs-element[data-element-id^='Activity_']").length;
    await userEvent.click(saveButton(editor));
    const alert = await within(editor).findByRole("alert");
    expect(alert).toHaveTextContent(/changed since you opened it/i);
    expect(onsaved).not.toHaveBeenCalled();
    expect(editor.querySelectorAll(".djs-element[data-element-id^='Activity_']")).toHaveLength(tasks);
    await userEvent.click(within(alert).getByRole("button", { name: "Keep mine" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.map((c) => [c.method, c.url, c.body?.expectedHash])).toEqual([
      ["PUT", NOTE_URL, "hd"],
      ["PUT", NOTE_URL, "hd2"],
    ]);
    expect(calls[1].body?.body).toBe(calls[0].body?.body);
  });

  it("loads theirs into the canvas and saves against their hash", async () => {
    const theirs = { ...SAVED_NOTE, title: "Their flow", body: SAVED_PROCESS.replace(/Task_1/g, "Their_Task"), hash: "hd2" };
    let n = 0;
    const calls = fakeDaemon((call) =>
      n++ === 0 ? { status: 409, body: { error: "conflict", current: theirs, listHash: "lh2" } } : written(call, 200),
    );
    const { editor, onsaved } = await openEditor({ note: SAVED_NOTE });
    paletteCreate(editor, "create.task", 420, 310);
    await userEvent.click(saveButton(editor));
    const alert = await within(editor).findByRole("alert");
    await userEvent.click(within(alert).getByRole("button", { name: "Load theirs" }));
    await waitFor(() => expect(has(editor, "Their_Task")).toBe(true));
    expect(has(editor, "Task_1")).toBe(false);
    expect(within(editor).getByLabelText("Diagram title")).toHaveValue("Their flow");
    paletteCreate(editor, "create.task", 420, 310);
    await userEvent.click(saveButton(editor));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.map((c) => c.body?.expectedHash)).toEqual(["hd", "hd2"]);
  });

  it("retries a new diagram against the list hash the conflict returned", async () => {
    let n = 0;
    const calls = fakeDaemon((call) =>
      n++ === 0 ? { status: 409, body: { error: "conflict", current: null, listHash: "lh2" } } : written(call),
    );
    const { editor, onsaved } = await openEditor();
    placeStart(editor);
    await userEvent.click(saveButton(editor));
    const alert = await within(editor).findByRole("alert");
    await userEvent.click(within(alert).getByRole("button", { name: "Keep mine" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.map((c) => c.body?.expectedListHash)).toEqual(["lh", "lh2"]);
  });
});

describe("BpmnEditor reopen (TS-52)", () => {
  it("reopens what it saved and re-exports the same XML", async () => {
    const calls = fakeDaemon(written);
    const first = await openEditor();
    placeStart(first.editor);
    await userEvent.click(saveButton(first.editor));
    await waitFor(() => expect(calls).toHaveLength(1));
    const saved = String(calls[0].body?.body);
    cleanup();
    const { editor } = await openEditor({ note: { ...SAVED_NOTE, body: saved } });
    expect(await exportedXml(editor)).toBe(saved);
  });

  it("shows every saved id at its saved place, and saves an edit as a replace", async () => {
    const calls = fakeDaemon((call) => written(call, 200));
    const { editor, onsaved } = await openEditor({ note: SAVED_NOTE });
    for (const id of SAVED_IDS) expect(has(editor, id)).toBe(true);
    const xml = await exportedXml(editor);
    for (const bounds of SAVED_PROCESS.match(/<dc:Bounds [^>]+\/>/g) ?? []) {
      expect(xml.replace(/ \/>/g, "/>")).toContain(bounds);
    }
    expect(within(editor).getByLabelText("Diagram title")).toHaveValue("Flow");
    paletteCreate(editor, "create.task", 420, 310);
    await userEvent.click(saveButton(editor));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls).toHaveLength(1);
    expect([calls[0].method, calls[0].url, calls[0].body?.expectedHash]).toEqual(["PUT", NOTE_URL, "hd"]);
    const body = String(calls[0].body?.body);
    for (const id of SAVED_IDS) expect(body).toContain(`id="${id}"`);
    expect(body).toMatch(/<bpmn:task id="Activity_/);
  });
});
