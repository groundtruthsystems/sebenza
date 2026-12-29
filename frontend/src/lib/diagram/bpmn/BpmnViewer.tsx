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
import { bpmnLoadsRemote } from "../remoteContent";
import { CANVAS_CLASS, FULLSCREEN_CLASS, FullscreenToggle, refit, useCanvasFullscreen } from "./canvasFullscreen";

/** Props of the read-only BPMN viewer. */
export interface BpmnViewerProps {
  /** The saved BPMN 2.0 XML: a `diagram` note's body. */
  xml: string;
  /** The note's title, naming the figure. */
  label: string;
  /** Offer a control that shows the canvas full screen. */
  expandable?: boolean;
  /** Told whether `xml` could be drawn. */
  ondrawn?: (xml: string, isDrawn: boolean) => void;
}

const REMOTE = "it could load content from another site.";

/** Draw `xml`, unless drawing it could make the browser load something. */
async function draw(viewer: Viewer, xml: string): Promise<void> {
  if (bpmnLoadsRemote(xml)) throw new Error(REMOTE);
  await viewer.importXML(xml);
}

/** Fit the diagram to the canvas, when the canvas has a size to fit to. */
function fit(viewer: Viewer, container: HTMLElement): void {
  if (container.clientWidth === 0 || container.clientHeight === 0) return;
  viewer.get<{ zoom(level: string): void }>("canvas").zoom("fit-viewport");
}

export default function BpmnViewer({ xml, label, expandable = false, ondrawn }: BpmnViewerProps) {
  const told = useRef(ondrawn);
  told.current = ondrawn;
  const host = useRef<HTMLDivElement>(null);
  const viewer = useRef<Viewer | null>(null);
  const [error, setError] = useState("");
  const screen = useCanvasFullscreen(() => refit(viewer.current, host.current));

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
    draw(v, xml)
      .then(() => {
        if (!live) return;
        fit(v, container);
        told.current?.(xml, true);
      })
      .catch((err: unknown) => {
        if (!live) return;
        v.clear();
        setError(err instanceof Error ? err.message : String(err));
        told.current?.(xml, false);
      });
    return () => {
      live = false;
    };
  }, [xml]);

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
      <div
        ref={host}
        className={`${CANVAS_CLASS} ${screen.full ? "flex-1 min-h-0" : "h-[360px]"}`}
      />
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
