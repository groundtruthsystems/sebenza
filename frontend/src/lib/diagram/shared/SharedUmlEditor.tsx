import { useState } from "react";
import type { SharedDiagram } from "../../api";
import DiagramEditor, { MERMAID_KINDS, type KindOption, type PickedKind } from "../DiagramEditor";
import { UML_NOTE_TYPE } from "../umlNote";
import { MAX_TITLE } from "./details";
import DetailsFields from "./DetailsFields";
import { SharedSaveNotices, useSharedSave, type SharedTarget } from "./sharedSaving";

export interface SharedUmlEditorProps extends SharedTarget {
  /** The operator picked BPMN, which has an editor of its own. */
  onbpmn?: () => void;
}

const KINDS: KindOption[] = [
  ...MERMAID_KINDS,
  { kind: "bpmn", title: "BPMN process", blurb: "Business processes in BPMN 2.0, with import and export" },
];

/** Creates or edits a shared UML diagram on the diagram canvas. Loaded only
 *  through LazySharedUmlEditor. */
export default function SharedUmlEditor({ onbpmn, ...target }: SharedUmlEditorProps) {
  const { diagram, onclose, onunsaved } = target;
  const saving = useSharedSave(target, UML_NOTE_TYPE);
  const [title, setTitle] = useState(diagram?.title ?? "Diagram");
  const [titled, setTitled] = useState(false);
  /** The text the canvas starts from; "Load theirs" starts it again. */
  const [start, setStart] = useState({ round: 0, source: diagram?.body ?? null });

  const picked = (kind: PickedKind, name: string) => {
    if (kind === "bpmn") onbpmn?.();
    else if (!titled && kind !== "source") setTitle(name);
    return kind !== "bpmn";
  };

  const loadTheirs = (current: SharedDiagram) => {
    setTitle(current.title);
    setStart({ round: start.round + 1, source: current.body });
    saving.adopt(current);
  };

  return (
    <DiagramEditor
      key={start.round}
      initialSource={start.source}
      onSave={(source) => void saving.save(title, source)}
      onCancel={onclose}
      kinds={KINDS}
      onPick={picked}
      host={{
        library: true,
        onunsaved,
        saveLabel: "Save diagram",
        busy: saving.writer.busy,
        blocked: !title.trim(),
        changed: saving.changed || (saving.base ? title !== saving.base.title : titled),
        titleField: (
          <input
            aria-label="Diagram title"
            className="h-7 w-64 min-w-32 rounded-md border border-edge bg-surface px-2 text-xs font-semibold"
            value={title}
            maxLength={MAX_TITLE}
            onChange={(e) => {
              setTitled(true);
              setTitle(e.currentTarget.value);
            }}
          />
        ),
        fields: (
          <DetailsFields
            details={saving.details}
            onchange={saving.setDetails}
            className="px-4 py-2 border-b border-edge"
          />
        ),
        notices: (source) => (
          <SharedSaveNotices
            saving={saving}
            onkeep={(against) => void saving.save(title, source, against)}
            ontheirs={loadTheirs}
          />
        ),
      }}
    />
  );
}
