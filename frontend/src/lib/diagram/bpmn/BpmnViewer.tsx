// The read-only BPMN 2.0 viewer (UC-06): the design's DiagramViewer. It is
// only ever loaded through LazyBpmnViewer, so bpmn-js and its CSS stay in
// their own chunk. Diagram XML is untrusted: bpmn-js draws labels as SVG
// text, documentation is never shown, and nothing here renders note text as
// HTML. bpmn-js renders its own bpmn.io watermark; its licence requires it
// to stay visible, so nothing here styles or overlaps it.
import { useEffect, useRef, useState } from "react";
import Viewer from "bpmn-js/lib/Viewer";
import "bpmn-js/dist/assets/diagram-js.css";
import "bpmn-js/dist/assets/bpmn-js.css";

/** Props of the read-only BPMN viewer. */
export interface BpmnViewerProps {
  /** The saved BPMN 2.0 XML: a `diagram` note's body. */
  xml: string;
  /** The note's title, naming the figure. */
  label: string;
}

/** Fit the diagram to the canvas, when the canvas has a size to fit to. */
function fit(viewer: Viewer, container: HTMLElement): void {
  if (container.clientWidth === 0 || container.clientHeight === 0) return;
  viewer.get<{ zoom(level: string): void }>("canvas").zoom("fit-viewport");
}

export default function BpmnViewer({ xml, label }: BpmnViewerProps) {
  const host = useRef<HTMLDivElement>(null);
  const viewer = useRef<Viewer | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    const container = host.current;
    if (!container) return;
    const v = new Viewer({ container });
    viewer.current = v;
    return () => {
      v.destroy();
      viewer.current = null;
    };
  }, []);

  useEffect(() => {
    const v = viewer.current;
    const container = host.current;
    if (!v || !container) return;
    let live = true;
    setError("");
    v.importXML(xml)
      .then(() => live && fit(v, container))
      .catch((err: unknown) => {
        if (!live) return;
        v.clear();
        setError(err instanceof Error ? err.message : String(err));
      });
    return () => {
      live = false;
    };
  }, [xml]);

  return (
    <figure aria-label={`Diagram: ${label}`} className="m-0 flex flex-col gap-1">
      <div ref={host} className="relative h-[360px] w-full overflow-hidden rounded-md border border-edge bg-white" />
      {error && (
        <>
          <p role="alert" className="m-0 text-xs text-danger">
            This diagram could not be displayed: {error}
          </p>
          <pre
            aria-label={`Diagram source: ${label}`}
            className="m-0 max-h-60 overflow-auto whitespace-pre-wrap rounded border border-edge p-2 text-[11px]"
          >
            {xml}
          </pre>
        </>
      )}
    </figure>
  );
}
