// Import and export in the BPMN editor (UC-04, UC-05), against the real
// bpmn-js and bpmn-auto-layout and a fake daemon:
// - TS-54: a file without DI is laid out, dry-run, saved and reopens the same.
// - TS-55: the client pre-check refuses oversize, DOCTYPE and ENTITY files
//   before any staging or request.
// - TS-56: missing or plane-breaking DI is laid out before the dry-run.
// - TS-57: a file auto-layout cannot handle is `layout_unsupported`.
// - TS-58: a dry-run refusal leaves the unsaved edits alone.
// - TS-75: model-namespace schema errors refuse; DI-only ones are repaired;
//   a source over budget may still import when the staged XML fits.
// - TS-59, TS-59b, TS-60: `.bpmn` export is bpmn-js's formatted XML; SVG
//   export parses, keeps every element id, and carries nothing executable.
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import Modeler from "bpmn-js/lib/Modeler";
import BpmnEditor, { type BpmnEditorProps } from "./BpmnEditor";
import { MAX_DIAGRAM_BYTES } from "./importDiagram";
import { installSvgShims } from "./svgShim";
import FR02_GOLDEN from "./fixtures/fr02_editor.bpmn?raw";
import {
  type Answer,
  type Call,
  captureDownloads,
  COLLABORATION_NO_DI,
  fakeDaemon,
  HOSTILE_NAME,
  HOSTILE_PROCESS,
  mountModeler,
  NO_DI_IDS,
  NO_DI_PROCESS,
  paletteCreate,
  resetFakeDaemon,
  SAVED_IDS,
  SAVED_PROCESS,
  TWO_PLANE_PROCESS,
} from "./testHarness";
import type { InboxNote } from "../../api";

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
const VALIDATE_URL = "/api/inbox/01D/notes/diagram/validate";

async function openEditor(props: Partial<BpmnEditorProps> = {}) {
  const onsaved = vi.fn();
  render(<BpmnEditor draftId="01D" listHash="lh" onsaved={onsaved} onclose={vi.fn()} note={SAVED_NOTE} {...props} />);
  const editor = await screen.findByRole("region", { name: /^Diagram editor/ });
  await waitFor(() => expect(editor.querySelector('[data-element-id="Task_1"], .djs-palette')).not.toBeNull());
  await waitFor(() => expect(imports).toHaveBeenCalledTimes(1));
  return { editor, onsaved };
}

/** An unsaved edit: one more task on the canvas. Returns the task count. */
function editDraft(editor: HTMLElement): number {
  paletteCreate(editor, "create.task", 420, 310);
  const n = editor.querySelectorAll(".djs-element[data-element-id^='Activity_']").length;
  expect(n).toBe(1);
  return n;
}

async function upload(editor: HTMLElement, text: string | Uint8Array<ArrayBuffer>, name = "flow.bpmn") {
  const file = new File([text], name, { type: "application/xml" });
  await userEvent.upload(within(editor).getByLabelText("Import .bpmn file"), file);
}

const has = (editor: HTMLElement, id: string) => editor.querySelector(`[data-element-id="${id}"]`) !== null;
const validations = (calls: Call[]) => calls.filter((c) => c.url === VALIDATE_URL);
const xmlOf = (call: Call) => String(call.body?.xml);

/** The draft is as it was: the edit is still there and still unsaved. */
function expectDraftKept(editor: HTMLElement, tasks: number) {
  expect(editor.querySelectorAll(".djs-element[data-element-id^='Activity_']")).toHaveLength(tasks);
  for (const id of SAVED_IDS) expect(has(editor, id)).toBe(true);
  expect(within(editor).getByText(/unsaved changes/i)).toBeInTheDocument();
}

const refusal = (code: string, extra: Record<string, unknown> = {}): Answer => ({
  status: 422,
  body: { error: `refused: ${code}`, code, ...extra },
});

/** Dry-runs answer by whether the XML carries DI; writes succeed. */
function daemon(onDryRun: (xml: string, nth: number) => Answer) {
  let n = 0;
  return fakeDaemon((call) => {
    if (call.url === VALIDATE_URL) return onDryRun(xmlOf(call), n++);
    const note = { ...SAVED_NOTE, body: String(call.body?.body), hash: "h2" };
    return { status: call.method === "POST" ? 201 : 200, body: { notes: [note], listHash: "lh2", note } };
  });
}

const OK: Answer = { status: 200, body: { ok: true } };
const hasDi = (xml: string) => xml.includes("BPMNShape");

