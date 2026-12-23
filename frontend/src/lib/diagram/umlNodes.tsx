import type { ReactNode } from "react";
import type { Direction, GraphNode } from "./model";
import { frame, InlineLabel, Outline } from "./nodes";
import { UML_BARE } from "./uml";

/** How the UML kinds' elements are drawn. */

const KEYWORD: Record<string, string> = {
  device: "device",
  environment: "execution environment",
  artifact: "artifact",
  component: "component",
  interface: "interface",
};

/** The `«...»` line above a name: UML's own word for the type, then the stereotype. */
function Keyword({ node }: { node: GraphNode }) {
  const words = [KEYWORD[node.shape], node.stereotype?.trim()].filter(Boolean);
  return words.length ? <div className="text-[10px] font-normal text-muted whitespace-nowrap">«{words.join(", ")}»</div> : null;
}

function Named({ node }: { node: GraphNode }) {
  return (
    <div className="max-w-[230px] break-words">
      <Keyword node={node} />
      <InlineLabel id={node.id} value={node.label} />
    </div>
  );
}

const ring = (selected: boolean) => (selected ? "ring-2 ring-accent" : "");

function Bar({ node, selected, direction }: { node: GraphNode; selected: boolean; direction: Direction }) {
  // A bar lies across the flow.
  const size = direction === "TB" ? "w-[120px] h-2" : "w-2 h-[120px]";
  return <div className={`${size} rounded-sm bg-primary ${ring(selected)}`} title={node.shape === "fork" ? "Fork" : "Join"} />;
}

function Circle({ node, selected }: { node: GraphNode; selected: boolean }) {
  if (node.shape === "initial") return <div className={`w-7 h-7 rounded-full bg-primary ${ring(selected)}`} title="Initial" />;
  const final = node.shape === "final";
  return (
    <div
      className={`w-7 h-7 rounded-full border-2 border-primary flex items-center justify-center ${ring(selected)}`}
      title={final ? "Activity final" : "Flow final"}
    >
      {final ? (
        <div className="w-4 h-4 rounded-full bg-primary" />
      ) : (
        <svg viewBox="0 0 20 20" className="w-full h-full" aria-hidden>
          <path d="M4 4 L16 16 M16 4 L4 16" stroke="currentColor" strokeWidth="2" />
        </svg>
      )}
    </div>
  );
}

function Diamond({ selected }: { selected: boolean }) {
  return (
    <svg viewBox="0 0 40 40" className={`w-10 h-10 diagram-outline ${selected ? "diagram-outline-selected" : ""}`}>
      <title>Merge</title>
      <polygon points="20,1 39,20 20,39 1,20" />
    </svg>
  );
}

/** A symbol keeps its own size for its edges; a name it was given hangs below. */
function Glyph({ node, children }: { node: GraphNode; children: ReactNode }) {
  return (
    <div className="relative">
      {children}
      {node.label && <div className="absolute top-full left-1/2 -translate-x-1/2 mt-1 text-[11px] whitespace-nowrap">{node.label}</div>}
    </div>
  );
}

function ComponentIcon() {
  return (
    <svg viewBox="0 0 16 16" className="absolute top-1 right-1 w-3.5 h-3.5 diagram-outline" aria-hidden>
      <rect x="4" y="1" width="11" height="14" />
      <rect x="1" y="4" width="6" height="3" />
      <rect x="1" y="9" width="6" height="3" />
    </svg>
  );
}

function ArtifactIcon() {
  return (
    <svg viewBox="0 0 16 16" className="absolute top-1 right-1 w-3.5 h-3.5 diagram-outline" aria-hidden>
      <path d="M3 1 H10 L13 4 V15 H3 Z M10 1 V4 H13" />
    </svg>
  );
}

const ICONS: Record<string, ReactNode> = { component: <ComponentIcon />, artifact: <ArtifactIcon /> };

export function UmlShape({ node, selected, direction }: { node: GraphNode; selected: boolean; direction: Direction }) {
  if (UML_BARE.has(node.shape)) {
    const bar = node.shape === "fork" || node.shape === "join";
    return (
      <Glyph node={node}>
        {bar ? <Bar node={node} selected={selected} direction={direction} /> : <Circle node={node} selected={selected} />}
      </Glyph>
    );
  }
  if (node.shape === "merge" && !node.label) return <Diamond selected={selected} />;
  if (["decision", "merge", "send", "receive", "database", "note"].includes(node.shape)) {
    return (
      <Outline shape={node.shape === "merge" ? "decision" : node.shape} selected={selected}>
        <Named node={node} />
      </Outline>
    );
  }
  if (node.shape === "interface") {
    return (
      <div className="flex flex-col items-center gap-1 text-xs text-center">
        <div className={`w-6 h-6 rounded-full border-2 border-[var(--diagram-stroke)] bg-sidebar ${ring(selected)}`} />
        <Named node={node} />
      </div>
    );
  }
  return (
    <div
      className={`${frame(selected)} ${node.shape === "action" ? "!rounded-2xl" : ""} relative px-6 py-2.5 min-w-[120px] min-h-[44px] text-xs flex items-center justify-center text-center`}
    >
      {ICONS[node.shape]}
      <Named node={node} />
    </div>
  );
}

export function UmlContainer({ node, selected, direction }: { node: GraphNode; selected: boolean; direction: Direction }) {
  const picked = selected ? "diagram-node-selected" : "";
  if (node.shape !== "swimlane") {
    return (
      <div className={`w-full h-full diagram-cube ${picked}`}>
        <div className="px-3 py-1.5 text-xs text-center font-semibold">
          <Keyword node={node} />
          <InlineLabel id={node.id} value={node.label} />
        </div>
      </div>
    );
  }
  // Turned half round so it reads upwards; that puts its left border on the right.
  const title =
    direction === "TB"
      ? "w-full px-3 py-1.5 border-b"
      : "h-full w-9 py-3 border-l [writing-mode:vertical-rl] rotate-180 flex items-center justify-center gap-1";
  return (
    <div className={`w-full h-full diagram-lane ${picked}`}>
      <div className={`${title} border-[var(--diagram-line)] text-xs text-center font-semibold`}>
        <Keyword node={node} />
        <InlineLabel id={node.id} value={node.label} />
      </div>
    </div>
  );
}
