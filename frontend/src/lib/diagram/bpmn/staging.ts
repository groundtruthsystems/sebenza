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

interface Moddle {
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

/** auto-layout follows `incoming`/`outgoing`, which many hand-written files
 *  leave out; derive them from each sequence flow's `sourceRef`/`targetRef`. */
function linkFlows(process: ModdleElement): void {
  for (const flow of process.flowElements ?? []) {
    if (flow.$type !== "bpmn:SequenceFlow" || !flow.sourceRef || !flow.targetRef) continue;
    flow.sourceRef.outgoing = addOnce(flow.sourceRef.outgoing, flow);
    flow.targetRef.incoming = addOnce(flow.targetRef.incoming, flow);
  }
}

/** Fresh DI for a single process. Throws when the file is beyond
 *  auto-layout. */
export async function layout(xml: string): Promise<string> {
  return withStaging(async (modeler) => {
    const moddle = modeler.get<Moddle>("moddle");
    const { rootElement } = await moddle.fromXML(xml);
    linkFlows(layoutTarget(rootElement));
    const { xml: linked } = await moddle.toXML(rootElement);
    return layoutProcess(linked);
  });
}
