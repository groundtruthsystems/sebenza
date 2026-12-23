import { useState } from "react";
import { createLibraryComponent, type DiagramLibrary, type LibraryComponent } from "../api";
import Btn from "../Btn";
import ComponentForm, { ReplacedValues } from "./ComponentForm";
import {
  componentStatus,
  copiedValues,
  draftOfNode,
  isSavable,
  linkedEntry,
  replacedValues,
  sameNameElsewhere,
  typeLabel,
} from "./library";
import type { GraphNode } from "./model";
import { useLibraryWrite } from "./useLibraryWrite";

type Change = (patch: Partial<Omit<GraphNode, "id">>) => void;

interface Props {
  node: GraphNode;
  library: DiagramLibrary | null;
  /** Left out where the diagram is only shown. */
  onChange?: Change;
}

/** How the selected element stands to the component library. */
export default function ComponentSection({ node, library, onChange }: Props) {
  const status = componentStatus(node, library);
  const entry = linkedEntry(node, library);
  const savable = !!onChange && isSavable(node.shape) && (!node.component || status === "unlinked");
  if (!status && !savable) return null;
  return (
    <section aria-label="Component library link" className="flex flex-col gap-2 border-t border-edge pt-2 text-[11px]">
      {status === "current" && <p className="m-0 text-muted">Linked to the library: {entry?.name}</p>}
      {status === "update" && entry && <Update node={node} entry={entry} onChange={onChange} />}
      {status === "unlinked" && <p className="m-0 text-muted">Its library component was deleted. This copy keeps its values.</p>}
      {status === "unavailable" && <p className="m-0 text-warning">Its library component cannot be read. This copy keeps its values.</p>}
      {savable && <SaveToLibrary node={node} library={library} onChange={onChange!} />}
    </section>
  );
}

function Update({ node, entry, onChange }: { node: GraphNode; entry: LibraryComponent; onChange?: Change }) {
  const { id, valuesRevision } = entry;
  return (
    <>
      <p className="m-0 font-semibold text-warning">The library component changed.</p>
      <ReplacedValues values={replacedValues(node, entry)} />
      {onChange && (
        <div className="flex flex-wrap gap-2">
          <Btn small variant="accent-outline" onClick={() => onChange(copiedValues(entry))}>
            Accept update
          </Btn>
          <Btn small onClick={() => onChange({ component: { id, valuesRevision } })}>
            Keep this copy
          </Btn>
        </div>
      )}
    </>
  );
}

function SaveToLibrary({ node, library, onChange }: { node: GraphNode; library: DiagramLibrary | null; onChange: Change }) {
  const [open, setOpen] = useState(false);
  const writer = useLibraryWrite<LibraryComponent>();
  if (!open) {
    return (
      <Btn small onClick={() => setOpen(true)}>
        Save to library
      </Btn>
    );
  }
  const link = (entry: LibraryComponent) => onChange(copiedValues(entry));
  const saved = (out: { value: LibraryComponent } | null) => out && link(out.value);
  const existing = writer.refusal?.code === "name_taken" ? writer.refusal.existing : undefined;

  return (
    <ComponentForm
      title="Save to library"
      umlType={node.shape}
      start={draftOfNode(node)}
      writer={writer}
      onsave={(input) => void writer.send((confirmed) => createLibraryComponent(confirmed ? { ...input, confirmSensitive: true } : input)).then(saved)}
      onconfirm={() => void writer.confirm().then(saved)}
      oncancel={() => {
        writer.clear();
        setOpen(false);
      }}
      hint={(draft) => {
        const other = sameNameElsewhere(library?.entries ?? [], node.shape, draft.name);
        return (
          other && (
            <p className="m-0 text-muted">
              “{other.name}” is already the name of a library {typeLabel(other.umlType).toLowerCase()}.
            </p>
          )
        );
      }}
      problem={existing && <NameTaken node={node} existing={existing} onuse={() => link(existing)} />}
    />
  );
}

function NameTaken({ node, existing, onuse }: { node: GraphNode; existing: LibraryComponent; onuse: () => void }) {
  return (
    <div role="alert" className="flex flex-col gap-2 rounded border border-warning bg-warning/10 p-2">
      <p className="m-0">
        The library already has “{existing.name}”. Choose another name, or use that component, which changes this element:
      </p>
      <ReplacedValues values={replacedValues(node, existing)} />
      <div>
        <Btn small type="button" variant="accent-outline" onClick={onuse}>
          Use existing
        </Btn>
      </div>
    </div>
  );
}
