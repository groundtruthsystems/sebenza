// Saving a diagram as a new or replaced note, shared by the BPMN and UML
// editors: conflicts, the sensitive-content confirmation and refusals. None
// of them touches the canvas, so an unsaved drawing survives every one.
import { useState } from "react";
import Btn from "../../Btn";
import type { InboxNote, NoteWriteOutcome } from "../../api";
import FailureNotice from "./FailureNotice";
import { useNoteWrite, type NoteWrite } from "./noteWrites";
import SensitiveConfirm from "./SensitiveConfirm";

/** A save the daemon refused as stale: what the note (or list) now is. */
export interface Conflict {
  current: InboxNote | null;
  /** What a retry is checked against: the note's or the list's new hash. */
  against: string;
}

/** Where a diagram editor saves to. */
export interface NoteTarget {
  draftId: string;
  /** The saved note being edited; absent for a new diagram. */
  note?: InboxNote;
  /** The item's list hash, for adding a new diagram. */
  listHash: string;
  /** The server's list after a save. The parent closes or re-keys the editor. */
  onsaved: (notes: InboxNote[], listHash: string) => void;
  /** Flush anything unsaved before the list changes shape. */
  beforeSave?: () => Promise<void>;
}

function writeFor(target: NoteTarget, type: string, title: string, body: string, against: string): NoteWrite {
  const { draftId, note } = target;
  return note
    ? { kind: "update", draftId, noteId: note.id, patch: { title, body }, expectedHash: against }
    : { kind: "add", draftId, note: { type, title, body }, expectedListHash: against };
}

/** `type` is the type a new note gets; replacing one keeps its type. */
export function useNoteSave(target: NoteTarget, type: string) {
  const { note, listHash, onsaved, beforeSave } = target;
  const writer = useNoteWrite();
  const [noteHash, setNoteHash] = useState(note?.hash ?? "");
  const [conflict, setConflict] = useState<Conflict | null>(null);

  /** Act on a write's outcome; whether it was stored. */
  const settle = (out: NoteWriteOutcome | null): boolean => {
    if (!out) return false;
    if (out.kind === "conflict") {
      setConflict({ current: out.current, against: note ? (out.current?.hash ?? noteHash) : out.listHash });
      return false;
    }
    setConflict(null);
    const saved = note && out.notes.find((n) => n.id === note.id);
    if (saved) setNoteHash(saved.hash);
    onsaved(out.notes, out.listHash);
    return true;
  };

  const save = async (title: string, body: string, against = note ? noteHash : listHash) => {
    setConflict(null);
    if (!note) await beforeSave?.();
    return settle(await writer.send(writeFor(target, type, title.trim(), body, against)));
  };

  /** Take the note as it now is, after the editor has loaded it. */
  const adopt = (current: InboxNote) => {
    setNoteHash(current.hash);
    setConflict(null);
  };

  return { writer, conflict, settle, save, adopt };
}

export type NoteSave = ReturnType<typeof useNoteSave>;

function ConflictNotice({
  conflict,
  isNew,
  busy,
  onkeep,
  ontheirs,
}: {
  conflict: Conflict;
  isNew: boolean;
  busy: boolean;
  onkeep: () => void;
  ontheirs: (current: InboxNote) => void;
}) {
  const { current } = conflict;
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-2 rounded border border-warning bg-warning/10 px-2 py-1 text-xs"
    >
      <span className="flex-1">
        {isNew ? "The notes changed since you opened them." : "This diagram changed since you opened it."}
      </span>
      {current && (
        <Btn small onClick={() => ontheirs(current)}>
          Load theirs
        </Btn>
      )}
      <Btn small variant="accent-outline" disabled={busy} onClick={onkeep}>
        Keep mine
      </Btn>
    </div>
  );
}

/** What the last save attempt left to say: a conflict, a sensitive hit
 *  waiting for the operator, or a refusal. */
export function SaveNotices({
  saving,
  isNew,
  onkeep,
  ontheirs,
  onstored,
}: {
  saving: NoteSave;
  isNew: boolean;
  /** Save again over what is there now. */
  onkeep: (against: string) => void;
  ontheirs: (current: InboxNote) => void;
  /** A confirmed save was stored. */
  onstored?: () => void;
}) {
  const { writer, conflict } = saving;
  return (
    <>
      {conflict && (
        <ConflictNotice
          conflict={conflict}
          isNew={isNew}
          busy={writer.busy}
          onkeep={() => onkeep(conflict.against)}
          ontheirs={ontheirs}
        />
      )}
      {writer.pending ? (
        <SensitiveConfirm
          pending={writer.pending}
          failure={writer.failure}
          busy={writer.busy}
          onconfirm={() =>
            void writer.confirm().then((out) => {
              if (saving.settle(out)) onstored?.();
            })
          }
          oncancel={writer.cancel}
        />
      ) : (
        <FailureNotice failure={writer.failure} />
      )}
    </>
  );
}
