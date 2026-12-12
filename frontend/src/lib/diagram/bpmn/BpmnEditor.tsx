// The BPMN 2.0 editor (UC-01, UC-02, UC-04, UC-05): the design's
// DiagramEditor. It is only ever loaded through LazyBpmnEditor, so the
// Modeler, auto-layout and staging stay in their own chunk. The daemon is the authority on validity: a save sends the
// Modeler's XML as a plain string, and every refusal leaves the canvas, and
// so the draft, as it was. bpmn-js renders its own bpmn.io watermark; its
// licence requires it to stay visible, so nothing here styles or overlaps it.
import { useEffect, useRef, useState, type RefObject } from "react";
import Modeler from "bpmn-js/lib/Modeler";
import "bpmn-js/dist/assets/diagram-js.css";
import "bpmn-js/dist/assets/bpmn-js.css";
import "bpmn-js/dist/assets/bpmn-font/css/bpmn-embedded.css";
import Btn from "../../Btn";
import { validateInboxDiagram, type InboxNote, type NoteWriteOutcome } from "../../api";
import { FULLSCREEN_CLASS, FullscreenToggle, refit, useCanvasFullscreen } from "./canvasFullscreen";
import { download, fileName, sanitizeSvg } from "./exportDiagram";
import FailureNotice from "./FailureNotice";
import { importDiagram, type ImportFailure, type ImportSteps } from "./importDiagram";
import { NEW_DIAGRAM_XML } from "./newDiagram";
import { useNoteWrite, type NoteWrite } from "./noteWrites";
import { clientFailure, describeFailure, describeRefusal, type Failure } from "./refusals";
import SensitiveConfirm from "./SensitiveConfirm";
import { hasLayout, layout, stage } from "./staging";

/** Props of the BPMN editor. */
export interface BpmnEditorProps {
  draftId: string;
  /** The saved note being edited; absent for a new diagram. */
  note?: InboxNote;
  /** The item's list hash, for adding a new diagram. */
  listHash: string;
  /** The server's list after a save. The parent closes or re-keys the editor. */
  onsaved: (notes: InboxNote[], listHash: string) => void;
  onclose: () => void;
  /** Flush anything unsaved before the list changes shape. */
  beforeSave?: () => Promise<void>;
}

const DIAGRAM_TYPE = "diagram";

/** A save the daemon refused as stale: what the note (or list) now is. */
interface Conflict {
  current: InboxNote | null;
  /** What a retry is checked against: the note's or the list's new hash. */
  against: string;
}

function fit(modeler: Modeler, container: HTMLElement): void {
  if (container.clientWidth === 0 || container.clientHeight === 0) return;
  modeler.get<{ zoom(level: string): void }>("canvas").zoom("fit-viewport");
}

const messageOf = (err: unknown) => (err instanceof Error ? err.message : String(err));

/** A Modeler on `host` with `xml` imported once at mount; `dirty` turns on
 *  with the first edit. */
function useModeler(host: RefObject<HTMLDivElement | null>, xml: string) {
  const modeler = useRef<Modeler | null>(null);
  const [dirty, setDirty] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const container = host.current;
    if (!container) return;
    const m = new Modeler({ container });
    modeler.current = m;
    m.on<{ trigger?: string }>("commandStack.changed", (e) => {
      if (e.trigger !== "clear") setDirty(true);
    });
    m.importXML(xml)
      .then(() => fit(m, container))
      .catch((err: unknown) => setError(messageOf(err)));
    return () => {
      m.destroy();
      modeler.current = null;
    };
    // The canvas owns the diagram after mount; a new note re-keys the editor.
  }, []);

  /** Replace the canvas with `next`, as an unsaved change when `asEdit`. */
  const load = async (next: string, asEdit: boolean) => {
    const m = modeler.current;
    if (!m) return;
    await m.importXML(next);
    setDirty(asEdit);
  };

  return { modeler, dirty, setDirty, error, load };
}

function writeFor(
  draftId: string,
  note: InboxNote | undefined,
  title: string,
  body: string,
  against: string,
): NoteWrite {
  return note
    ? { kind: "update", draftId, noteId: note.id, patch: { title, body }, expectedHash: against }
    : { kind: "add", draftId, note: { type: DIAGRAM_TYPE, title, body }, expectedListHash: against };
}

