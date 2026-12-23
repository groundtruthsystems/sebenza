/**
 * Test-only harness for driving the real bpmn-js Modeler under happy-dom
 * through DOM events, the way an operator would (TS-45, TS-48, TS-49), and a
 * fake daemon behind `fetch` that records every request.
 */
import { vi } from "vitest";
import Modeler from "bpmn-js/lib/Modeler";
import { clearOperatorToken } from "../../operator";
import { installSvgShims } from "./svgShim";

export const ONE_START = `<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:bpmndi="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:dc="http://www.omg.org/spec/DD/20100524/DC" id="d" targetNamespace="urn:t">
  <bpmn:process id="p" isExecutable="false"><bpmn:startEvent id="S1"/></bpmn:process>
  <bpmndi:BPMNDiagram id="dg"><bpmndi:BPMNPlane id="pl" bpmnElement="p">
    <bpmndi:BPMNShape id="S1_di" bpmnElement="S1"><dc:Bounds x="100" y="100" width="36" height="36"/></bpmndi:BPMNShape>
  </bpmndi:BPMNPlane></bpmndi:BPMNDiagram>
</bpmn:definitions>`;

/** Dispatch a left-button mouse event at client coordinates. */
export function mouse(type: string, target: EventTarget, x = 0, y = 0): void {
  target.dispatchEvent(
    new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 0 }),
  );
}

/** Mount a real Modeler with `xml` imported. Call `modeler.destroy()` after. */
export async function mountModeler(xml: string): Promise<{ container: HTMLElement; modeler: Modeler }> {
  installSvgShims();
  const container = document.createElement("div");
  document.body.appendChild(container);
  const modeler = new Modeler({ container });
  await modeler.importXML(xml);
  return { container, modeler };
}

/** Select element `id` by clicking it. */
export function clickElement(container: HTMLElement, id: string, x: number, y: number): void {
  const gfx = container.querySelector(`[data-element-id="${id}"]`);
  if (!gfx) throw new Error(`no element ${id}`);
  mouse("mousedown", gfx, x, y);
  mouse("mouseup", gfx, x, y);
  mouse("click", gfx, x, y);
}

/** Start a palette create, move over the root element and click to drop. */
export function paletteCreate(container: HTMLElement, action: string, x: number, y: number, rootId = "p"): void {
  const entry = container.querySelector(`.djs-palette [data-action="${action}"]`);
  if (!entry) throw new Error(`no palette entry ${action}`);
  mouse("click", entry, 10, 10);
  const root = container.querySelector(`[data-element-id="${rootId}"]`);
  if (!root) throw new Error("no root element");
  mouse("mouseover", root, x, y);
  mouse("mousemove", document, x - 20, y - 10);
  mouse("mousemove", document, x, y);
  mouse("mouseup", root, x, y);
  mouse("click", root, x, y);
}

const NS =
  'xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:bpmndi="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:dc="http://www.omg.org/spec/DD/20100524/DC" xmlns:di="http://www.omg.org/spec/DD/20100524/DI"';

/** A saved FR-02 process: start, task, exclusive gateway, end, three flows. */
export const SAVED_PROCESS = `<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions ${NS} id="d" targetNamespace="urn:t">
  <bpmn:process id="p" isExecutable="false">
    <bpmn:startEvent id="Start_1" name="Request received"/>
    <bpmn:task id="Task_1" name="Triage"/>
    <bpmn:exclusiveGateway id="Gateway_1" name="Valid?"/>
    <bpmn:endEvent id="End_1" name="Done"/>
    <bpmn:sequenceFlow id="Flow_1" sourceRef="Start_1" targetRef="Task_1"/>
    <bpmn:sequenceFlow id="Flow_2" sourceRef="Task_1" targetRef="Gateway_1"/>
    <bpmn:sequenceFlow id="Flow_3" sourceRef="Gateway_1" targetRef="End_1"/>
  </bpmn:process>
  <bpmndi:BPMNDiagram id="dg"><bpmndi:BPMNPlane id="pl" bpmnElement="p">
    <bpmndi:BPMNShape id="Start_1_di" bpmnElement="Start_1"><dc:Bounds x="100" y="100" width="36" height="36"/></bpmndi:BPMNShape>
    <bpmndi:BPMNShape id="Task_1_di" bpmnElement="Task_1"><dc:Bounds x="190" y="78" width="100" height="80"/></bpmndi:BPMNShape>
    <bpmndi:BPMNShape id="Gateway_1_di" bpmnElement="Gateway_1"><dc:Bounds x="345" y="93" width="50" height="50"/></bpmndi:BPMNShape>
    <bpmndi:BPMNShape id="End_1_di" bpmnElement="End_1"><dc:Bounds x="450" y="100" width="36" height="36"/></bpmndi:BPMNShape>
    <bpmndi:BPMNEdge id="Flow_1_di" bpmnElement="Flow_1"><di:waypoint x="136" y="118"/><di:waypoint x="190" y="118"/></bpmndi:BPMNEdge>
    <bpmndi:BPMNEdge id="Flow_2_di" bpmnElement="Flow_2"><di:waypoint x="290" y="118"/><di:waypoint x="345" y="118"/></bpmndi:BPMNEdge>
    <bpmndi:BPMNEdge id="Flow_3_di" bpmnElement="Flow_3"><di:waypoint x="395" y="118"/><di:waypoint x="450" y="118"/></bpmndi:BPMNEdge>
  </bpmndi:BPMNPlane></bpmndi:BPMNDiagram>
</bpmn:definitions>`;

