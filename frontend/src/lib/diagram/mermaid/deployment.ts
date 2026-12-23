import type { GraphDoc, GraphEdge, GraphNode } from "../model";
import { flowchartFromMermaid, flowchartToMermaid } from "./flowchart";

/**
 * UML deployment diagrams. Mermaid has no type for these either, so like use
 * cases they are a flowchart under a `%% sebenza:kind deployment` comment.
 * Every element's label starts with its UML type, `«device» App server`:
 * that is what an agent reads, and the only record of the type, so anything
 * without a type we know stays source rather than being guessed at.
 */

export const DEPLOYMENT_MARKER = "deployment";

/** The flowchart shape each UML type is written as. */
const FLOW_SHAPE: Record<string, string> = {
  node: "subgraph",
  device: "subgraph",
  environment: "subgraph",
  artifact: "process",
  component: "process",
  interface: "process",
  note: "process",
  database: "database",
};

/** Links whose label is fixed; a communication path carries its protocol. */
const STEREOTYPE: Record<string, string> = { deploy: "«deploy»", use: "«use»" };

const TYPED = /^«([a-z]+)»(?: (.*))?$/;

/**
 * User text is written with Mermaid's entity codes for the characters that
 * mean something here: guillemets mark types, `%%{` opens a directive and `#`
 * starts an entity. (`"` is encoded by the flowchart serializer.)
 */
const ENTITY: Record<string, string> = { "#": "#35;", "%": "#37;", "«": "#171;", "»": "#187;" };
const CHAR = Object.fromEntries(Object.entries(ENTITY).map(([char, code]) => [code, char]));

const encode = (text: string) => text.replace(/[#%«»]/g, (c) => ENTITY[c]);
const decode = (text: string) => text.replace(/#(?:35|37|171|187);/g, (code) => CHAR[code]);

export function deploymentToMermaid(doc: GraphDoc): string {
  const nodes: GraphNode[] = doc.nodes.map((n) => ({
    ...n,
    shape: FLOW_SHAPE[n.shape],
    label: `«${n.shape}» ${encode(n.label)}`,
  }));
  const edges: GraphEdge[] = doc.edges.map((e) => {
    if (e.rel in STEREOTYPE) return { ...e, rel: "dotted", label: STEREOTYPE[e.rel] };
    if (e.rel === "anchor") return { ...e, rel: "dottedOpen", label: "" };
    return { ...e, rel: "open", label: encode(e.label) };
  });
  return flowchartToMermaid({ ...doc, nodes, edges }, DEPLOYMENT_MARKER);
}

export function deploymentFromMermaid(src: string): GraphDoc | null {
  const parsed = flowchartFromMermaid(src);
  if (!parsed || parsed.meta.kind !== DEPLOYMENT_MARKER) return null;
  const { direction } = parsed.doc;
  if (direction !== "TB" && direction !== "LR") return null;
  const nodes: GraphNode[] = [];
  for (const n of parsed.doc.nodes) {
    const typed = TYPED.exec(n.label);
    if (!typed || FLOW_SHAPE[typed[1]] !== n.shape) return null;
    nodes.push({ ...n, shape: typed[1], label: decode(typed[2] ?? "") });
  }
  const edges: GraphEdge[] = [];
  for (const e of parsed.doc.edges) {
    const rel = relOf(e);
    if (!rel) return null;
    edges.push({ ...e, rel, label: rel === "path" ? decode(e.label) : "" });
  }
  return { kind: "deployment", direction, nodes, edges };
}

function relOf(e: GraphEdge): string | undefined {
  if (e.rel === "open") return "path";
  if (e.rel === "dottedOpen" && !e.label) return "anchor";
  if (e.rel === "dotted") return Object.keys(STEREOTYPE).find((rel) => STEREOTYPE[rel] === e.label);
  return undefined;
}
