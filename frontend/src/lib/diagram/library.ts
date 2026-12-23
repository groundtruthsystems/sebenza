import type { DiagramLibrary, LibraryComponent, LibraryInput } from "../api";
import { KIND_SPECS, type GraphKind, type GraphNode } from "./model";
import { propertyLines, splitProperty, type UmlKind } from "./uml";

/** Rules that tie a diagram's elements to the shared component library. */

/** What each library type is placed as; a type left out is not offered. */
const PLACED_AS: Record<UmlKind, Map<string, string>> = {
  activity: new Map([
    ["swimlane", "swimlane"],
    ["node", "swimlane"],
    ["device", "swimlane"],
    ["environment", "swimlane"],
    ["action", "action"],
    ["object", "object"],
    ["send", "send"],
    ["receive", "receive"],
  ]),
  deployment: new Map([
    ["swimlane", "node"],
    ["node", "node"],
    ["device", "device"],
    ["environment", "environment"],
    ["artifact", "artifact"],
    ["component", "component"],
    ["database", "database"],
    ["interface", "interface"],
  ]),
};
const KINDS = Object.keys(PLACED_AS) as UmlKind[];

export function placedShape(kind: UmlKind, umlType: string): string | null {
  return PLACED_AS[kind].get(umlType) ?? null;
}

export function isSavable(shape: string): boolean {
  return KINDS.some((k) => PLACED_AS[k].has(shape));
}

export function typeLabel(umlType: string): string {
  const shapes = KINDS.flatMap((k) => KIND_SPECS[k as GraphKind].shapes);
  return shapes.find((s) => s.value === umlType)?.label ?? umlType;
}

/** `current` also covers a change the operator chose not to take. */
export type ComponentStatus = "current" | "update" | "unlinked" | "unavailable";

const sameId = (a: string, b: string) => a.toUpperCase() === b.toUpperCase();

export function linkedEntry(node: GraphNode, library: DiagramLibrary | null): LibraryComponent | undefined {
  const { component } = node;
  return component && library?.entries.find((e) => sameId(e.id, component.id));
}

/** How a placed copy stands to its component; null without a link or a list to compare with. */
export function componentStatus(node: GraphNode, library: DiagramLibrary | null): ComponentStatus | null {
  const { component } = node;
  if (!component || !library) return null;
  const entry = linkedEntry(node, library);
  if (entry) return entry.valuesRevision === component.valuesRevision ? "current" : "update";
  return library.unreadable.some((u) => sameId(u.id, component.id)) ? "unavailable" : "unlinked";
}

/** What a copy takes from its component. Never its shape, place or links. */
export function copiedValues(entry: LibraryComponent): Partial<Omit<GraphNode, "id">> {
  const properties = propertyLines(entry.properties);
  return {
    label: entry.name,
    stereotype: entry.stereotype || undefined,
    properties: properties.length ? properties : undefined,
    component: { id: entry.id, valuesRevision: entry.valuesRevision },
  };
}

/** One value a copy would lose; null where one side does not have it. */
export interface ReplacedValue {
  field: string;
  from: string | null;
  to: string | null;
}

const pairsOf = (lines: string[]) => new Map(lines.map((l) => splitProperty(l) ?? [l, ""]));

/** Every value taking the component's would change, local edits included. */
export function replacedValues(node: GraphNode, entry: LibraryComponent): ReplacedValue[] {
  const mine = pairsOf(node.properties ?? []);
  const theirs = new Map(Object.entries(entry.properties));
  const keys = new Set([...mine.keys(), ...theirs.keys()]);
  const all: ReplacedValue[] = [
    { field: "Name", from: node.label, to: entry.name },
    { field: "Stereotype", from: node.stereotype ?? "", to: entry.stereotype },
    ...[...keys].map((field) => ({ field, from: mine.get(field) ?? null, to: theirs.get(field) ?? null })),
  ];
  return all.filter((v) => v.from !== v.to);
}

/** Entries where every typed word is in the name, a tag or the type. */
export function searchLibrary(entries: LibraryComponent[], query: string): LibraryComponent[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return entries.filter((e) => {
    const text = [e.name, typeLabel(e.umlType), e.umlType, ...e.tags].join("\n").toLowerCase();
    return words.every((w) => text.includes(w));
  });
}

const nameKey = (name: string) => name.trim().replace(/\s+/g, " ").toLowerCase();

/** An entry of another type with this name: allowed, but worth saying. */
export function sameNameElsewhere(entries: LibraryComponent[], umlType: string, name: string): LibraryComponent | undefined {
  return entries.find((e) => e.umlType !== umlType && nameKey(e.name) === nameKey(name));
}

/** The form's text for one component. */
export interface ComponentDraft {
  name: string;
  stereotype: string;
  description: string;
  /** Comma-separated. */
  tags: string;
  properties: string[];
}

export function draftOfNode(node: GraphNode): ComponentDraft {
  return { name: node.label, stereotype: node.stereotype ?? "", description: "", tags: "", properties: node.properties ?? [] };
}

export function draftOfEntry(entry: LibraryComponent): ComponentDraft {
  const { name, stereotype, description, tags, properties } = entry;
  return { name, stereotype, description, tags: tags.join(", "), properties: propertyLines(properties) };
}

export function inputOf(umlType: string, draft: ComponentDraft): LibraryInput {
  return {
    umlType,
    name: draft.name.trim(),
    stereotype: draft.stereotype.trim(),
    description: draft.description.trim(),
    tags: draft.tags.split(",").map((t) => t.trim()).filter(Boolean),
    properties: Object.fromEntries(pairsOf(draft.properties)),
  };
}