describe("BpmnEditor import (TS-54..TS-58, TS-75)", () => {
  // TS-54
  it("lays out a file without DI, dry-runs it, swaps it in, saves it and reopens it the same", async () => {
    const calls = daemon((xml) => (hasDi(xml) ? OK : refusal("di_missing")));
    const { editor, onsaved } = await openEditor({ note: undefined });
    await upload(editor, NO_DI_PROCESS);
    await waitFor(() => expect(has(editor, "Imp_Task")).toBe(true));
    const [source, staged] = validations(calls);
    expect(xmlOf(source)).toBe(NO_DI_PROCESS);
    for (const id of NO_DI_IDS) expect(xmlOf(staged)).toContain(`bpmnElement="${id}"`);
    expect(calls.map((c) => c.method)).toEqual(["POST", "POST"]);
    await userEvent.click(within(editor).getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.map((c) => c.url)).toEqual([VALIDATE_URL, VALIDATE_URL, "/api/inbox/01D/notes"]);
    const saved = String(calls[2].body?.body);
    expect(saved).toBe(xmlOf(staged));
    cleanup();
    imports.mockClear();
    const reopened = await openEditor({ note: { ...SAVED_NOTE, body: saved } });
    for (const id of NO_DI_IDS) expect(has(reopened.editor, id)).toBe(true);
    const downloads = captureDownloads();
    await userEvent.click(within(reopened.editor).getByRole("button", { name: "Export .bpmn" }));
    await waitFor(() => expect(downloads).toHaveLength(1));
    expect(await downloads[0].text()).toBe(saved);
  });

  // TS-55
  const big = `<?xml version="1.0" encoding="UTF-8"?>\n<!--${"x".repeat(MAX_DIAGRAM_BYTES)}-->\n${SAVED_PROCESS.replace(/^<\?xml[^>]*>\n/, "")}`;
  it.each([
    ["oversize", big, "too_large"],
    ["DOCTYPE behind a BOM", `﻿<?xml version="1.0"?>\n<!DOCTYPE d [<!ENTITY x "y">]>\n<d/>`, "dtd_forbidden"],
    ["ENTITY after leading whitespace", `  \n\t<!ENTITY x SYSTEM "file:///etc/passwd">\n<d/>`, "dtd_forbidden"],
    ["DOCTYPE after a comment", `<?xml version="1.0"?>\n<!-- c -->\n<!DOCTYPE bpmn:definitions SYSTEM "http://x/">\n${SAVED_PROCESS.replace(/^<\?xml[^>]*>\n/, "")}`, "dtd_forbidden"],
  ])("refuses an %s file before staging or any request", async (_what, text, code) => {
    const calls = daemon(() => OK);
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, text);
    expect(await within(editor).findByRole("alert")).toHaveTextContent(code);
    expect(calls).toEqual([]);
    expect(imports).toHaveBeenCalledTimes(1);
    expectDraftKept(editor, tasks);
  });

  it("refuses a file that is not UTF-8 before any request", async () => {
    const calls = daemon(() => OK);
    const { editor } = await openEditor();
    await upload(editor, new Uint8Array([0x3c, 0x64, 0xff, 0xfe, 0x2f, 0x3e]));
    expect(await within(editor).findByRole("alert")).toHaveTextContent("not_xml");
    expect(calls).toEqual([]);
  });

  // TS-56
  it("lays out a file whose DI breaks the plane rules before the dry-run", async () => {
    const calls = daemon((xml) =>
      (xml.match(/<bpmndi:BPMNPlane /g) ?? []).length === 1 ? OK : refusal("di_unsupported_plane"),
    );
    const { editor } = await openEditor();
    await upload(editor, TWO_PLANE_PROCESS);
    await waitFor(() => expect(validations(calls)).toHaveLength(2));
    const staged = xmlOf(validations(calls)[1]);
    expect((staged.match(/<bpmndi:BPMNDiagram /g) ?? []).length).toBe(1);
    for (const id of SAVED_IDS) expect(staged).toContain(`bpmnElement="${id}"`);
    await waitFor(() => expect(within(editor).getByText(/unsaved changes/i)).toBeInTheDocument());
  });

  it("sends the laid-out XML, not the source, to the second dry-run", async () => {
    const calls = daemon((xml) => (hasDi(xml) ? OK : refusal("di_missing")));
    const { editor } = await openEditor();
    await upload(editor, NO_DI_PROCESS);
    await waitFor(() => expect(validations(calls)).toHaveLength(2));
    const [source, staged] = validations(calls).map(xmlOf);
    expect(hasDi(source)).toBe(false);
    expect(staged).toMatch(/<bpmndi:BPMNEdge id="[^"]+" bpmnElement="Imp_F1">/);
    expect(validations(calls).map((c) => c.body?.replaces_note_id)).toEqual(["dg1", "dg1"]);
  });

  // TS-57
  it("refuses a file auto-layout cannot handle as layout_unsupported and writes nothing", async () => {
    const calls = daemon((xml) => (hasDi(xml) ? OK : refusal("di_missing")));
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, COLLABORATION_NO_DI);
    expect(await within(editor).findByRole("alert")).toHaveTextContent("layout_unsupported");
    expect(calls.every((c) => c.url === VALIDATE_URL)).toBe(true);
    expect(has(editor, "C_Start")).toBe(false);
    expectDraftKept(editor, tasks);
  });

  // TS-58
  it("keeps the unsaved edits when the source dry-run refuses", async () => {
    const calls = daemon(() => refusal("sensitive_content", { category: "secret", location: "body line 3" }));
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, SAVED_PROCESS.replace(/Task_1/g, "Imported_Task"));
    const alert = await within(editor).findByRole("alert");
    expect(alert).toHaveTextContent("sensitive_content");
    expect(alert).toHaveTextContent("secret");
    expect(alert).toHaveTextContent("body line 3");
    expect(validations(calls)).toHaveLength(1);
    expect(has(editor, "Imported_Task")).toBe(false);
    expectDraftKept(editor, tasks);
  });

  it("keeps the unsaved edits when the staged dry-run refuses", async () => {
    const calls = daemon((_xml, nth) => (nth === 0 ? OK : refusal("di_dangling")));
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, SAVED_PROCESS.replace(/Task_1/g, "Imported_Task"));
    expect(await within(editor).findByRole("alert")).toHaveTextContent("di_dangling");
    expect(validations(calls)).toHaveLength(2);
    expect(has(editor, "Imported_Task")).toBe(false);
    expectDraftKept(editor, tasks);
    expect(calls.some((c) => c.method === "PUT")).toBe(false);
  });

  it("calls a layout the staged dry-run still refuses for DI layout_unsupported", async () => {
    const calls = daemon((_xml, nth) => (nth === 0 ? refusal("di_missing") : refusal("di_dangling")));
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, NO_DI_PROCESS);
    expect(await within(editor).findByRole("alert")).toHaveTextContent("layout_unsupported");
    expect(validations(calls)).toHaveLength(2);
    expect(has(editor, "Imp_Task")).toBe(false);
    expectDraftKept(editor, tasks);
  });

  it("keeps the unsaved edits when a laid-out file still fails a non-layout check", async () => {
    const calls = daemon((_xml, nth) =>
      nth === 0 ? refusal("di_missing") : refusal("item_budget_exceeded"),
    );
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, NO_DI_PROCESS);
    expect(await within(editor).findByRole("alert")).toHaveTextContent("item_budget_exceeded");
    expect(validations(calls)).toHaveLength(2);
    expectDraftKept(editor, tasks);
  });

  // TS-75
  it("refuses a model-namespace schema error even though bpmn-js would reserialise it", async () => {
    const reason = "line 3 model: Element '{http://www.omg.org/spec/BPMN/20100524/MODEL}task', attribute 'bogus': not allowed";
    const calls = daemon(() => refusal("schema_invalid", { reasons: [reason] }));
    const { editor } = await openEditor();
    const tasks = editDraft(editor);
    await upload(editor, SAVED_PROCESS.replace('<bpmn:task id="Task_1"', '<bpmn:task bogus="1" id="Task_1"'));
    const alert = await within(editor).findByRole("alert");
    expect(alert).toHaveTextContent("schema_invalid");
    expect(alert).toHaveTextContent(reason);
    expect(validations(calls)).toHaveLength(1);
    expect(imports).toHaveBeenCalledTimes(1);
    expectDraftKept(editor, tasks);
  });

  it("repairs a file whose only schema errors are in BPMNDI by layout, and saves it", async () => {
    const noBounds = SAVED_PROCESS.replace(
      '<bpmndi:BPMNShape id="End_1_di" bpmnElement="End_1"><dc:Bounds x="450" y="100" width="36" height="36"/></bpmndi:BPMNShape>',
      '<bpmndi:BPMNShape id="End_1_di" bpmnElement="End_1"></bpmndi:BPMNShape>',
    );
    const calls = daemon((_xml, nth) =>
      nth === 0
        ? refusal("schema_invalid", { reasons: ["line 17 BPMNDI: Element 'BPMNShape': Missing child element(s). Expected is ( Bounds )."] })
        : OK,
    );
    const { editor, onsaved } = await openEditor();
    await upload(editor, noBounds);
    await waitFor(() => expect(validations(calls)).toHaveLength(2));
    const staged = xmlOf(validations(calls)[1]);
    expect(staged).toMatch(/<bpmndi:BPMNShape id="[^"]+" bpmnElement="End_1">\s*<dc:Bounds /);
    await waitFor(() => expect(within(editor).getByText(/unsaved changes/i)).toBeInTheDocument());
    await userEvent.click(within(editor).getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.at(-1)?.method).toBe("PUT");
    expect(calls.at(-1)?.body?.body).toBe(staged);
  });

  it("imports a source over budget when the staged XML fits", async () => {
    const source = SAVED_PROCESS.replace("<bpmn:process", `<!--${" ".repeat(2000)}-->\n  <bpmn:process`);
    const calls = daemon((_xml, nth) => (nth === 0 ? refusal("item_budget_exceeded") : OK));
    const { editor, onsaved } = await openEditor({ note: undefined });
    await upload(editor, source);
    await waitFor(() => expect(validations(calls)).toHaveLength(2));
    const [first, second] = validations(calls).map(xmlOf);
    expect(first).toBe(source);
    expect(second.length).toBeLessThan(source.length);
    await waitFor(() => expect(has(editor, "Task_1")).toBe(true));
    await userEvent.click(within(editor).getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onsaved).toHaveBeenCalled());
    expect(calls.at(-1)?.body?.body).toBe(second);
  });
});

