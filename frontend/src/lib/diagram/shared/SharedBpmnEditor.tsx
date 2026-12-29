import { validateSharedDiagram } from "../../api";
import { BpmnCanvasEditor, type DiagramSave } from "../bpmn/BpmnEditor";
import { NEW_DIAGRAM_XML } from "../bpmn/newDiagram";
import DetailsFields from "./DetailsFields";
import { SharedSaveNotices, useSharedSave, type SharedTarget } from "./sharedSaving";

/** Creates or edits a shared BPMN diagram. Loaded only through
 *  LazySharedBpmnEditor. */
export default function SharedBpmnEditor(target: SharedTarget) {
  const { diagram, onclose, onunsaved, fullscreen } = target;
  const saving = useSharedSave(target, "diagram");
  const canvasSave: DiagramSave = {
    busy: saving.writer.busy,
    changed: saving.changed,
    onunsaved,
    fields: <DetailsFields details={saving.details} onchange={saving.setDetails} />,
    clear: saving.writer.clear,
    save: saving.save,
    notices: ({ keep, load, stored }) => (
      <SharedSaveNotices
        saving={saving}
        onkeep={keep}
        ontheirs={(current) => {
          load(current.title, current.body);
          saving.adopt(current);
        }}
        onstored={stored}
      />
    ),
  };
  return (
    <BpmnCanvasEditor
      start={{ title: diagram?.title ?? "Diagram", xml: diagram?.body ?? NEW_DIAGRAM_XML }}
      savedTitle={saving.base?.title}
      saving={canvasSave}
      check={validateSharedDiagram}
      onclose={onclose}
      fullscreen={fullscreen}
    />
  );
}