function ConflictNotice({
  conflict,
  isNew,
  busy,
  onkeep,
  ontheirs,
}: {
  conflict: Conflict;
  isNew: boolean;
  busy: boolean;
  onkeep: () => void;
  ontheirs: (current: InboxNote) => void;
}) {
  const { current } = conflict;
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-2 rounded border border-warning bg-warning/10 px-2 py-1 text-xs"
    >
      <span className="flex-1">
        {isNew ? "The notes changed since you opened them." : "This diagram changed since you opened it."}
      </span>
      {current && (
        <Btn small onClick={() => ontheirs(current)}>
          Load theirs
        </Btn>
      )}
      <Btn small variant="accent-outline" disabled={busy} onClick={onkeep}>
        Keep mine
      </Btn>
    </div>
  );
}

/** Close at once, or ask first when there are unsaved changes. */
function CloseControl({ dirty, onclose }: { dirty: boolean; onclose: () => void }) {
  const [asking, setAsking] = useState(false);
  if (!asking) {
    return (
      <Btn small onClick={() => (dirty ? setAsking(true) : onclose())}>
        Close editor
      </Btn>
    );
  }
  return (
    <>
      <Btn small variant="danger-outline" onClick={onclose}>
        Discard changes
      </Btn>
      <Btn small onClick={() => setAsking(false)}>
        Keep editing
      </Btn>
    </>
  );
}

type Canvas = ReturnType<typeof useModeler>;

const importSteps = (draftId: string, noteId?: string): ImportSteps => ({
  dryRun: (xml) => validateInboxDiagram(draftId, xml, noteId),
  hasLayout,
  layout,
  stage,
});

const importFailure = (f: ImportFailure): Failure =>
  f.refusal ? describeRefusal(f.refusal) : clientFailure(f.code, f.message);

/** Import into the unsaved draft, and export the canvas. An import is only
 *  swapped in after its staged XML passed the dry-run; anything else leaves
 *  the canvas as it was. */
function useTransfer(canvas: Canvas, draftId: string, noteId: string | undefined, title: string) {
  const [failure, setFailure] = useState<Failure | null>(null);
  const [busy, setBusy] = useState(false);

  const attempt = async (work: () => Promise<Failure | null>) => {
    setBusy(true);
    setFailure(null);
    try {
      setFailure(await work());
    } catch (err) {
      setFailure(describeFailure(err));
    } finally {
      setBusy(false);
    }
  };

  const importFile = (file: File) =>
    attempt(async () => {
      const result = await importDiagram(new Uint8Array(await file.arrayBuffer()), importSteps(draftId, noteId));
      if (result.kind === "refused") return importFailure(result.failure);
      await canvas.load(result.xml, true);
      return null;
    });

  const exportAs = (kind: "bpmn" | "svg") =>
    attempt(async () => {
      const m = canvas.modeler.current;
      if (!m) return null;
      if (kind === "bpmn") download(fileName(title, "bpmn"), (await m.saveXML({ format: true })).xml ?? "", "application/xml");
      else download(fileName(title, "svg"), sanitizeSvg((await m.saveSVG()).svg), "image/svg+xml");
      return null;
    });

  return { failure, busy, importFile, exportAs, clear: () => setFailure(null) };
}

type Transfer = ReturnType<typeof useTransfer>;

function TransferControls({ transfer, onstart }: { transfer: Transfer; onstart: () => void }) {
  const input = useRef<HTMLInputElement>(null);
  const start = (work: () => Promise<void>) => {
    onstart();
    void work();
  };
  return (
    <>
      <input
        ref={input}
        type="file"
        accept=".bpmn,.xml,application/xml,text/xml"
        aria-label="Import .bpmn file"
        className="hidden"
        onChange={(e) => {
          const file = e.currentTarget.files?.[0];
          e.currentTarget.value = "";
          if (file) start(() => transfer.importFile(file));
        }}
      />
      <Btn small disabled={transfer.busy} onClick={() => input.current?.click()}>
        Import .bpmn
      </Btn>
      <Btn small disabled={transfer.busy} onClick={() => start(() => transfer.exportAs("bpmn"))}>
        Export .bpmn
      </Btn>
      <Btn small disabled={transfer.busy} onClick={() => start(() => transfer.exportAs("svg"))}>
        Export SVG
      </Btn>
    </>
  );
}

/** Saving the canvas as a new or replaced `diagram` note: conflicts, the
 *  sensitive-content confirmation and refusals, all leaving the canvas be. */
