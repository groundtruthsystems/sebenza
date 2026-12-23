import { useState } from "react";
import BaseDialog from "../../BaseDialog";
import Btn from "../../Btn";
import type { InboxNote, NoteWriteOutcome, SharedDiagram } from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import { useNoteWrite } from "../bpmn/noteWrites";
import SensitiveConfirm from "../bpmn/SensitiveConfirm";
import { MAX_TITLE } from "./details";
import { LabelledInput } from "./DetailsFields";
import DiagramFinder from "./DiagramFinder";
import SharedPreview from "./SharedPreview";
import { useSharedDiagram, useSharedDiagrams } from "./useSharedDiagrams";

/**
 * Chooses a shared diagram and adds a copy of it as the item's last note. A
 * refusal leaves the picker as it is, so the operator can import again.
 */
export default function ImportPicker({
  draftId,
  listHash,
  beforeAdd,
  onimported,
  onstale,
  onclose,
}: {
  draftId: string;
  listHash: string;
  /** Flush anything unsaved before the list changes shape. */
  beforeAdd?: () => Promise<void>;
  onimported: (notes: InboxNote[], listHash: string) => void;
  /** The list moved underneath us: the parent should reload it. */
  onstale?: () => void;
  onclose: () => void;
}) {
  const list = useSharedDiagrams();
  const [chosen, setChosen] = useState<string | null>(null);
  const one = useSharedDiagram(chosen);
  /** The title typed for the note; until then it is the diagram's. */
  const [typed, setTyped] = useState<string | null>(null);
  const [stale, setStale] = useState(false);
  const [flushing, setFlushing] = useState(false);
  const writer = useNoteWrite();
  const busy = flushing || writer.busy;
  const title = typed ?? one.value?.title ?? "";

  /** What was asked or refused was about another diagram or title. */
  const forget = () => {
    writer.cancel();
    writer.clear();
    setStale(false);
  };

  const settle = (out: NoteWriteOutcome | null) => {
    if (!out) return;
    if (out.kind === "ok") {
      onimported(out.notes, out.listHash);
      return;
    }
    writer.cancel();
    setStale(true);
    onstale?.();
  };

  const add = async ({ type, body }: SharedDiagram) => {
    forget();
    setFlushing(true);
    try {
      await beforeAdd?.();
    } finally {
      setFlushing(false);
    }
    const note = { type, title: title.trim(), body };
    settle(await writer.send({ kind: "add", draftId, note, expectedListHash: listHash }));
  };

  return (
    <BaseDialog onclose={onclose} maxWidth="960px">
      <section aria-label="Import diagram" className="flex flex-col gap-3 text-xs">
        <h2 className="m-0 text-sm font-semibold">Import diagram</h2>
        <p className="m-0 text-muted">Adds a copy as the last note. Later changes to either one leave the other alone.</p>
        <div className="flex gap-4 h-[60vh] min-h-0">
          <div className="w-72 shrink-0 min-h-0 flex flex-col">
            <DiagramFinder
              list={list.value}
              failure={list.failure}
              chosen={chosen}
              onchoose={(id) => {
                forget();
                setTyped(null);
                setChosen(id);
              }}
              onretry={list.reload}
            />
          </div>
          <div className="flex-1 min-w-0 overflow-y-auto flex flex-col gap-3">
            {chosen === null && <p className="m-0 text-muted">Choose a diagram to see it.</p>}
            {chosen !== null && !one.value && !one.failure && <p className="m-0 text-muted">Loading diagram…</p>}
            <FailureNotice failure={one.failure} />
            {one.value && (
              <>
                <LabelledInput label="Title of the new note">
                  <input
                    className="h-7 rounded-md border border-edge bg-surface px-2 text-xs text-primary"
                    value={title}
                    maxLength={MAX_TITLE}
                    disabled={busy}
                    onChange={(e) => {
                      forget();
                      setTyped(e.currentTarget.value);
                    }}
                  />
                </LabelledInput>
                <SharedPreview diagram={one.value} />
              </>
            )}
          </div>
        </div>
        {stale && (
          <p role="alert" className="m-0 text-danger">
            The notes changed since you opened them, so nothing was added. They were reloaded: import again.
          </p>
        )}
        {writer.pending ? (
          <SensitiveConfirm
            pending={writer.pending}
            failure={writer.failure}
            busy={busy}
            onconfirm={() => void writer.confirm().then(settle)}
            oncancel={forget}
          />
        ) : (
          <FailureNotice failure={writer.failure} />
        )}
        <div className="flex justify-end gap-2">
          <Btn small type="button" onClick={onclose}>
            Close
          </Btn>
          <Btn
            small
            type="button"
            variant="cta"
            disabled={busy || !one.value || !title.trim()}
            onClick={() => one.value && void add(one.value)}
          >
            Import
          </Btn>
        </div>
      </section>
    </BaseDialog>
  );
}