/** The element ids {@link SAVED_PROCESS} holds. */
export const SAVED_IDS = ["Start_1", "Task_1", "Gateway_1", "End_1", "Flow_1", "Flow_2", "Flow_3"];

/** Markup-looking text a hostile file might carry in labels (TS-61). */
export const HOSTILE_NAME = '<img src=x onerror="window.__pwned=1">';
export const HOSTILE_DOC = "<script>window.__pwned=1</script>";

const esc = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

/** {@link SAVED_PROCESS} with hostile text in a task name and documentation. */
export const HOSTILE_PROCESS = SAVED_PROCESS.replace(
  '<bpmn:task id="Task_1" name="Triage"/>',
  `<bpmn:task id="Task_1" name="${esc(HOSTILE_NAME)}"><bpmn:documentation>${esc(HOSTILE_DOC)}</bpmn:documentation></bpmn:task>`,
);

/** Click a context-pad entry of the selected element. */
export function padAction(container: HTMLElement, action: string): void {
  const entry = container.querySelector(`.djs-context-pad [data-action="${action}"]`);
  if (!entry) throw new Error(`no context-pad entry ${action}`);
  mouse("click", entry);
}

/** Click an entry of the open popup menu (the replace menu). */
export function popupAction(id: string): void {
  const entry = document.querySelector(`.djs-popup [data-id="${id}"]`);
  if (!entry) throw new Error(`no popup entry ${id}`);
  mouse("click", entry);
}

interface Shape {
  id: string;
  type: string;
  x: number;
  y: number;
  width: number;
  height: number;
}

interface Registry {
  get(id: string): Shape | undefined;
  getAll(): Shape[];
  filter(fn: (e: Shape) => boolean): Shape[];
}

/** Drives a mounted Modeler by element: clears the selection on the root,
 *  then clicks the element, so its context pad opens fresh. */
export function driver(container: HTMLElement, modeler: Modeler) {
  const registry = modeler.get<Registry>("elementRegistry");
  const rootId = () => modeler.get<{ getRootElement(): { id: string } }>("canvas").getRootElement().id;
  const ids = () => new Set(registry.getAll().map((e) => e.id));
  const select = (e: Shape) => {
    const root = container.querySelector(`[data-element-id="${rootId()}"]`);
    if (root) mouse("click", root, 2000, 2000);
    clickElement(container, e.id, e.x + e.width / 2, e.y + e.height / 2);
  };
  /** Run `act` and return the first new element of `type` it made. */
  const made = (type: string, act: () => void): Shape => {
    const before = ids();
    act();
    const found = registry.filter((e) => e.type === type && !before.has(e.id))[0];
    if (!found) throw new Error(`no new ${type}`);
    return found;
  };
  const append = (from: Shape, action: string, type: string) =>
    made(type, () => {
      select(from);
      padAction(container, action);
    });
  /** Replace keeps the element's id and changes its type. */
  const replace = (target: Shape, entry: string, type: string): Shape => {
    select(target);
    padAction(container, "replace");
    popupAction(entry);
    const found = registry.get(target.id);
    if (found?.type !== type) throw new Error(`${target.id} is not a ${type}`);
    return found;
  };
  return { registry, rootId, select, made, append, replace };
}

