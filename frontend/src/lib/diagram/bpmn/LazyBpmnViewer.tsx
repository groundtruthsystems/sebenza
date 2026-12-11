import type { ComponentType } from "react";
import type { BpmnViewerProps } from "./BpmnViewer";

type Loader = () => Promise<{ default: ComponentType<BpmnViewerProps> }>;

/** Not implemented yet (phase-8-task-2). */
export function lazyViewer(_load: Loader): ComponentType<BpmnViewerProps> {
  return () => null;
}

export default lazyViewer(() => Promise.reject(new Error("not implemented")));
