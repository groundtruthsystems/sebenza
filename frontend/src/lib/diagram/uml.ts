import type { GraphDoc, GraphEdge, GraphKind, GraphNode } from "./model";

/**
 * Rules shared by the UML kinds. The daemon applies the same element limits to
 * the component library, so a value accepted here can always be saved there.
 */

export type UmlKind = "activity" | "deployment";

export function isUml(kind: GraphKind): kind is UmlKind {
  return kind === "activity" || kind === "deployment";
}

export const UML_LIMITS = {
  label: 120,
  /** Notes, guards and protocols. */
  text: 500,
  stereotype: 40,
  properties: 20,
  propertyKey: 40,
  propertyValue: 200,
};

/** Drawn as fixed symbols: no stereotype, properties or type change. */
export const UML_GLYPHS = new Set(["initial", "final", "flow-final", "merge", "fork", "join"]);

/** Shapes whose name is not asked for; one that has a name still shows it. */
export const UML_BARE = new Set(["initial", "final", "flow-final", "fork", "join"]);

export function hasUmlDetails(shape: string): boolean {
  return !UML_GLYPHS.has(shape) && shape !== "decision" && shape !== "note";
}

/** Names that would reach an object's prototype if ever used as a key. */
const FORBIDDEN_KEYS = new Set(["__proto__", "constructor", "prototype"]);
const LINE_BREAKERS = /[\u0000-\u001f\u007f\u2028\u2029]/;

function lineProblem(what: string, text: string, max: number): string | null {
  if (LINE_BREAKERS.test(text)) return `${what} must be a single line.`;
  // Characters, as the daemon counts them, not UTF-16 units.
  if ([...text].length > max) return `${what} can have at most ${max} characters.`;
  return null;
}

/** `key: value` as its two parts, or null when it is not one. */
export function splitProperty(line: string): [key: string, value: string] | null {
  const at = line.indexOf(":");
  if (at < 1 || line[at + 1] !== " ") return null;
  return [line.slice(0, at), line.slice(at + 2)];
}

export function propertyLines(properties: Record<string, string>): string[] {
  return Object.entries(properties).map(([k, v]) => `${k}: ${v}`);
}

function propertyProblem(line: string): string | null {
  const parts = splitProperty(line);
  if (!parts || !parts[0].trim()) return "Write each property as “name: value”.";
  if (FORBIDDEN_KEYS.has(parts[0].trim())) return `“${parts[0].trim()}” cannot be a property name.`;
  return (
    lineProblem("A property name", parts[0], UML_LIMITS.propertyKey) ??
    lineProblem("A property value", parts[1], UML_LIMITS.propertyValue)
  );
}

export function propertiesProblem(lines: string[]): string | null {
  if (lines.length > UML_LIMITS.properties) return `At most ${UML_LIMITS.properties} properties are allowed.`;
  for (const line of lines) {
    const problem = propertyProblem(line);
    if (problem) return problem;
  }
  const keys = lines.map((l) => splitProperty(l)![0]);
  return new Set(keys).size < keys.length ? "Each property name can be used once." : null;
}

export function stereotypeProblem(text: string): string | null {
  if (/[«»,]/.test(text)) return "A stereotype cannot contain «, » or a comma.";
  return lineProblem("A stereotype", text, UML_LIMITS.stereotype);
}

/** Why a UML element's values cannot be kept, or null when they can. */
export function nodeProblem(n: GraphNode): string | null {
  const label = n.shape === "note" ? lineProblem("A note", n.label, UML_LIMITS.text) : lineProblem("A name", n.label, UML_LIMITS.label);
  return label ?? stereotypeProblem(n.stereotype ?? "") ?? propertiesProblem(n.properties ?? []);
}

export function edgeProblem(e: GraphEdge): string | null {
  return lineProblem("A label", e.label, UML_LIMITS.text);
}

/** The first problem anywhere in a diagram; other kinds have no such limits. */
export function diagramProblem(doc: GraphDoc): string | null {
  if (!isUml(doc.kind)) return null;
  for (const n of doc.nodes) {
    const problem = nodeProblem(n);
    if (problem) return problem;
  }
  for (const e of doc.edges) {
    const problem = edgeProblem(e);
    if (problem) return problem;
  }
  return null;
}

const ULID = /^[0-9A-HJKMNP-TV-Z]{26}$/i;
const SHA1 = /^[0-9a-f]{40}$/;

/**
 * The value of an `element` line, or null if any part of it is not understood.
 * The text is a note anyone may have edited, so nothing unknown is let through.
 */
export function readElement(json: string): Pick<GraphNode, "properties" | "component"> | null {
  let raw: unknown;
  try {
    raw = JSON.parse(json);
  } catch {
    return null;
  }
  const fields = onlyFields(raw, ["properties", "component"]);
  if (!fields) return null;
  const out: Pick<GraphNode, "properties" | "component"> = {};
  if (fields.properties !== undefined) {
    const list = fields.properties;
    if (!Array.isArray(list) || !list.every((p) => typeof p === "string") || propertiesProblem(list)) return null;
    out.properties = list;
  }
  if (fields.component !== undefined) {
    const link = onlyFields(fields.component, ["id", "valuesRevision"]);
    if (!link || typeof link.id !== "string" || typeof link.valuesRevision !== "string") return null;
    if (!ULID.test(link.id) || !SHA1.test(link.valuesRevision)) return null;
    out.component = { id: link.id, valuesRevision: link.valuesRevision };
  }
  return out;
}

function onlyFields(raw: unknown, allowed: string[]): Record<string, unknown> | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  return Object.keys(raw).every((k) => allowed.includes(k)) ? (raw as Record<string, unknown>) : null;
}
