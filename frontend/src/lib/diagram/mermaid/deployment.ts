import type { GraphDoc } from "../model";
import { NOTE_LINK, umlFromMermaid, umlToMermaid, type UmlSyntax } from "./uml";

/** UML deployment diagrams: anything that hosts others is a subgraph. */
const SYNTAX: UmlSyntax = {
  kind: "deployment",
  shapes: {
    node: "subgraph",
    device: "subgraph",
    environment: "subgraph",
    artifact: "process",
    component: "process",
    database: "database",
    interface: "process",
    note: "process",
  },
  rels: {
    path: { flow: "open" },
    deploy: { flow: "dotted", tag: "«deploy»" },
    use: { flow: "dotted", tag: "«use»" },
    anchor: NOTE_LINK,
  },
};

export const deploymentToMermaid = (doc: GraphDoc): string => umlToMermaid(SYNTAX, doc);
export const deploymentFromMermaid = (src: string): GraphDoc | null => umlFromMermaid(SYNTAX, src);