describe("BpmnEditor export (TS-59, TS-59b, TS-60)", () => {
  // TS-59: the download is bpmn-js's own formatted XML of the canvas.
  it("exports .bpmn as saveXML({format:true}) of the diagram", async () => {
    daemon(() => OK);
    const { editor } = await openEditor();
    const downloads = captureDownloads();
    await userEvent.click(within(editor).getByRole("button", { name: "Export .bpmn" }));
    await waitFor(() => expect(downloads).toHaveLength(1));
    const reference = await mountModeler(SAVED_PROCESS);
    const { xml } = await reference.modeler.saveXML({ format: true });
    reference.modeler.destroy();
    expect(downloads[0].name).toBe("Flow.bpmn");
    expect(downloads[0].type).toMatch(/xml/);
    expect(await downloads[0].text()).toBe(xml);
  });

  async function exportSvg(note: InboxNote) {
    daemon(() => OK);
    const { editor } = await openEditor({ note });
    const downloads = captureDownloads();
    await userEvent.click(within(editor).getByRole("button", { name: "Export SVG" }));
    await waitFor(() => expect(downloads).toHaveLength(1));
    expect(downloads[0].type).toBe("image/svg+xml");
    const text = await downloads[0].text();
    const doc = new DOMParser().parseFromString(text, "image/svg+xml");
    expect(doc.querySelector("parsererror")).toBeNull();
    expect(doc.documentElement.localName).toBe("svg");
    return { text, doc, name: downloads[0].name };
  }

  // TS-59b
  it("exports a benign FR-02 diagram as parseable SVG holding every element id", async () => {
    const { doc, name } = await exportSvg({ ...SAVED_NOTE, title: "FR-02 flow", body: FR02_GOLDEN });
    expect(name).toBe("FR-02_flow.svg");
    const ids = [...FR02_GOLDEN.matchAll(/<bpmn:(?!definitions|process|collaboration|laneSet|incoming|outgoing|flowNodeRef)\w+ id="([^"]+)"/g)].map((m) => m[1]);
    expect(ids.length).toBeGreaterThan(10);
    for (const id of ids) expect(doc.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
  });

  // TS-60
  it("exports hostile labels as SVG with no script, foreignObject or on* attribute", async () => {
    const { text, doc } = await exportSvg({ ...SAVED_NOTE, body: HOSTILE_PROCESS });
    expect(doc.querySelectorAll("script, foreignObject")).toHaveLength(0);
    const handlers = [...doc.querySelectorAll("*")].flatMap((el) =>
      [...el.attributes].filter((a) => /^on/i.test(a.name)).map((a) => a.name),
    );
    expect(handlers).toEqual([]);
    expect(text).not.toMatch(/<script|<foreignObject/i);
    const label = doc.querySelector('[data-element-id="Task_1"] text');
    expect(label?.textContent).toBe(HOSTILE_NAME);
  });
});