function useDiagramSave(props: BpmnEditorProps, canvas: Canvas, title: string, setTitle: (t: string) => void) {
  const { draftId, note, listHash, onsaved, beforeSave } = props;
  const writer = useNoteWrite();
  const [noteHash, setNoteHash] = useState(note?.hash ?? "");
  const [conflict, setConflict] = useState<Conflict | null>(null);

  const settle = (out: NoteWriteOutcome | null) => {
    if (!out) return;
    if (out.kind === "conflict") {
      setConflict({ current: out.current, against: note ? (out.current?.hash ?? noteHash) : out.listHash });
      return;
    }
    setConflict(null);
    canvas.setDirty(false);
    const saved = note && out.notes.find((n) => n.id === note.id);
    if (saved) setNoteHash(saved.hash);
    onsaved(out.notes, out.listHash);
  };

  const save = async (against = note ? noteHash : listHash) => {
    const m = canvas.modeler.current;
    if (!m) return;
    setConflict(null);
    const { xml } = await m.saveXML({ format: true });
    if (!note) await beforeSave?.();
    settle(await writer.send(writeFor(draftId, note, title.trim(), xml ?? "", against)));
  };

  const loadTheirs = async (current: InboxNote) => {
    await canvas.load(current.body, false);
    setTitle(current.title);
    setNoteHash(current.hash);
    setConflict(null);
  };

  return { writer, conflict, settle, save, loadTheirs };
}

type DiagramSave = ReturnType<typeof useDiagramSave>;

/** What the last save attempt left to say: a conflict, a sensitive hit
 *  waiting for the operator, or a refusal. */
function SaveNotices({ saving, isNew }: { saving: DiagramSave; isNew: boolean }) {
  const { writer, conflict } = saving;
  return (
    <>
      {conflict && (
        <ConflictNotice
          conflict={conflict}
          isNew={isNew}
          busy={writer.busy}
          onkeep={() => void saving.save(conflict.against)}
          ontheirs={(current) => void saving.loadTheirs(current)}
        />
      )}
      {writer.pending ? (
        <SensitiveConfirm
          pending={writer.pending}
          failure={writer.failure}
          busy={writer.busy}
          onconfirm={() => void writer.confirm().then(saving.settle)}
          oncancel={writer.cancel}
        />
      ) : (
        <FailureNotice failure={writer.failure} />
      )}
    </>
  );
}

export default function BpmnEditor(props: BpmnEditorProps) {
  const { note, onclose } = props;
  const host = useRef<HTMLDivElement>(null);
  const canvas = useModeler(host, note?.body ?? NEW_DIAGRAM_XML);
  const [title, setTitle] = useState(note?.title ?? "Diagram");
  const saving = useDiagramSave(props, canvas, title, setTitle);
  const transfer = useTransfer(canvas, props.draftId, note?.id, title);
  const changed = canvas.dirty || (note !== undefined && title !== note.title);
  const screen = useCanvasFullscreen(() => refit(canvas.modeler.current, host.current));

  return (
    <section
      aria-label={`Diagram editor: ${title.trim() || "untitled"}`}
      data-fullscreen={screen.full}
      className={`flex flex-col gap-2 ${screen.full ? FULLSCREEN_CLASS : "border-b border-edge px-4 py-3"}`}
    >
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span className="px-1 rounded border border-edge text-muted">Diagram</span>
        <input
          aria-label="Diagram title"
          className="h-7 flex-1 min-w-32 rounded-md border border-edge bg-surface px-2 font-semibold"
          value={title}
          maxLength={120}
          onChange={(e) => setTitle(e.currentTarget.value)}
        />
        <Btn
          small
          variant="accent-outline"
          disabled={!changed || saving.writer.busy || transfer.busy || !title.trim()}
          onClick={() => {
            transfer.clear();
            void saving.save();
          }}
        >
          Save diagram
        </Btn>
        <TransferControls transfer={transfer} onstart={saving.writer.clear} />
        <FullscreenToggle full={screen.full} ontoggle={screen.toggle} />
        <CloseControl dirty={changed} onclose={onclose} />
      </div>
      <div
        ref={host}
        className={`relative w-full overflow-hidden rounded-md border border-edge bg-white ${screen.full ? "flex-1 min-h-0" : "h-[480px]"}`}
      />
      {changed && <span className="text-[11px] text-muted">Unsaved changes</span>}
      {canvas.error && (
        <p role="alert" className="m-0 text-xs text-danger">
          This diagram could not be opened: {canvas.error}
        </p>
      )}
      <SaveNotices saving={saving} isNew={!note} />
      <FailureNotice failure={transfer.failure} />
    </section>
  );
}
