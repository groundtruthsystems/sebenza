import { useState, type DragEvent } from "react";
import { deleteLibraryComponent, updateLibraryComponent, type DiagramLibrary, type LibraryComponent } from "../api";
import Btn from "../Btn";
import FailureNotice from "./bpmn/FailureNotice";
import ComponentForm from "./ComponentForm";
import { inputClass } from "./Inspector";
import { draftOfEntry, placedShape, searchLibrary, typeLabel } from "./library";
import type { UmlKind } from "./uml";
import { reloadDiagramLibrary } from "./useDiagramLibrary";
import { useLibraryWrite } from "./useLibraryWrite";

/** The drag data that names a component. */
export const COMPONENT_DRAG = "application/x-sebenza-component";

interface Props {
  kind: UmlKind;
  library: DiagramLibrary | null;
  failed: boolean;
  onPlace(entry: LibraryComponent): void;
}

/** The shared component library beside the canvas: search, place, edit, delete. */
export default function LibraryPanel({ kind, library, failed, onPlace }: Props) {
  const [query, setQuery] = useState("");
  const entries = library?.entries ?? [];
  const fits = entries.filter((e) => placedShape(kind, e.umlType));
  const found = searchLibrary(fits, query);
  const elsewhere = entries.length - fits.length;

  return (
    <aside aria-label="Component library" className="w-60 shrink-0 flex flex-col gap-2 border-r border-edge bg-sidebar p-3 overflow-y-auto text-xs">
      <div className="flex items-center gap-2">
        <h3 className="m-0 flex-1 text-xs font-semibold">Library</h3>
        <Btn small onClick={() => void reloadDiagramLibrary()}>
          Reload
        </Btn>
      </div>
      <input
        type="search"
        aria-label="Search the library"
        placeholder="Name, tag or type"
        className={inputClass}
        value={query}
        onChange={(e) => setQuery(e.target.value)}
      />
      {failed && (
        <div role="status" className="flex flex-col gap-2 text-warning">
          The library could not be loaded. You can keep drawing and save the diagram.
          <span>
            <Btn small onClick={() => void reloadDiagramLibrary()}>
              Try again
            </Btn>
          </span>
        </div>
      )}
      {!library && !failed && <p className="m-0 text-muted">Loading…</p>}
      {library && !found.length && (
        <p className="m-0 text-muted">
          {fits.length ? "Nothing matches." : "Nothing here yet. Select an element and choose “Save to library” to reuse it."}
        </p>
      )}
      <ul className="m-0 p-0 list-none flex flex-col gap-2">
        {found.map((e) => (
          <Entry key={e.id} entry={e} onPlace={() => onPlace(e)} />
        ))}
      </ul>
      {elsewhere > 0 && (
        <p className="m-0 text-[11px] text-muted">
          {elsewhere} more can be placed only on {kind === "activity" ? "a deployment" : "an activity"} diagram.
        </p>
      )}
      {!!library?.unreadable.length && <Unreadable files={library.unreadable} />}
    </aside>
  );
}

function Unreadable({ files }: { files: DiagramLibrary["unreadable"] }) {
  return (
    <div className="text-[11px] text-warning break-words">
      Library files that cannot be read:
      <ul className="m-0 pl-4">
        {files.map((f) => (
          <li key={f.id}>
            {f.id}: {f.reason}
          </li>
        ))}
      </ul>
    </div>
  );
}

function Entry({ entry, onPlace }: { entry: LibraryComponent; onPlace: () => void }) {
  const [mode, setMode] = useState<"shown" | "edit" | "delete">("shown");
  const close = () => setMode("shown");
  if (mode === "edit") {
    return (
      <li>
        <EditEntry entry={entry} onclose={close} />
      </li>
    );
  }
  const drag = (e: DragEvent) => {
    e.dataTransfer.setData(COMPONENT_DRAG, entry.id);
    e.dataTransfer.effectAllowed = "copy";
  };
  return (
    <li className="flex flex-col gap-1 rounded border border-edge bg-surface p-2">
      <button
        type="button"
        draggable
        onDragStart={drag}
        onClick={onPlace}
        aria-label={`Place ${entry.name}, ${typeLabel(entry.umlType)}`}
        title={entry.description || "Click, or drag onto the diagram"}
        className="text-left cursor-grab hover:text-accent break-words"
      >
        <span className="block font-semibold">{entry.name}</span>
        <span className="block text-[11px] text-muted">
          {typeLabel(entry.umlType)}
          {entry.stereotype && ` «${entry.stereotype}»`}
        </span>
        {entry.tags.length > 0 && <span className="block text-[11px] text-muted">{entry.tags.join(" · ")}</span>}
        {entry.duplicateName && <span className="block text-[11px] text-warning">Another component has this name</span>}
      </button>
      {mode === "delete" ? (
        <DeleteEntry entry={entry} onclose={close} />
      ) : (
        <div className="flex gap-2">
          <Btn small aria-label={`Edit ${entry.name}`} onClick={() => setMode("edit")}>
            Edit
          </Btn>
          <Btn small aria-label={`Delete ${entry.name}`} onClick={() => setMode("delete")}>
            Delete
          </Btn>
        </div>
      )}
    </li>
  );
}

function EditEntry({ entry, onclose }: { entry: LibraryComponent; onclose: () => void }) {
  /** The version being edited: a refused stale edit starts again from theirs. */
  const [base, setBase] = useState(entry);
  const [reloaded, setReloaded] = useState(false);
  const writer = useLibraryWrite<LibraryComponent>();
  const current = writer.refusal?.code === "stale_revision" ? writer.refusal.current : undefined;
  if (current && current.revision !== base.revision) {
    setBase(current);
    setReloaded(true);
  }
  const closeIfSaved = (out: unknown) => {
    if (out) onclose();
  };
  return (
    <ComponentForm
      key={base.revision}
      title={`Edit ${entry.name}`}
      umlType={base.umlType}
      start={draftOfEntry(base)}
      writer={writer}
      onsave={(input) => {
        setReloaded(false);
        const write = (confirmed: boolean) => updateLibraryComponent(base.id, confirmed ? { ...input, confirmSensitive: true } : input, base.revision);
        void writer.send(write).then(closeIfSaved);
      }}
      onconfirm={() => void writer.confirm().then(closeIfSaved)}
      oncancel={onclose}
      problem={
        reloaded && (
          <p role="alert" className="m-0 text-[11px] text-warning">
            This component changed since you opened it. These are its values now; make your change again.
          </p>
        )
      }
    />
  );
}

function DeleteEntry({ entry, onclose }: { entry: LibraryComponent; onclose: () => void }) {
  const writer = useLibraryWrite<void>();
  return (
    <div className="flex flex-col gap-2 text-[11px]">
      <p className="m-0">Delete it from the library? Copies on diagrams stay, no longer linked.</p>
      <FailureNotice failure={writer.failure} />
      <div className="flex flex-wrap gap-2">
        <Btn small variant="danger-outline" disabled={writer.busy} onClick={() => void writer.send(() => deleteLibraryComponent(entry.id, entry.revision)).then((out) => out && onclose())}>
          Delete component
        </Btn>
        <Btn small disabled={writer.busy} onClick={onclose}>
          Cancel
        </Btn>
      </div>
    </div>
  );
}
