// What the notes panel imports to create or edit a diagram. The Modeler,
// auto-layout and staging are an `import()` chunk of their own, loaded only
// when the operator opens the editor.
import type { BpmnEditorProps } from "./BpmnEditor";
import { lazyChunk } from "./LazyBpmnViewer";

const LazyBpmnEditor = lazyChunk<BpmnEditorProps>(() => import("./BpmnEditor"), {
  loading: "Loading diagram editor…",
  failed: "The diagram editor failed to load. Reload the page to try again.",
});
export default LazyBpmnEditor;
