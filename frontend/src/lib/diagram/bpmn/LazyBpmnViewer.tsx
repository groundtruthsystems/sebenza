// What item views import to show a diagram note. bpmn-js is large and only
// needed once a diagram is on screen, so the viewer is an `import()` chunk;
// a chunk that fails to load becomes a visible error in its place.
import { Component, lazy, Suspense, type ComponentType, type ReactNode } from "react";
import type { BpmnViewerProps } from "./BpmnViewer";

type Loader = () => Promise<{ default: ComponentType<BpmnViewerProps> }>;

class ChunkBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError(): { failed: boolean } {
    return { failed: true };
  }

  render() {
    if (this.state.failed) {
      return (
        <p role="alert" className="m-0 text-xs text-danger">
          The diagram viewer failed to load. Reload the page to try again.
        </p>
      );
    }
    return this.props.children;
  }
}

/** A viewer that loads with `load` on first render. */
export function lazyViewer(load: Loader): ComponentType<BpmnViewerProps> {
  const Loaded = lazy(load);
  return function LazyViewer(props: BpmnViewerProps) {
    return (
      <ChunkBoundary>
        <Suspense
          fallback={
            <p role="status" className="m-0 text-xs text-muted">
              Loading diagram…
            </p>
          }
        >
          <Loaded {...props} />
        </Suspense>
      </ChunkBoundary>
    );
  };
}

const LazyBpmnViewer = lazyViewer(() => import("./BpmnViewer"));
export default LazyBpmnViewer;