/**
 * TS-49: build every FR-02 element through the palette and the context pad:
 * start, user task, exclusive gateway, service task, parallel gateway, an
 * intermediate event and end, chained by sequence flows, then a pool around them split into two
 * lanes. Returns the ids it made, by kind.
 */
export function buildFr02(container: HTMLElement, modeler: Modeler, rootId: string) {
  const d = driver(container, modeler);
  const start = d.made("bpmn:StartEvent", () => paletteCreate(container, "create.start-event", 150, 150, rootId));
  const userTask = d.replace(d.append(start, "append.append-task", "bpmn:Task"), "replace-with-user-task", "bpmn:UserTask");
  const exclusive = d.append(userTask, "append.gateway", "bpmn:ExclusiveGateway");
  const serviceTask = d.replace(
    d.append(exclusive, "append.append-task", "bpmn:Task"),
    "replace-with-service-task",
    "bpmn:ServiceTask",
  );
  const parallel = d.replace(
    d.append(serviceTask, "append.gateway", "bpmn:ExclusiveGateway"),
    "replace-with-parallel-gateway",
    "bpmn:ParallelGateway",
  );
  const intermediate = d.append(parallel, "append.intermediate-event", "bpmn:IntermediateThrowEvent");
  const end = d.append(intermediate, "append.end-event", "bpmn:EndEvent");
  const pool = d.made("bpmn:Participant", () =>
    paletteCreate(container, "create.participant-expanded", 400, 600, d.rootId()),
  );
  d.select(pool);
  padAction(container, "lane-divide-two");
  return { start, userTask, exclusive, serviceTask, parallel, intermediate, end, pool };
}

/** One request the fake daemon received. */
export interface Call {
  url: string;
  method: string;
  headers: Record<string, string>;
  body: Record<string, unknown> | undefined;
}

export type Answer = { status: number; body: unknown };

/** The FR-02 element kinds, as BPMN XML names them. */
export const FR02_KINDS = [
  "startEvent",
  "endEvent",
  "userTask",
  "serviceTask",
  "exclusiveGateway",
  "parallelGateway",
  "intermediateThrowEvent",
  "participant",
  "lane",
  "sequenceFlow",
];

/**
 * Replace `fetch` with a fake daemon. `answer` serves every inbox call;
 * `/api/operator/session` hands out `op-token` unless `operator` is false.
 * Sets the control token to `ctl-token`. Call {@link resetFakeDaemon} after.
 */
export function fakeDaemon(answer: (call: Call) => Answer, options: { operator?: boolean } = {}): Call[] {
  const calls: Call[] = [];
  window.__SEBENZA_CONTROL_TOKEN__ = "ctl-token";
  clearOperatorToken();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (input: string | URL | Request, init?: RequestInit) => {
      const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
      if (url.endsWith("/api/operator/session")) {
        const ok = options.operator !== false;
        return json(ok ? 200 : 401, ok ? { token: "op-token", expiresAt: 9_999_999_999 } : { error: "no" });
      }
      const text = typeof init?.body === "string" ? init.body : undefined;
      const call: Call = {
        url,
        method: init?.method ?? "GET",
        headers: Object.fromEntries(new Headers(init?.headers).entries()),
        body: text ? (JSON.parse(text) as Record<string, unknown>) : undefined,
      };
      calls.push(call);
      const { status, body } = answer(call);
      return json(status, body);
    }),
  );
  return calls;
}

function json(status: number, body: unknown): Response {
  if (status === 204) return new Response(null, { status });
  return new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
}

export function resetFakeDaemon(): void {
  vi.unstubAllGlobals();
  clearOperatorToken();
  delete window.__SEBENZA_CONTROL_TOKEN__;
}

/** A downloaded file: its name, MIME type and text. */
export interface Download {
  name: string;
  type: string;
  text: () => Promise<string>;
}

