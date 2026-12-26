import LazyBpmnViewer from "../bpmn/LazyBpmnViewer";
import MermaidPreview from "../MermaidPreview";
import type { SharedDiagram } from "../../api";

/** A diagram drawn read-only. Only the viewers that load nothing from another
 *  site draw stored text (T-063). */
export default function SharedPreview({
  diagram,
  expandable = false,
  ondrawn,
}: {
  diagram: Pick<SharedDiagram, "type" | "title" | "body">;
  expandable?: boolean;
  /** Told whether `body` could be drawn. */
  ondrawn?: (body: string, isDrawn: boolean) => void;
}) {
  if (diagram.type === "diagram") {
    return <LazyBpmnViewer xml={diagram.body} label={diagram.title} expandable={expandable} ondrawn={ondrawn} />;
  }
  return (
    <figure aria-label={`Diagram: ${diagram.title}`} className="m-0">
      <MermaidPreview source={diagram.body} className="max-h-[60vh]" ondrawn={ondrawn} />
    </figure>
  );
}
