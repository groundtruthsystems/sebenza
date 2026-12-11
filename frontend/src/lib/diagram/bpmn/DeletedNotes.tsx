// The item's deleted notes (UC-03a): one row per ended generation, each
// with its versions. Read-only; there is no restore in v1.
import { useEffect, useState } from "react";
import Btn from "../../Btn";
import { fetchInboxDeletedNotes, type DeletedNote } from "../../api";
import NoteVersions from "./NoteVersions";
import { isOperatorRequired, OPERATOR_REQUIRED_MESSAGE } from "../../operator";

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err));
const errorText = (err: unknown) => (isOperatorRequired(err) ? OPERATOR_REQUIRED_MESSAGE : messageOf(err));
const keyOf = (d: DeletedNote) => `${d.note_id}:${d.generation}`;

export default function DeletedNotes({ draftId, onclose }: { draftId: string; onclose: () => void }) {
  const [rows, setRows] = useState<DeletedNote[] | null>(null);
  const [error, setError] = useState("");
  const [open, setOpen] = useState<DeletedNote | null>(null);

  useEffect(() => {
    let live = true;
    fetchInboxDeletedNotes(draftId)
      .then((r) => live && setRows(r))
      .catch((err: unknown) => live && setError(errorText(err)));
    return () => {
      live = false;
    };
  }, [draftId]);

  return (
    <section aria-label="Deleted notes" className="flex flex-col gap-2 border-b border-edge px-4 py-2 text-xs">
      <div className="flex items-center gap-2">
        <h3 className="m-0 flex-1 text-xs font-semibold">Deleted notes</h3>
        <Btn small onClick={onclose}>
          Close deleted notes
        </Btn>
      </div>
      {error && (
        <p role="alert" className="m-0 text-danger">
          {error}
        </p>
      )}
      {rows?.length === 0 && <p className="m-0 text-muted">No deleted notes.</p>}
      {rows && rows.length > 0 && (
        <ul className="m-0 flex list-none flex-col gap-1 p-0">
          {rows.map((d) => (
            <li key={keyOf(d)} className="flex items-center gap-2">
              <span className="flex-1">{d.title}</span>
              <span className="text-muted">deleted {d.deleted_at}</span>
              <Btn small aria-label={`Versions of ${d.title}`} onClick={() => setOpen(d)}>
                Versions
              </Btn>
            </li>
          ))}
        </ul>
      )}
      {open && (
        <NoteVersions
          key={keyOf(open)}
          draftId={draftId}
          note={{ id: open.note_id, title: open.title }}
          generation={open.generation}
          onclose={() => setOpen(null)}
        />
      )}
    </section>
  );
}
