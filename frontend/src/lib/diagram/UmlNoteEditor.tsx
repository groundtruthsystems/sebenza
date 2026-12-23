import { useState } from "react";
import type { InboxNote } from "../api";
import { SaveNotices, useNoteSave, type NoteTarget } from "./bpmn/noteSaving";
import DiagramEditor, { MERMAID_KINDS, type KindOption, type PickedKind } from "./DiagramEditor";
import { UML_NOTE_TYPE } from "./umlNote";

export interface UmlNoteEditorProps extends NoteTarget {
  onclose: () => void;
  /** The operator picked BPMN, which has an editor of its own. */
  onbpmn?: () => void;
}

const KINDS: KindOption[] = [
  ...MERMAID_KINDS,
  { kind: "bpmn", title: "BPMN process", blurb: "Business processes in BPMN 2.0, with import and export" },
];

/** Creates a `uml` note, or edits one, on the diagram canvas. Loaded only through LazyUmlNoteEditor. */
export default function UmlNoteEditor({ onclose, onbpmn, ...target }: UmlNoteEditorProps) {
  const { note } = target;
  const [title, setTitle] = useState(note?.title ?? "Diagram");
  const [titled, setTitled] = useState(false);
  /** The text the canvas starts from; "Load theirs" starts it again. */
  const [start, setStart] = useState({ round: 0, source: note?.body ?? null });
  const [latest, setLatest] = useState(note?.body ?? "");
  const saving = useNoteSave(target, UML_NOTE_TYPE);

  const picked = (kind: PickedKind, name: string) => {
    if (kind === "bpmn") onbpmn?.();
    else if (!titled && kind !== "source") setTitle(name);
    return kind !== "bpmn";
  };

  const loadTheirs = (current: InboxNote) => {
    setTitle(current.title);
    setStart({ round: start.round + 1, source: current.body });
    saving.adopt(current);
  };

  return (
    <DiagramEditor
      key={start.round}
      initialSource={start.source}
      onSave={(source) => {
        setLatest(source);
        void saving.save(title, source);
      }}
      onCancel={onclose}
      kinds={KINDS}
      onPick={picked}
      host={{
        library: true,
        saveLabel: "Save diagram",
        busy: saving.writer.busy,
        blocked: !title.trim(),
        changed: note !== undefined && title !== note.title,
        titleField: (
          <input
            aria-label="Diagram title"
            className="h-7 w-64 min-w-32 rounded-md border border-edge bg-surface px-2 text-xs font-semibold"
            value={title}
            maxLength={120}
            onChange={(e) => {
              setTitled(true);
              setTitle(e.currentTarget.value);
            }}
          />
        ),
        notices: (
          <SaveNotices
            saving={saving}
            isNew={!note}
            onkeep={(against) => void saving.save(title, latest, against)}
            ontheirs={loadTheirs}
          />
        ),
      }}
    />
  );
}
