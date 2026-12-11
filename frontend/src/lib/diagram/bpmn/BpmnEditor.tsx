// Stub: phase-9-task-2 implements the editor.
import type { InboxNote } from "../../api";

/** Props of the BPMN editor. */
export interface BpmnEditorProps {
  draftId: string;
  /** The saved note being edited; absent for a new diagram. */
  note?: InboxNote;
  /** The item's list hash, for adding a new diagram. */
  listHash: string;
  onsaved: (notes: InboxNote[], listHash: string) => void;
  onclose: () => void;
  /** Flush anything unsaved before the list changes shape. */
  beforeSave?: () => Promise<void>;
}

export default function BpmnEditor(_props: BpmnEditorProps) {
  return null;
}
