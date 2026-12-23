import type { AnyDoc, DiagramKind } from "../model";
import { activityFromMermaid, activityToMermaid } from "./activity";
import { classFromMermaid, classToMermaid } from "./classDiagram";
import { deploymentFromMermaid, deploymentToMermaid } from "./deployment";
import { erFromMermaid, erToMermaid } from "./er";
import { flowchartToMermaid, plainFlowchartFromMermaid } from "./flowchart";
import { sequenceFromMermaid, sequenceToMermaid } from "./sequence";
import { stateFromMermaid, stateToMermaid } from "./state";
import { USECASE_MARKER, usecaseFromMermaid, usecaseToMermaid } from "./usecase";

/** What kind of diagram a source declares, from its first statement. */
export function detectKind(src: string): DiagramKind | null {
  const lines = src.split("\n").map((l) => l.trim());
  const head = lines.find((l) => l !== "" && !l.startsWith("%%")) ?? "";
  const word = head.split(/\s+/)[0];
  switch (word) {
    case "classDiagram":
      return "class";
    case "flowchart":
    case "graph":
      return markedKind(lines);
    case "stateDiagram":
    case "stateDiagram-v2":
      return "state";
    case "erDiagram":
      return "er";
    case "sequenceDiagram":
      return "sequence";
    default:
      return null;
  }
}

/** A flowchart's kind marker; one we do not know is another editor's kind, not a flowchart. */
function markedKind(lines: string[]): DiagramKind | null {
  const marker = lines.map((l) => /^%%\s*sebenza:kind\s+(\S+)$/.exec(l)?.[1]).find(Boolean);
  if (marker === USECASE_MARKER || marker === "activity" || marker === "deployment") return marker;
  return marker ? null : "flowchart";
}

export interface Parsed {
  kind: DiagramKind | null;
  /** Null when the source uses something the canvas cannot represent. */
  doc: AnyDoc | null;
}

export function parseDiagram(src: string): Parsed {
  const kind = detectKind(src);
  switch (kind) {
    case "class":
      return { kind, doc: classFromMermaid(src) };
    case "flowchart":
      return { kind, doc: plainFlowchartFromMermaid(src) };
    case "activity":
      return { kind, doc: activityFromMermaid(src) };
    case "deployment":
      return { kind, doc: deploymentFromMermaid(src) };
    case "usecase":
      return { kind, doc: usecaseFromMermaid(src) };
    case "state":
      return { kind, doc: stateFromMermaid(src) };
    case "er":
      return { kind, doc: erFromMermaid(src) };
    case "sequence":
      return { kind, doc: sequenceFromMermaid(src) };
    default:
      return { kind: null, doc: null };
  }
}

export function serializeDiagram(doc: AnyDoc): string {
  switch (doc.kind) {
    case "class":
      return classToMermaid(doc);
    case "flowchart":
      return flowchartToMermaid(doc);
    case "activity":
      return activityToMermaid(doc);
    case "deployment":
      return deploymentToMermaid(doc);
    case "usecase":
      return usecaseToMermaid(doc);
    case "state":
      return stateToMermaid(doc);
    case "er":
      return erToMermaid(doc);
    case "sequence":
      return sequenceToMermaid(doc);
  }
}
