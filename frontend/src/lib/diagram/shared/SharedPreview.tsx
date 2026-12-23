import LazyBpmnViewer from "../bpmn/LazyBpmnViewer";
import MermaidPreview from "../MermaidPreview";
import type { SharedDiagram } from "../../api";

/** A diagram drawn read-only. Only the viewers that load nothing from another
 *  site draw stored text (T-063). */
export default function SharedPreview({
  diagram,
  expandable = false,
}: {
  diagram: Pick<SharedDiagram, "type" | "title" | "body">;
  expandable?: boolean;
}) {
  if (diagram.type === "diagram") {
    return <LazyBpmnViewer xml={diagram.body} label={diagram.title} expandable={expandable} />;
  }
  return (
    <figure aria-label={`Diagram: ${diagram.title}`} className="m-0">
      <MermaidPreview source={diagram.body} className="max-h-[60vh]" />
    </figure>
  );
}
