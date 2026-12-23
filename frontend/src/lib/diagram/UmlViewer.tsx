import { useMemo } from "react";
import { ReactFlowProvider } from "@xyflow/react";
import { FULLSCREEN_CLASS, FullscreenToggle, useCanvasFullscreen } from "./bpmn/canvasFullscreen";
import GraphCanvas from "./GraphCanvas";
import { placeMissing } from "./layout";
import { parseDiagram } from "./mermaid";
import MermaidPreview from "./MermaidPreview";
import type { GraphDoc } from "./model";

export interface UmlViewerProps {
  /** A `uml` note's body. */
  source: string;
  /** The note's title, naming the figure. */
  label: string;
  /** Offer a control that shows the diagram full screen. */
  expandable?: boolean;
  /** Mark components whose library entry changed; not on a closed solution. */
  library?: boolean;
}

/** The diagram as the canvas draws it, or null when only Mermaid can. */
function drawable(source: string): GraphDoc | null {
  const { doc } = parseDiagram(source);
  return doc && doc.kind !== "sequence" ? placeMissing(doc) : null;
}

/** A saved UML note, drawn read-only. Loaded only through LazyUmlViewer. */
export default function UmlViewer({ source, label, expandable = false, library = false }: UmlViewerProps) {
  const doc = useMemo(() => drawable(source), [source]);
  const screen = useCanvasFullscreen(() => {});
  const height = screen.full ? "flex-1 min-h-0" : "h-[360px]";
  return (
    <figure
      aria-label={`Diagram: ${label}`}
      data-fullscreen={screen.full}
      className={`m-0 flex flex-col gap-1 ${screen.full ? FULLSCREEN_CLASS : ""}`}
    >
      {expandable && (
        <div className="flex items-center justify-end gap-2 text-xs">
          {screen.full && <span className="flex-1 font-semibold">{label}</span>}
          <FullscreenToggle full={screen.full} ontoggle={screen.toggle} />
        </div>
      )}
      {doc ? (
        <div className={`flex rounded-md border border-edge overflow-hidden text-primary ${height}`}>
          {/* Remounted on each switch or new text, so the diagram is fitted again. */}
          <ReactFlowProvider key={`${screen.full}:${source}`}>
            <GraphCanvas doc={doc} library={library} />
          </ReactFlowProvider>
        </div>
      ) : (
        <MermaidPreview source={source} className={screen.full ? height : "max-h-[480px]"} />
      )}
    </figure>
  );
}
