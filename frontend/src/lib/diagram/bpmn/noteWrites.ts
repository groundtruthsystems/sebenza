// Stub: phase-9-task-2 implements confirmable note writes.
import type { NoteWriteOutcome } from "../../api";

/** A note write: add a note, or update one. */
export type NoteWrite =
  | {
      kind: "add";
      draftId: string;
      note: { type: string; title: string; body: string; afterId?: string };
      expectedListHash: string;
    }
  | {
      kind: "update";
      draftId: string;
      noteId: string;
      patch: { type?: string; title?: string; body?: string };
      expectedHash: string;
    };

export async function sendNoteWrite(_write: NoteWrite, _confirmed = false): Promise<NoteWriteOutcome> {
  throw new Error("not implemented");
}
