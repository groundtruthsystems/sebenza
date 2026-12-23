import { canContain, type GraphDoc, type GraphEdge, type GraphNode } from "../model";
import { edgeProblem, nodeProblem, readElement, type UmlKind } from "../uml";
import { flowchartFromMermaid, flowchartToMermaid } from "./flowchart";
import { oneLine, type Meta } from "./text";

/**
 * What the UML kinds share. Mermaid has no such diagrams, so they are written
 * as flowcharts that stay legible as text: every element but a decision is
 * labelled `«type» name` or `«type, stereotype» name`, and typed links are
 * labelled dotted arrows. What a flowchart cannot say (properties, component
 * links) goes in `%% sebenza:element` comments.
 */

const FORMAT = "1";

export interface UmlRel {
  /** The flowchart edge it is written as. */
  flow: string;
  /** The `«tag»` that starts its label, when it has one. */
  tag?: string;
  /** False when the link never carries text. */
  labelled?: boolean;
}

export interface UmlSyntax {
  kind: UmlKind;
  /** Each element's flowchart shape. */
  shapes: Record<string, string>;
  rels: Record<string, UmlRel>;
}

export const NOTE_LINK: UmlRel = { flow: "dottedOpen", labelled: false };

const ENTITY: Record<string, string> = { "#": "#35;", "%": "#37;", '"': "#quot;", "«": "#171;", "»": "#187;" };
const CHAR = Object.fromEntries(Object.entries(ENTITY).map(([c, e]) => [e, c]));

/** User text as entity codes, so it can form neither a type word nor a directive. */
function encode(text: string): string {
  return oneLine(text).replace(/[#%"«»]/g, (c) => ENTITY[c]);
}

function decode(text: string): string {
  return text.replace(/#(?:35|37|quot|171|187);/g, (e) => CHAR[e]);
}

/** Mermaid refuses an empty diamond, so an unnamed decision is written as a space. */
const UNNAMED = "#32;";

function typedLabel(n: GraphNode): string {
  if (n.shape === "decision") return encode(n.label) || UNNAMED;
  const stereotype = n.stereotype?.trim() ? `, ${encode(n.stereotype)}` : "";
  return `«${n.shape}${stereotype}» ${encode(n.label)}`.trim();
}

/** Split `«type, stereotype» name`; null when it does not start that way. */
function readTypedLabel(label: string): { shape: string; stereotype?: string; label: string } | null {
  const m = /^«([^«»]*)»(?: (.*))?$/.exec(label);
  if (!m) return null;
  const [shape, ...rest] = m[1].split(",").map((p) => p.trim());
  if (rest.length > 1 || rest[0] === "") return null;
  const out = { shape, label: decode(m[2] ?? "") };
  return rest.length ? { ...out, stereotype: decode(rest[0]) } : out;
}

/** `%` is escaped inside the JSON so a value can never spell `%%{`. */
function elementLine(n: GraphNode): string | null {
  const value: Pick<GraphNode, "properties" | "component"> = {};
  if (n.properties?.length) value.properties = n.properties;
  if (n.component) value.component = { id: n.component.id, valuesRevision: n.component.valuesRevision };
  if (Object.keys(value).length === 0) return null;
  return `element ${n.id} ${JSON.stringify(value).replace(/%/g, "\\u0025")}`;
}

export function umlToMermaid(syntax: UmlSyntax, doc: GraphDoc): string {
  const nodes = doc.nodes.map((n) => ({ ...n, shape: syntax.shapes[n.shape], label: typedLabel(n) }));
  const edges = doc.edges.map((e) => {
    const { flow, tag, labelled } = syntax.rels[e.rel];
    const text = labelled === false ? "" : encode(e.label);
    return { ...e, rel: flow, label: [tag, text].filter(Boolean).join(" ") };
  });
  const elements = doc.nodes.map(elementLine).filter((l) => l !== null);
  return flowchartToMermaid({ ...doc, nodes, edges }, [`kind ${syntax.kind}`, `format ${FORMAT}`], elements);
}

/** Parse a UML diagram, or null if it holds anything the canvas would lose. */
export function umlFromMermaid(syntax: UmlSyntax, src: string): GraphDoc | null {
  const parsed = flowchartFromMermaid(src);
  if (!parsed || !isReadable(syntax, parsed.meta)) return null;
  const { direction } = parsed.doc;
  if (direction !== "TB" && direction !== "LR") return null;
  const details = readDetails(parsed.meta);
  const nodes = parsed.doc.nodes.map((n) => readNode(syntax, n, details));
  const edges = parsed.doc.edges.map((e) => readEdge(syntax, e));
  if (!details || !allRead(nodes) || !allRead(edges)) return null;
  const doc: GraphDoc = { kind: syntax.kind, direction, nodes, edges };
  return isContained(doc) ? doc : null;
}

function isReadable(syntax: UmlSyntax, meta: Meta): boolean {
  return meta.kind === syntax.kind && (meta.format ?? FORMAT) === FORMAT && !meta.layoutDamaged;
}

function allRead<T>(items: (T | null)[]): items is T[] {
  return items.every((i) => i !== null);
}

type Details = Map<string, Pick<GraphNode, "properties" | "component">>;

function readDetails(meta: Meta): Details | null {
  const out: Details = new Map();
  for (const [id, json] of meta.elements ?? []) {
    const value = readElement(json);
    if (!value) return null;
    out.set(id, value);
  }
  return out;
}

function readNode(syntax: UmlSyntax, n: GraphNode, details: Details | null): GraphNode | null {
  const untyped = n.shape === "decision" && !n.label.startsWith("«");
  const typed = untyped ? { shape: "decision", label: n.label === UNNAMED ? "" : decode(n.label) } : readTypedLabel(n.label);
  if (!typed || !Object.hasOwn(syntax.shapes, typed.shape) || syntax.shapes[typed.shape] !== n.shape) return null;
  if (typed.shape === "decision" && !untyped) return null;
  const node: GraphNode = { ...n, ...typed, ...details?.get(n.id) };
  return nodeProblem(node) ? null : node;
}

function readEdge(syntax: UmlSyntax, e: GraphEdge): GraphEdge | null {
  for (const [rel, { flow, tag, labelled }] of Object.entries(syntax.rels)) {
    if (flow !== e.rel) continue;
    if (labelled === false) return e.label ? null : { ...e, rel };
    if (tag && e.label !== tag && !e.label.startsWith(`${tag} `)) continue;
    const edge = { ...e, rel, label: decode(tag ? e.label.slice(tag.length + 1) : e.label) };
    return edgeProblem(edge) ? null : edge;
  }
  return null;
}

function isContained(doc: GraphDoc): boolean {
  const shapes = new Map(doc.nodes.map((n) => [n.id, n.shape]));
  return doc.nodes.every((n) => !n.parent || canContain(doc.kind, shapes.get(n.parent) ?? "", n.shape));
}
