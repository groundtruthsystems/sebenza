import { useEffect, useState } from "react";
import Btn from "../../Btn";
import NavRail from "../../NavRail";
import PhiNotice from "../../PhiNotice";
import {
  createSharedDiagram,
  deleteSharedDiagram,
  fetchProjects,
  type SharedDiagram,
  type SharedDiagrams,
} from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import { copyTitle, TYPE_LABELS } from "./details";
import DiagramFinder from "./DiagramFinder";
import { LazySharedBpmnEditor, LazySharedUmlEditor } from "./LazySharedEditors";
import SharedPreview from "./SharedPreview";
import { useSharedDiagram, useSharedDiagrams } from "./useSharedDiagrams";
import { useSharedWrite } from "./useSharedWrite";
import WriteNotices from "./WriteNotices";

/** The open editor: a new diagram of a type, or a stored one. */
type Editing = { type: SharedDiagram["type"]; diagram?: SharedDiagram };

/** `/inbox/diagrams`: the shared diagrams, kept outside any inbox item. */
export default function SharedDiagramsPage() {
  const list = useSharedDiagrams();
  const [chosen, setChosen] = useState<string | null>(null);
  const one = useSharedDiagram(chosen);
  const [editing, setEditing] = useState<Editing | null>(null);
  const projectBase = useProjectBase();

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
    <div className="h-dvh flex bg-surface text-primary">
      <NavRail active="diagrams" projectBase={projectBase} />
      <main className="flex-1 min-w-0 flex flex-col overflow-hidden">
        <header className="flex items-center gap-3 px-4 py-2 border-b border-edge bg-topbar">
          <h1 className="m-0 flex-1 text-sm font-semibold">Diagrams</h1>
          <Btn small variant="cta" disabled={editing !== null} onClick={() => setEditing({ type: "uml" })}>
            New diagram
          </Btn>
        </header>
        <PhiNotice className="px-4 py-1 border-b border-edge bg-sidebar" />
        {editing?.type === "diagram" ? (
          <div className="flex-1 min-h-0 overflow-y-auto">
            <LazySharedBpmnEditor {...target} />
          </div>
        ) : (
          <div className="flex-1 min-h-0 flex">
            <aside className="w-80 shrink-0 min-h-0 flex flex-col gap-3 p-3 border-r border-edge">
              <DiagramFinder
                list={list.value}
                failure={list.failure}
                chosen={chosen}
                onchoose={setChosen}
                onretry={list.reload}
              />
              <UnusableFiles files={list.value?.unreadable ?? []} />
            </aside>
            <section aria-label="Diagram" className="flex-1 min-w-0 overflow-y-auto p-4 flex flex-col gap-3">
              {chosen === null && <p className="m-0 text-xs text-muted">Choose a diagram to see it.</p>}
              {chosen !== null && !one.value && !one.failure && <p className="m-0 text-xs text-muted">Loading diagram…</p>}
              <FailureNotice failure={one.failure} />
              {one.value && (
                <ChosenDiagram
                  key={one.value.id}
                  diagram={one.value}
                  onedit={(diagram) => setEditing({ type: diagram.type, diagram })}
                  onduplicated={(copy) => {
                    show(copy.id);
                    setEditing({ type: copy.type, diagram: copy });
                  }}
                  ondeleted={() => show(null)}
                  onstale={() => show(chosen)}
                />
              )}
            </section>
          </div>
        )}
        {editing?.type === "uml" && (
          <LazySharedUmlEditor {...target} onbpmn={() => setEditing({ type: "diagram" })} />
        )}
      </main>
    </div>
  );
}

/** As in the inbox: Worktrees points at the first registered project. */
function useProjectBase(): string {
  const [base, setBase] = useState("");
  useEffect(() => {
    void fetchProjects()
      .then((all) => setBase(all[0]?.prefix ? `/${all[0].prefix}` : ""))
      .catch(() => setBase(""));
  }, []);
  return base;
}

function UnusableFiles({ files }: { files: SharedDiagrams["unreadable"] }) {
  if (files.length === 0) return null;
  return (
    <section aria-label="Unusable files" className="text-[11px] text-muted">
      <h2 className="m-0 text-[11px] font-semibold text-warning">Files that cannot be used</h2>
      <ul className="m-0 pl-4 break-words">
        {files.map((f) => (
          <li key={f.id}>
            {f.id} {f.reason}
          </li>
        ))}
      </ul>
    </section>
  );
}

function ChosenDiagram({
  diagram,
  onedit,
  onduplicated,
  ondeleted,
  onstale,
}: {
  diagram: SharedDiagram;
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
          <>
            <span className="text-warning">Delete it? Imported copies stay.</span>
            <Btn small variant="danger-outline" disabled={busy} onClick={() => void remove()}>
              Confirm delete
            </Btn>
            <Btn small onClick={() => setAsking(false)}>
              Cancel
            </Btn>
          </>
        ) : (
          <Btn small variant="danger-outline" disabled={busy} onClick={() => setAsking(true)}>
            Delete
          </Btn>
        )}
      </div>
      {diagram.description && <p className="m-0 text-xs whitespace-pre-wrap break-words">{diagram.description}</p>}
      {diagram.tags.length > 0 && <p className="m-0 text-[11px] text-muted break-words">{diagram.tags.join(", ")}</p>}
      <WriteNotices writer={copier} onconfirm={() => void copier.confirm().then(duplicated)} />
      <FailureNotice failure={remover.failure} />
      <SharedPreview diagram={diagram} expandable />
    </>
  );
}
