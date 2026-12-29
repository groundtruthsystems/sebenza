// The bpmn-js half of an import (UC-04, UC-04b): a staging Modeler that is
// never attached to the page loads the candidate and saves it back out, so
// what reaches the dry-run and the draft is bpmn-js's own serialisation.
// Auto-layout generates DI for a single process; pools, lanes and several
// processes are beyond it.
import Modeler from "bpmn-js/lib/Modeler";
import { layoutProcess } from "bpmn-auto-layout";

interface ModdleElement {
  $type: string;
  id?: string;
  rootElements?: ModdleElement[];
  diagrams?: unknown[];
  flowElements?: ModdleElement[];
  laneSets?: unknown[];
  sourceRef?: ModdleElement;
  targetRef?: ModdleElement;
  incoming?: ModdleElement[];
  outgoing?: ModdleElement[];
}

interface Bounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface PlaneElement extends ModdleElement {
  bpmnElement?: ModdleElement;
  bounds?: Bounds;
  isExpanded?: boolean;
  waypoint?: { x: number; y: number }[];
}

/** Where auto-layout put each element, as the daemon takes it. */
export interface Positions {
  shapes: ({ elementId: string; expanded?: boolean } & Bounds)[];
  edges: { elementId: string; points: { x: number; y: number }[] }[];
}

interface Moddle {
  create(type: string, fields: object): ModdleElement;
  fromXML(xml: string): Promise<{ rootElement: ModdleElement }>;
  toXML(element: ModdleElement, options?: { format?: boolean }): Promise<{ xml: string }>;
}

/** Run `use` with a detached Modeler, destroyed afterwards. */
async function withStaging<T>(use: (modeler: Modeler) => Promise<T>): Promise<T> {
  const modeler = new Modeler();
  try {
    return await use(modeler);
  } finally {
    modeler.destroy();
  }
}

const parse = (xml: string) => withStaging((m) => m.get<Moddle>("moddle").fromXML(xml));

/** Load `xml` into a staging Modeler and save it back, formatted. */
export function stage(xml: string): Promise<string> {
  return withStaging(async (modeler) => {
    await modeler.importXML(xml);
    const { xml: out } = await modeler.saveXML({ format: true });
    if (!out) throw new Error("bpmn-js produced no XML");
    return out;
  });
}

/** True when the file carries any diagram (DI) at all. */
export async function hasLayout(xml: string): Promise<boolean> {
  const { rootElement } = await parse(xml);
  return (rootElement.diagrams?.length ?? 0) > 0;
}

/** The one process auto-layout can lay out, or why there is none. */
function layoutTarget(definitions: ModdleElement): ModdleElement {
  const roots = definitions.rootElements ?? [];
  const processes = roots.filter((r) => r.$type === "bpmn:Process");
  if (roots.some((r) => r.$type === "bpmn:Collaboration")) throw new Error("the file has pools");
  if (processes.length !== 1) throw new Error(`the file has ${processes.length} processes; one is supported`);
  const [process] = processes;
  if ((process.laneSets?.length ?? 0) > 0) throw new Error("the file has lanes");
  return process;
}

const addOnce = (list: ModdleElement[] | undefined, item: ModdleElement) =>
  list?.includes(item) ? list : [...(list ?? []), item];

const SUB_PROCESSES = ["bpmn:SubProcess", "bpmn:Transaction", "bpmn:AdHocSubProcess"];

/** Every sub-process of `process`, however deep. */
function subProcesses(process: ModdleElement): ModdleElement[] {
  const own = (process.flowElements ?? []).filter((e) => SUB_PROCESSES.includes(e.$type));
  return own.flatMap((sub) => [sub, ...subProcesses(sub)]);
}

/** auto-layout follows `incoming`/`outgoing`, which many hand-written files
 *  leave out; derive them from each sequence flow's `sourceRef`/`targetRef`. */
function linkFlows(process: ModdleElement): void {
  for (const flow of process.flowElements ?? []) {
    if (flow.$type !== "bpmn:SequenceFlow" || !flow.sourceRef || !flow.targetRef) continue;
    flow.sourceRef.outgoing = addOnce(flow.sourceRef.outgoing, flow);
    flow.targetRef.incoming = addOnce(flow.targetRef.incoming, flow);
  }
}

/** auto-layout draws a sub-process around its contents only where the file
 *  already draws it expanded; otherwise it stacks the contents over the rest. */
function expandAll(moddle: Moddle, definitions: ModdleElement, process: ModdleElement, subs: ModdleElement[]): void {
  const planeElement = subs.map((bpmnElement) =>
    moddle.create("bpmndi:BPMNShape", {
      bpmnElement,
      isExpanded: true,
      bounds: moddle.create("dc:Bounds", { x: 0, y: 0, width: 1, height: 1 }),
      id: `${bpmnElement.id}_expanded_di`,
    }),
  );
  const plane = moddle.create("bpmndi:BPMNPlane", { bpmnElement: process, planeElement });
  definitions.diagrams = [moddle.create("bpmndi:BPMNDiagram", { plane })];
}

/** The positions in `xml`, which auto-layout has just laid out. */
export async function positionsOf(xml: string): Promise<Positions> {
  const { rootElement } = await parse(xml);
  const [diagram] = (rootElement.diagrams ?? []) as { plane?: { planeElement?: PlaneElement[] } }[];
  const out: Positions = { shapes: [], edges: [] };
  for (const { $type, bpmnElement, bounds, isExpanded, waypoint } of diagram?.plane?.planeElement ?? []) {
    const elementId = bpmnElement?.id;
    if (!elementId) continue;
    if ($type === "bpmndi:BPMNEdge") {
      out.edges.push({ elementId, points: (waypoint ?? []).map(({ x, y }) => ({ x, y })) });
    } else if (bounds) {
      const { x, y, width, height } = bounds;
      out.shapes.push({ elementId, x, y, width, height, ...(isExpanded === undefined ? {} : { expanded: isExpanded }) });
    }
  }
  return out;
}

/** Fresh DI for a single process. Throws when the file is beyond
 *  auto-layout. */
export async function layout(xml: string): Promise<string> {
  return withStaging(async (modeler) => {
    const moddle = modeler.get<Moddle>("moddle");
    const { rootElement } = await moddle.fromXML(xml);
    const process = layoutTarget(rootElement);
    const subs = subProcesses(process);
    [process, ...subs].forEach(linkFlows);
    if (subs.length > 0) expandAll(moddle, rootElement, process, subs);
    const { xml: linked } = await moddle.toXML(rootElement);
    return layoutProcess(linked);
  });
}
