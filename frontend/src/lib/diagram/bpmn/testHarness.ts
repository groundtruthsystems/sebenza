/**
 * Test-only harness for driving the real bpmn-js Modeler under happy-dom
 * through DOM events, the way an operator would (TS-45, TS-48, TS-49).
 */
import Modeler from "bpmn-js/lib/Modeler";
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
export function paletteCreate(container: HTMLElement, action: string, x: number, y: number): void {
  const entry = container.querySelector(`.djs-palette [data-action="${action}"]`);
  if (!entry) throw new Error(`no palette entry ${action}`);
  mouse("click", entry, 10, 10);
  const root = container.querySelector('[data-element-id="p"]');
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
