import LazyBpmnViewer from "../bpmn/LazyBpmnViewer";
import { FULLSCREEN_CLASS, FullscreenToggle, useCanvasFullscreen } from "../bpmn/canvasFullscreen";
import MermaidPreview from "../MermaidPreview";
import type { SharedDiagram } from "../../api";

export interface SharedPreviewProps {
  diagram: Pick<SharedDiagram, "type" | "title" | "body">;
  /** Offer a control that shows it full screen. */
  expandable?: boolean;
  /** Told whether `body` could be drawn. */
  ondrawn?: (body: string, isDrawn: boolean) => void;
}

/** A diagram drawn read-only. Only the viewers that load nothing from another
 *  site draw stored text (T-063). */
export default function SharedPreview(props: SharedPreviewProps) {
  const { diagram, expandable = false, ondrawn } = props;
  if (diagram.type === "diagram") {
    return <LazyBpmnViewer xml={diagram.body} label={diagram.title} expandable={expandable} ondrawn={ondrawn} />;
  }
  return <UmlPreview {...props} />;
}

function UmlPreview({ diagram, expandable = false, ondrawn }: SharedPreviewProps) {
  const screen = useCanvasFullscreen(() => {});
  return (
    <figure
      aria-label={`Diagram: ${diagram.title}`}
      data-fullscreen={screen.full}
      className={`m-0 flex flex-col gap-1 ${screen.full ? FULLSCREEN_CLASS : ""}`}
    >
      {expandable && (
        <div className="flex items-center justify-end gap-2 text-xs">
          {screen.full && <span className="flex-1 font-semibold">{diagram.title}</span>}
          <FullscreenToggle full={screen.full} ontoggle={screen.toggle} />
        </div>
      )}
      <MermaidPreview source={diagram.body} className={screen.full ? "flex-1 min-h-0 [&_svg]:mx-auto" : "max-h-[60vh]"} ondrawn={ondrawn} />
    </figure>
  );
}
