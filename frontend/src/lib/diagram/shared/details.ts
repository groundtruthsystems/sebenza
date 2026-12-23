// What a shared diagram has besides its drawing, as the forms edit it.
import type { SharedDiagram, SharedDiagramSummary } from "../../api";

export const MAX_TITLE = 120;
export const MAX_DESCRIPTION = 1000;

export interface Details {
  description: string;
  /** Separated by commas. */
  tags: string;
}

export const NO_DETAILS: Details = { description: "", tags: "" };

export function detailsOf(diagram: SharedDiagramSummary | undefined): Details {
  return diagram ? { description: diagram.description, tags: diagram.tags.join(", ") } : NO_DETAILS;
}

export function sameDetails(a: Details, b: Details): boolean {
  return a.description === b.description && a.tags === b.tags;
}

/** The tags to save. Left alone, they stay as stored, since one saved from the
 *  CLI may itself have a comma. */
export function tagsOf(details: Details, stored?: SharedDiagramSummary): string[] {
  if (stored && details.tags === detailsOf(stored).tags) return stored.tags;
  return details.tags
    .split(",")
    .map((t) => t.trim())
    .filter(Boolean);
}

const COPY = " (copy)";

/** A duplicate's title, cut so that it fits. The daemon counts characters,
 *  not UTF-16 units. */
export function copyTitle(title: string): string {
  const kept = [...title].slice(0, MAX_TITLE - COPY.length).join("");
  return `${kept.trimEnd()}${COPY}`;
}

export type TypeFilter = "all" | SharedDiagram["type"];

export const TYPE_LABELS: Record<SharedDiagram["type"], string> = { uml: "UML", diagram: "BPMN" };

/** The diagrams of `type` that hold every word of `search`, by title. */
export function matching(entries: SharedDiagramSummary[], search: string, type: TypeFilter): SharedDiagramSummary[] {
  const words = search.toLowerCase().split(/\s+/).filter(Boolean);
  const holds = (d: SharedDiagramSummary) => {
    const text = [d.title, d.description, ...d.tags].join("\n").toLowerCase();
    return words.every((w) => text.includes(w));
  };
  return entries
    .filter((d) => (type === "all" || d.type === type) && holds(d))
    .sort((a, b) => a.title.localeCompare(b.title) || a.id.localeCompare(b.id));
}
