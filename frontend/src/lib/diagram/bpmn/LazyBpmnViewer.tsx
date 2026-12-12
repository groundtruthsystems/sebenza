// What item views import to show a diagram note. bpmn-js is large and only
// needed once a diagram is on screen, so the viewer is an `import()` chunk;
// a chunk that fails to load becomes a visible error in its place.
import { Component, lazy, Suspense, type ComponentType, type ReactNode } from "react";
import type { BpmnViewerProps } from "./BpmnViewer";

type Loader<P> = () => Promise<{ default: ComponentType<P> }>;

/** What a lazy chunk says while it loads, and when it fails to. */
export interface ChunkText {
  loading: string;
  failed: string;
}

class ChunkBoundary extends Component<{ failed: string; children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError(): { failed: boolean } {
    return { failed: true };
  }

  render() {
    if (this.state.failed) {
      return (
        <p role="alert" className="m-0 text-xs text-danger">
          {this.props.failed}
        </p>
      );
    }
    return this.props.children;
  }
}

/** A component that loads with `load` on first render. */
export function lazyChunk<P extends object>(load: Loader<P>, text: ChunkText): ComponentType<P> {
  const Loaded = lazy(load);
  return function LazyChunk(props: P) {
    return (
      <ChunkBoundary failed={text.failed}>
        <Suspense
          fallback={
            <p role="status" className="m-0 text-xs text-muted">
              {text.loading}
            </p>
          }
        >
          <Loaded {...props} />
        </Suspense>
      </ChunkBoundary>
    );
  };
}

/** A viewer that loads with `load` on first render. */
export function lazyViewer(load: Loader<BpmnViewerProps>): ComponentType<BpmnViewerProps> {
  return lazyChunk(load, {
    loading: "Loading diagram…",
    failed: "The diagram viewer failed to load. Reload the page to try again.",
  });
}

const LazyBpmnViewer = lazyViewer(() => import("./BpmnViewer"));
export default LazyBpmnViewer;
