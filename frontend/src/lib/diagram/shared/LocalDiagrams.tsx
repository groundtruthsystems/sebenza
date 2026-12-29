import { useState } from "react";
import Btn from "../../Btn";
import { createSharedDiagram, deleteSharedDiagram, type SharedDiagram } from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import CopyToRemote, { type RemoteDestination } from "./CopyToRemote";
import { copyTitle, TYPE_LABELS } from "./details";
import DiagramFinder from "./DiagramFinder";
import DiagramsFrame, { Ask, DiagramDetails, UnusableFiles, type Editing, type PlaceChoice } from "./DiagramsFrame";
import SharedPreview from "./SharedPreview";
import { useSharedDiagram, useSharedDiagrams } from "./useSharedDiagrams";
import { useSharedWrite } from "./useSharedWrite";
import WriteNotices from "./WriteNotices";

/** The diagrams kept on this machine, outside any inbox item. */
export default function LocalDiagrams({ choice, remote }: { choice: PlaceChoice | null; remote: RemoteDestination | null }) {
  const list = useSharedDiagrams();
  const [chosen, setChosen] = useState<string | null>(null);
  const one = useSharedDiagram(chosen);
  const [editing, setEditing] = useState<Editing | null>(null);

  /** Show `id` as it is stored now, beside the list as it is now. */
  const show = (id: string | null) => {
    setChosen(id);
    list.reload();
    if (id === chosen) one.reload();
  };
  const target = {
    diagram: editing?.diagram,
    onclose: () => setEditing(null),
    onsaved: (saved: SharedDiagram) => {
      setEditing(null);
      show(saved.id);
    },
  };

  return (
    <DiagramsFrame
      choice={choice}
      editing={editing}
      target={target}
      onedit={setEditing}
      finder={
        <>
          <DiagramFinder
            list={list.value}
            failure={list.failure}
            chosen={chosen}
            onchoose={setChosen}
            onretry={list.reload}
          />
          <UnusableFiles files={list.value?.unreadable ?? []} />
        </>
      }
    >
      {chosen === null && <p className="m-0 text-xs text-muted">Choose a diagram to see it.</p>}
      {chosen !== null && !one.value && !one.failure && <p className="m-0 text-xs text-muted">Loading diagram…</p>}
      <FailureNotice failure={one.failure} />
      {one.value && (
        <ChosenDiagram
          key={one.value.id}
          diagram={one.value}
          remote={remote}
          onedit={(diagram) => setEditing({ type: diagram.type, diagram })}
          onduplicated={(copy) => {
            show(copy.id);
            setEditing({ type: copy.type, diagram: copy });
          }}
          ondeleted={() => show(null)}
          onstale={() => show(chosen)}
        />
      )}
    </DiagramsFrame>
  );
}

function ChosenDiagram({
  diagram,
  remote,
  onedit,
  onduplicated,
  ondeleted,
  onstale,
}: {
  diagram: SharedDiagram;
  /** Where a copy can go, if anywhere. */
  remote: RemoteDestination | null;
  onedit: (diagram: SharedDiagram) => void;
  onduplicated: (copy: SharedDiagram) => void;
  ondeleted: () => void;
  /** It is not as shown any more. */
  onstale: () => void;
}) {
  const [asking, setAsking] = useState(false);
  const copier = useSharedWrite<SharedDiagram>();
  const remover = useSharedWrite<void>();
  const busy = copier.busy || remover.busy;

  const duplicated = (out: { value: SharedDiagram } | null) => out && onduplicated(out.value);
  const duplicate = async () => {
    remover.clear();
    const { type, description, tags, body } = diagram;
    const copy = { type, title: copyTitle(diagram.title), description, tags, body };
    duplicated(await copier.send((confirmSensitive) => createSharedDiagram(confirmSensitive ? { ...copy, confirmSensitive } : copy)));
  };
  const remove = async () => {
    setAsking(false);
    copier.clear();
    const done = await remover.send(() => deleteSharedDiagram(diagram.id, diagram.revision));
    if (done) ondeleted();
    else onstale();
  };

  return (
    <>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span className="px-1 rounded border border-edge text-muted">{TYPE_LABELS[diagram.type]}</span>
        <h2 className="m-0 flex-1 min-w-32 text-sm font-semibold break-words">{diagram.title}</h2>
        <Btn small disabled={busy} onClick={() => onedit(diagram)}>
          Edit
        </Btn>
        <Btn small disabled={busy} onClick={() => void duplicate()}>
          Duplicate
        </Btn>
        {asking ? (
          <Ask
            question="Delete it? Imported copies stay."
            confirm="Confirm delete"
            busy={busy}
            danger
            onconfirm={() => void remove()}
            oncancel={() => setAsking(false)}
          />
        ) : (
          <Btn small variant="danger-outline" disabled={busy} onClick={() => setAsking(true)}>
            Delete
          </Btn>
        )}
      </div>
      {remote && <CopyToRemote key={remote.space} id={diagram.id} {...remote} />}
      <DiagramDetails diagram={diagram} />
      <WriteNotices writer={copier} onconfirm={() => void copier.confirm().then(duplicated)} />
      <FailureNotice failure={remover.failure} />
      <SharedPreview diagram={diagram} expandable />
    </>
  );
}
