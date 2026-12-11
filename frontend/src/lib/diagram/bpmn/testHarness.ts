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
