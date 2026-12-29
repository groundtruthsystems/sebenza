// A diagram canvas shown full screen: the same mounted canvas, restyled to
// cover the window, so an unsaved draft and the zoom survive the switch.
// Esc leaves full screen first, before any view the canvas sits in.
import { useEffect, useRef, useState, type RefObject } from "react";
import Btn from "../../Btn";
import { useEscLayer } from "../../escStack";

/** The canvas service calls this needs: bpmn-js and diagram-js share it. */
interface Resizable {
  get<T>(name: string): T;
}

type CanvasService = { resized(): void; zoom(level: string): void };

/** The element bpmn-js mounts into. Its context pad, popup menu and label
 *  editor take no colour of their own and would inherit the app's white
 *  text, so the canvas carries bpmn-js's text colour (its --bio-text). The
 *  watermark sets its own colour and is not affected. */
export const CANVAS_CLASS = "relative w-full overflow-hidden rounded-md border border-edge bg-white text-[#22242a]";

/** Above the full-screen request view, which the canvas may sit in. */
export const FULLSCREEN_CLASS = "fixed inset-0 z-[60] bg-surface p-3";

/** Re-measure and fit the canvas after its container changed size. */
export function refit(diagram: Resizable | null, container: HTMLElement | null): void {
  if (!diagram || !container) return;
  const canvas = diagram.get<CanvasService>("canvas");
  canvas.resized();
  if (container.clientWidth === 0 || container.clientHeight === 0) return;
  canvas.zoom("fit-viewport");
}

/** Whether the canvas is full screen, and the toggle. `onresize` runs after
 *  each switch, once the new layout is in place. `kept` carries the state
 *  over to the canvas that takes this one's place. */
export function useCanvasFullscreen(onresize: () => void, kept?: RefObject<boolean>) {
  const [full, setFull] = useState(kept?.current ?? false);
  const switched = useRef(false);
  useEscLayer("fullscreen", full, () => setFull(false));
  useEffect(() => {
    if (kept) kept.current = full;
  }, [full, kept]);
  useEffect(() => {
    // At mount the canvas is still empty, and its own import fits it.
    if (!switched.current) {
      switched.current = true;
      return;
    }
    const frame = requestAnimationFrame(onresize);
    return () => cancelAnimationFrame(frame);
    // Only a switch needs a refit; `onresize` is a fresh closure every render.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [full]);
  return { full, toggle: () => setFull((f) => !f) };
}

export function FullscreenToggle({ full, ontoggle }: { full: boolean; ontoggle: () => void }) {
  return (
    <Btn small aria-pressed={full} onClick={ontoggle}>
      {full ? "Exit full screen" : "Full screen"}
    </Btn>
  );
}
