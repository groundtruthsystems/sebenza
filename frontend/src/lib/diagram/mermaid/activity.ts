import type { GraphDoc } from "../model";
import { NOTE_LINK, umlFromMermaid, umlToMermaid, type UmlSyntax } from "./uml";

/** UML activity diagrams: swimlanes are subgraphs, guards are edge labels. */
const SYNTAX: UmlSyntax = {
  kind: "activity",
  shapes: {
    swimlane: "subgraph",
    action: "rounded",
    object: "process",
    send: "process",
    receive: "process",
    initial: "circle",
    final: "circle",
    "flow-final": "circle",
    decision: "decision",
    merge: "decision",
    fork: "process",
    join: "process",
    note: "process",
  },
  rels: {
    control: { flow: "arrow" },
    object: { flow: "dotted", tag: "«object»" },
    anchor: NOTE_LINK,
  },
};

export const activityToMermaid = (doc: GraphDoc): string => umlToMermaid(SYNTAX, doc);
export const activityFromMermaid = (src: string): GraphDoc | null => umlFromMermaid(SYNTAX, src);
