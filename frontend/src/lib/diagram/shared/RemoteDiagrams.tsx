import { useMemo, useState } from "react";
import Btn from "../../Btn";
import type { RemoteDiagram, RemoteDiagramStatus, SharedDiagram } from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import DiagramFinder from "./DiagramFinder";
import DiagramsFrame, { UnusableFiles, type Editing, type PlaceChoice } from "./DiagramsFrame";
import { lockText } from "./lockText";
import { plain, plainDiagram } from "./plainText";
import RemoteDiagramPanel from "./RemoteDiagramPanel";
import { forgetLock } from "./remoteLocks";
import { lockedRemoteStore, newRemoteStore } from "./remoteStore";
import type { SharedTarget } from "./sharedSaving";
import { useRemoteDiagram, useRemoteDiagrams, type Read } from "./useSharedDiagrams";

/** What keeping sensitive text in the bucket leads to. */
export const REMOTE_CONSEQUENCE =
  "Saving keeps it in the shared bucket, where everyone with access can read it. Only the operator can confirm.";

/** The open editor, with the token of the lock when there is one. */
type RemoteEditing = Editing<RemoteDiagram> & { token?: string };

/** The team's diagrams, kept in its bucket and edited by one person at a
 *  time. */
export default function RemoteDiagrams({
  choice,
  status,
}: {
  choice: PlaceChoice;
  status: Read<RemoteDiagramStatus> & { reload: () => void };
}) {
  const enabled = status.value?.enabled ?? false;
  const list = useRemoteDiagrams(enabled);
  const [chosen, setChosen] = useState<string | null>(null);
  const one = useRemoteDiagram(chosen);
  const [editing, setEditing] = useState<RemoteEditing | null>(null);
  /** What the last action did, when the page does not show it by itself. */
  const [said, setSaid] = useState("");

  const show = (id: string | null, message = "") => {
    setSaid(message);
    setChosen(id);
    list.reload();
    if (id === chosen) one.reload();
  };
  const choose = (id: string) => {
    setSaid("");
    setChosen(id);
  };

  const target = useTarget(editing, status.value?.space ?? "", () => setEditing(null), show);
  const entries = list.value?.entries ?? [];
  const marks = Object.fromEntries(entries.map((d) => [d.id, lockText(d) ?? ""]));

  return (
    <DiagramsFrame
      choice={choice}
      editing={editing}
      target={target}
      canCreate={enabled}
      onedit={setEditing as (editing: Editing) => void}
      finder={
        enabled ? (
          <>
            <p className="m-0 text-[11px] text-muted break-words">Bucket: {status.value?.bucket}</p>
            <DiagramFinder
              list={list.value && { ...list.value, entries: entries.map(plainDiagram) }}
              failure={list.failure}
              chosen={chosen}
              marks={marks}
              onchoose={choose}
              onretry={list.reload}
            />
            {list.value?.truncated && (
              <p className="m-0 text-[11px] text-warning">There are more diagrams than this list shows.</p>
            )}
            <UnusableFiles files={(list.value?.unreadable ?? []).map((f) => ({ id: plain(f.id), reason: plain(f.reason) }))} />
          </>
        ) : (
          <RemoteOff status={status} />
        )
      }
    >
      {said && (
        <p role="status" className="m-0 text-xs">
          {said}
        </p>
      )}
      {chosen === null && enabled && <p className="m-0 text-xs text-muted">Choose a diagram to see it.</p>}
      {chosen !== null && !one.value && !one.failure && <p className="m-0 text-xs text-muted">Loading diagram…</p>}
      <FailureNotice failure={one.failure} />
      {one.value && (
        <RemoteDiagramPanel
          key={one.value.id}
          diagram={one.value}
          onedit={(diagram, token) => {
            setSaid("");
            setEditing({ type: diagram.type, diagram, token });
          }}
          onchanged={() => show(chosen)}
          ongone={(message) => show(null, message)}
        />
      )}
    </DiagramsFrame>
  );
}

/** Where the open editor saves, and what is said once it has. */
function useTarget(
  editing: RemoteEditing | null,
  space: string,
  onclose: () => void,
  show: (id: string, message?: string) => void,
): SharedTarget {
  const { diagram, token } = editing ?? {};
  // One store for as long as the editor is open.
  const kept = useMemo(() => {
    const state = { replaced: false };
    const store = token
      ? lockedRemoteStore(token, () => {
          state.replaced = true;
        })
      : newRemoteStore(space);
    return { state, store };
    // The space that was shown when the editor opened is the one it saves to.
  }, [editing]);

  return {
    diagram,
    store: kept.store,
    consequence: REMOTE_CONSEQUENCE,
    onclose,
    onsaved: (saved: SharedDiagram) => {
      onclose();
      if (!diagram || saved.id === diagram.id) return show(saved.id);
      // The lock of the original is of no more use to these edits.
      forgetLock(diagram.id);
      if (!kept.state.replaced) return show(saved.id, `Your edits were saved as a new diagram, ${saved.id}.`);
      show(saved.id, `The original diagram was deleted by someone else. Your edits were saved as a new diagram, ${saved.id}.`);
    },
  };
}

/** Why the bucket cannot be used, and how to fix that. */
function RemoteOff({ status }: { status: Read<RemoteDiagramStatus> & { reload: () => void } }) {
  const { value, failure, reload } = status;
  return (
    <div className="flex flex-col items-start gap-2 text-xs">
      <FailureNotice failure={failure} />
      {value && (
        <div role="alert" className="rounded border border-warning bg-warning/10 px-2 py-1 break-words">
          Remote diagrams cannot be used: {value.message} <code className="text-muted">({value.reason})</code>
        </div>
      )}
      <Btn small type="button" onClick={reload}>
        Check again
      </Btn>
    </div>
  );
}
