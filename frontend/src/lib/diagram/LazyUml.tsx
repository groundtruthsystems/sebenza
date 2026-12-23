// What item views import for `uml` notes. The canvas, its layout engine and
// Mermaid load as chunks of their own, once a diagram is on screen.
import { lazyChunk } from "./bpmn/LazyBpmnViewer";
import type { UmlNoteEditorProps } from "./UmlNoteEditor";
import type { UmlViewerProps } from "./UmlViewer";

export const LazyUmlViewer = lazyChunk<UmlViewerProps>(() => import("./UmlViewer"), {
  loading: "Loading diagram…",
  failed: "The diagram viewer failed to load. Reload the page to try again.",
});

export const LazyUmlNoteEditor = lazyChunk<UmlNoteEditorProps>(() => import("./UmlNoteEditor"), {
  loading: "Loading diagram editor…",
  failed: "The diagram editor failed to load. Reload the page to try again.",
});