/** Capture files the page offers for download (blob URL + anchor click). */
export function captureDownloads(): Download[] {
  const blobs = new Map<string, Blob>();
  const downloads: Download[] = [];
  let n = 0;
  vi.spyOn(URL, "createObjectURL").mockImplementation((blob) => {
    const url = `blob:test/${n++}`;
    blobs.set(url, blob as Blob);
    return url;
  });
  vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
    const blob = blobs.get(this.href) ?? blobs.get(this.getAttribute("href") ?? "");
    if (blob) downloads.push({ name: this.download, type: blob.type, text: () => blob.text() });
  });
  return downloads;
}

/** A single process without any DI (TS-54, TS-56): auto-layout must place it. */
export const NO_DI_PROCESS = `<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" id="d" targetNamespace="urn:t">
  <bpmn:process id="p" isExecutable="false">
    <bpmn:startEvent id="Imp_Start"/>
    <bpmn:task id="Imp_Task" name="Check"/>
    <bpmn:endEvent id="Imp_End"/>
    <bpmn:sequenceFlow id="Imp_F1" sourceRef="Imp_Start" targetRef="Imp_Task"/>
    <bpmn:sequenceFlow id="Imp_F2" sourceRef="Imp_Task" targetRef="Imp_End"/>
  </bpmn:process>
</bpmn:definitions>`;

/** The element ids {@link NO_DI_PROCESS} holds. */
export const NO_DI_IDS = ["Imp_Start", "Imp_Task", "Imp_End", "Imp_F1", "Imp_F2"];

/** {@link SAVED_PROCESS}'s layout split across two planes (fails the plane
 *  rules: TS-56). */
export const TWO_PLANE_PROCESS = SAVED_PROCESS.replace(
  /(<bpmndi:BPMNEdge id="Flow_3_di"[\s\S]*?<\/bpmndi:BPMNEdge>)\s*<\/bpmndi:BPMNPlane><\/bpmndi:BPMNDiagram>/,
  `</bpmndi:BPMNPlane></bpmndi:BPMNDiagram>
  <bpmndi:BPMNDiagram id="dg2"><bpmndi:BPMNPlane id="pl2" bpmnElement="p">$1</bpmndi:BPMNPlane></bpmndi:BPMNDiagram>`,
);

/** A pool with lanes and no DI: auto-layout lays out a single process only,
 *  never pools or lanes (TS-57). */
export const COLLABORATION_NO_DI = `<?xml version="1.0" encoding="UTF-8"?>
<bpmn:definitions xmlns:bpmn="http://www.omg.org/spec/BPMN/20100524/MODEL" id="d" targetNamespace="urn:t">
  <bpmn:collaboration id="c"><bpmn:participant id="Pool_1" processRef="p"/></bpmn:collaboration>
  <bpmn:process id="p" isExecutable="false">
    <bpmn:laneSet id="ls"><bpmn:lane id="Lane_1"><bpmn:flowNodeRef>C_Start</bpmn:flowNodeRef></bpmn:lane></bpmn:laneSet>
    <bpmn:startEvent id="C_Start"/>
  </bpmn:process>
</bpmn:definitions>`;

/**
 * Load the lazy viewer chunk now, so `LazyBpmnViewer` resolves it from the
 * module cache. Cold, its first `import()` transforms all of bpmn-js and,
 * under a busy full-suite run, can outlast a `findBy*` wait; tests that are
 * not about chunk loading (LazyBpmnViewer.test.tsx is) call this in
 * `beforeAll`.
 */
export async function preloadViewerChunk(): Promise<void> {
  await import("./BpmnViewer");
}

/**
 * Record every string written to `innerHTML` on any element until `stop()`.
 * React's `dangerouslySetInnerHTML` writes through this setter, so a diagram
 * text that never shows up here never reached a raw-HTML sink (TS-61).
 */
export function recordInnerHtml(): { writes: string[]; stop: () => void } {
  let proto: object | null = Element.prototype;
  while (proto && !Object.getOwnPropertyDescriptor(proto, "innerHTML")) proto = Object.getPrototypeOf(proto);
  if (!proto) throw new Error("no innerHTML setter");
  const owner = proto;
  const original = Object.getOwnPropertyDescriptor(owner, "innerHTML") as PropertyDescriptor;
  const writes: string[] = [];
  Object.defineProperty(owner, "innerHTML", {
    ...original,
    set(this: Element, value: string) {
      writes.push(String(value));
      original.set?.call(this, value);
    },
  });
  return { writes, stop: () => Object.defineProperty(owner, "innerHTML", original) };
}
