// Stub: phase-9-task-2 implements the versions list.

/** Props of a note's versions list. */
export interface NoteVersionsProps {
  draftId: string;
  note: { id: string; type: string; title: string };
  /** One ended generation (a deleted note); absent for the live one. */
  generation?: number;
  onclose: () => void;
}

export default function NoteVersions(_props: NoteVersionsProps) {
  return null;
}
