import type { ReactNode, Ref } from "react";
import Btn from "../../Btn";
import PhiNotice from "../../PhiNotice";
import type { SharedDiagram, SharedDiagrams } from "../../api";
import { LazySharedBpmnEditor, LazySharedUmlEditor } from "./LazySharedEditors";
import type { SharedTarget } from "./sharedSaving";

/** The open editor: a new diagram of a type, or a stored one. */
export type Editing<T extends SharedDiagram = SharedDiagram> = { type: SharedDiagram["type"]; diagram?: T };

export type Place = "local" | "remote";

/** Which diagrams are shown; there is a choice only when a bucket is set. */
export interface PlaceChoice {
  place: Place;
  onplace: (place: Place) => void;
}

/** The Diagrams page around one space's list and chosen diagram. */
export default function DiagramsFrame({
  choice,
  editing,
  target,
  canCreate = true,
  onedit,
  finder,
  actions,
  area,
  contained = false,
  children,
}: {
  choice: PlaceChoice | null;
  editing: Editing | null;
  target: SharedTarget;
  canCreate?: boolean;
  onedit: (editing: Editing) => void;
  finder: ReactNode;
  /** More buttons for the header. */
  actions?: ReactNode;
  area?: Ref<HTMLElement>;
  /** Keep a full-screen editor inside this part of the page. */
  contained?: boolean;
  children: ReactNode;
}) {
  // An editor reads its diagram once, when it starts.
  const editorKey = editing?.diagram && `${editing.diagram.id} ${editing.diagram.revision}`;
  return (
    <main ref={area} className={`flex-1 min-w-0 flex flex-col overflow-hidden ${contained ? "[contain:layout]" : ""}`}>
      <header className="flex items-center gap-3 px-4 py-2 border-b border-edge bg-topbar">
        <h1 className="m-0 text-sm font-semibold">Diagrams</h1>
        {choice && <PlaceSwitch {...choice} disabled={editing !== null} />}
        <span className="flex-1" />
        <Btn small variant="cta" disabled={editing !== null || !canCreate} onClick={() => onedit({ type: "uml" })}>
          New diagram
        </Btn>
        {actions}
      </header>
      <PhiNotice className="px-4 py-1 border-b border-edge bg-sidebar" />
      {editing?.type === "diagram" ? (
        <div className="flex-1 min-h-0 overflow-y-auto">
          <LazySharedBpmnEditor key={editorKey} {...target} />
        </div>
      ) : (
        <div className="flex-1 min-h-0 flex">
          <aside className="w-80 shrink-0 min-h-0 flex flex-col gap-3 p-3 border-r border-edge">{finder}</aside>
          <section aria-label="Diagram" className="flex-1 min-w-0 overflow-y-auto p-4 flex flex-col gap-3">
            {children}
          </section>
        </div>
      )}
      {editing?.type === "uml" && (
        <LazySharedUmlEditor key={editorKey} {...target} onbpmn={() => onedit({ type: "diagram" })} />
      )}
    </main>
  );
}

const PLACES: Array<[Place, string]> = [
  ["local", "Local"],
  ["remote", "Remote"],
];

function PlaceSwitch({ place, onplace, disabled }: PlaceChoice & { disabled: boolean }) {
  return (
    <div role="group" aria-label="Where the diagrams are" className="flex gap-1">
      {PLACES.map(([value, label]) => (
        <Btn
          key={value}
          small
          variant={value === place ? "accent-outline" : undefined}
          aria-pressed={value === place}
          disabled={disabled}
          onClick={() => onplace(value)}
        >
          {label}
        </Btn>
      ))}
    </div>
  );
}

export function UnusableFiles({ files }: { files: SharedDiagrams["unreadable"] }) {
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

/** What a diagram has besides its drawing. */
export function DiagramDetails({ diagram }: { diagram: SharedDiagram }) {
  return (
    <>
      {diagram.description && <p className="m-0 text-xs whitespace-pre-wrap break-words">{diagram.description}</p>}
      {diagram.tags.length > 0 && <p className="m-0 text-[11px] text-muted break-words">{diagram.tags.join(", ")}</p>}
    </>
  );
}

/** A question in place of the button that asks it. */
export function Ask({
  question,
  confirm,
  busy,
  danger = false,
  onconfirm,
  oncancel,
}: {
  question: string;
  confirm: string;
  busy: boolean;
  danger?: boolean;
  onconfirm: () => void;
  oncancel: () => void;
}) {
  return (
    <>
      <span className={danger ? "text-warning" : undefined}>{question}</span>
      <Btn small variant={danger ? "danger-outline" : "accent-outline"} disabled={busy} onClick={onconfirm}>
        {confirm}
      </Btn>
      <Btn small onClick={oncancel}>
        Cancel
      </Btn>
    </>
  );
}
