// What the Diagrams page imports to create or edit a diagram. The canvases
// and their libraries load as chunks of their own, once an editor opens.
import { lazyChunk } from "../bpmn/LazyBpmnViewer";
import type { SharedTarget } from "./sharedSaving";
import type { SharedUmlEditorProps } from "./SharedUmlEditor";

const TEXT = {
  loading: "Loading diagram editor…",
  failed: "The diagram editor failed to load. Reload the page to try again.",
};

export const LazySharedUmlEditor = lazyChunk<SharedUmlEditorProps>(() => import("./SharedUmlEditor"), TEXT);
export const LazySharedBpmnEditor = lazyChunk<SharedTarget>(() => import("./SharedBpmnEditor"), TEXT);
