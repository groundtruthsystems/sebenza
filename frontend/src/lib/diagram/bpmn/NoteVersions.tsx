// A note's committed versions (UC-03), any note type. The list is metadata
// only. A version's body may hold operator-confirmed sensitive content, so
// opening one takes the operator token; without it the panel says why. A
// body is shown read-only: a diagram in the lazy viewer, text as text.
import { useEffect, useState } from "react";
import Btn from "../../Btn";
import { fetchInboxNoteVersion, fetchInboxNoteVersions, type NoteVersion, type NoteVersionBody } from "../../api";
import { isOperatorRequired, OPERATOR_REQUIRED_MESSAGE } from "../../operator";
import { LazyUmlViewer } from "../LazyUml";
import { UML_NOTE_TYPE } from "../umlNote";
import LazyBpmnViewer from "./LazyBpmnViewer";

/** Props of a note's versions list. */
export interface NoteVersionsProps {
  draftId: string;
  note: { id: string; title: string };
  /** One ended generation (a deleted note); absent for the live one. */
  generation?: number;
  onclose: () => void;
}

type Opened =
  | { version: number; state: "loading" }
  | { version: number; state: "shown"; body: NoteVersionBody }
  | { version: number; state: "failed"; message: string };

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err));
const errorText = (err: unknown) => (isOperatorRequired(err) ? OPERATOR_REQUIRED_MESSAGE : messageOf(err));
const DIAGRAM_TYPE = "diagram";

function VersionTable({ rows, onopen }: { rows: NoteVersion[]; onopen: (v: NoteVersion) => void }) {
  return (
    <table className="w-full text-[11px] border-collapse">
      <thead className="text-muted text-left">
        <tr>
          <th className="font-normal pr-2">Version</th>
          <th className="font-normal pr-2">Kind</th>
          <th className="font-normal pr-2">Superseded</th>
          <th className="font-normal pr-2">By</th>
          <th className="font-normal pr-2">Bytes</th>
          <th className="font-normal pr-2">Notes</th>
          <th />
        </tr>
      </thead>
      <tbody>
        {rows.map((v) => (
          <tr key={v.version} className="border-t border-edge">
            <td className="pr-2">{v.version}</td>
            <td className="pr-2">{v.kind}</td>
            <td className="pr-2">{v.at}</td>
            <td className="pr-2">{v.caller ? `${v.author} (${v.caller})` : v.author}</td>
            <td className="pr-2">{v.bytes}</td>
            <td className="pr-2">{[v.withheld && "withheld", v.duplicate && "duplicate"].filter(Boolean).join(", ")}</td>
            <td>
              <Btn small aria-label={`Open version ${v.version}`} onClick={() => onopen(v)}>
                Open
              </Btn>
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function VersionBody({ body }: { body: NoteVersionBody }) {
  const label = `${body.title} (version ${body.version})`;
  if (body.body === null) {
    return (
      <p className="m-0 text-xs text-muted">
        Version {body.version} hit the sensitive-content scan and was not kept; only its hashes remain (SHA-256{" "}
        <code>{body.sha256}</code>).
      </p>
    );
  }
  if (body.note_type === DIAGRAM_TYPE) return <LazyBpmnViewer xml={body.body} label={label} />;
  if (body.note_type === UML_NOTE_TYPE) return <LazyUmlViewer source={body.body} label={label} />;
  return (
    <pre aria-label={label} className="m-0 max-h-60 overflow-auto whitespace-pre-wrap rounded border border-edge p-2 text-xs">
      {body.body}
    </pre>
  );
}

function OpenedVersion({ opened }: { opened: Opened }) {
  if (opened.state === "loading") {
    return (
      <p role="status" className="m-0 text-xs text-muted">
        Loading version {opened.version}…
      </p>
    );
  }
  if (opened.state === "failed") {
    return (
      <p role="alert" className="m-0 text-xs text-danger">
        {opened.message}
      </p>
    );
  }
  return <VersionBody body={opened.body} />;
}

export default function NoteVersions({ draftId, note, generation, onclose }: NoteVersionsProps) {
  const [rows, setRows] = useState<NoteVersion[] | null>(null);
  const [error, setError] = useState("");
  const [opened, setOpened] = useState<Opened | null>(null);

  useEffect(() => {
    let live = true;
    fetchInboxNoteVersions(draftId, note.id, generation)
      .then((r) => live && setRows(r))
      .catch((err: unknown) => live && setError(errorText(err)));
    return () => {
      live = false;
    };
  }, [draftId, note.id, generation]);

  const open = async (v: NoteVersion) => {
    setOpened({ version: v.version, state: "loading" });
    try {
      const body = await fetchInboxNoteVersion(draftId, note.id, v.version, generation);
      setOpened({ version: v.version, state: "shown", body });
    } catch (err) {
      const message = errorText(err);
      setOpened({ version: v.version, state: "failed", message });
    }
  };

  return (
    <section aria-label={`Versions: ${note.title}`} className="flex flex-col gap-2 rounded border border-edge p-2">
      <div className="flex items-center gap-2 text-xs">
        <h4 className="m-0 flex-1 text-xs font-semibold">Versions of {note.title}</h4>
        <Btn small onClick={onclose}>
          Close versions
        </Btn>
      </div>
      {error && (
        <p role="alert" className="m-0 text-xs text-danger">
          {error}
        </p>
      )}
      {rows?.length === 0 && <p className="m-0 text-xs text-muted">No earlier versions.</p>}
      {rows && rows.length > 0 && <VersionTable rows={rows} onopen={(v) => void open(v)} />}
      {opened && <OpenedVersion opened={opened} />}
    </section>
  );
}
