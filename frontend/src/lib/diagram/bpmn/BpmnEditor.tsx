// The BPMN 2.0 editor (UC-01, UC-02, UC-04, UC-05): the design's
// DiagramEditor. The default export saves to a note; BpmnCanvasEditor saves
// wherever its DiagramSave does. Both are only ever loaded through a lazy
// wrapper, so the Modeler, auto-layout and staging stay in their own chunk.
// The daemon is the authority on validity: a save sends the
// Modeler's XML as a plain string, and every refusal leaves the canvas, and
// so the draft, as it was. bpmn-js renders its own bpmn.io watermark; its
// licence requires it to stay visible, so nothing here styles or overlaps it.
import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import Modeler from "bpmn-js/lib/Modeler";
import "bpmn-js/dist/assets/diagram-js.css";
import "bpmn-js/dist/assets/bpmn-js.css";
import "bpmn-js/dist/assets/bpmn-font/css/bpmn-embedded.css";
import Btn from "../../Btn";
import { validateInboxDiagram, type DiagramCheck } from "../../api";
import { CANVAS_CLASS, FULLSCREEN_CLASS, FullscreenToggle, refit, useCanvasFullscreen } from "./canvasFullscreen";
import { download, fileName, sanitizeSvg } from "./exportDiagram";
import FailureNotice from "./FailureNotice";
import { importDiagram, type ImportFailure, type ImportSteps } from "./importDiagram";
import { NEW_DIAGRAM_XML } from "./newDiagram";
import { SaveNotices, useNoteSave, type NoteTarget } from "./noteSaving";
import { clientFailure, describeFailure, describeRefusal, type Failure } from "./refusals";
import { hasLayout, layout, stage } from "./staging";

/** Props of the BPMN editor. */
export interface BpmnEditorProps extends NoteTarget {
  onclose: () => void;
}

/** What the editor lets a {@link DiagramSave} do from its notices. */
export interface CanvasActions {
  /** Save the canvas again, over `against`. */
  keep: (against: string) => void;
  /** Replace the title and the canvas with what is stored now. */
  load: (title: string, xml: string) => void;
  /** A save the operator confirmed was stored. */
  stored: () => void;
}

/** Where the canvas is saved to, and what is saved beside it. */
export interface DiagramSave {
  busy: boolean;
  /** Something beside the title and the canvas has unsaved changes. */
  changed: boolean;
  /** Told when unsaved changes appear or are gone. */
  onunsaved?: (isUnsaved: boolean) => void;
  /** The inputs for it, shown under the title. */
  fields?: ReactNode;
  clear: () => void;
  /** Save, over `against` when given; whether it was stored. */
  save: (title: string, xml: string, against?: string) => Promise<boolean>;
  /** What the last save left to say. */
  notices: (actions: CanvasActions) => ReactNode;
}

/** The BPMN check a loaded file must pass. */
export type CheckXml = (xml: string) => Promise<DiagramCheck>;

export interface BpmnCanvasEditorProps {
  start: { title: string; xml: string };
  /** The stored title; absent for a new diagram. */
  savedTitle?: string;
  saving: DiagramSave;
  check: CheckXml;
  onclose: () => void;
  /** Whether it is full screen, for the editor that takes its place. */
  fullscreen?: RefObject<boolean>;
}

const DIAGRAM_TYPE = "diagram";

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
  /** A name is being typed on the canvas; it is not in the diagram yet. */
  const [naming, setNaming] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    const container = host.current;
    if (!container) return;
    const m = new Modeler({ container });
    modeler.current = m;
    m.on<{ trigger?: string }>("commandStack.changed", (e) => {
      if (e.trigger !== "clear") setDirty(true);
    });
    m.on("directEditing.activate", () => setNaming(true));
    m.on("directEditing.deactivate", () => setNaming(false));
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

  return { modeler, dirty, setDirty, naming, error, load };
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

const importSteps = (check: CheckXml): ImportSteps => ({
  dryRun: check,
  hasLayout,
  layout,
  stage,
});

const importFailure = (f: ImportFailure): Failure =>
  f.refusal ? describeRefusal(f.refusal) : clientFailure(f.code, f.message);

/** Import into the unsaved draft, and export the canvas. An import is only
 *  swapped in after its staged XML passed the dry-run; anything else leaves
 *  the canvas as it was. */
function useTransfer(canvas: Canvas, check: CheckXml, title: string) {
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
      const result = await importDiagram(new Uint8Array(await file.arrayBuffer()), importSteps(check));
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

/** Saving to a new or replaced `diagram` note. */
function useNoteDiagramSave(target: NoteTarget): DiagramSave {
  const saving = useNoteSave(target, DIAGRAM_TYPE);
  return {
    busy: saving.writer.busy,
    changed: false,
    clear: saving.writer.clear,
    save: saving.save,
    notices: ({ keep, load, stored }) => (
      <SaveNotices
        saving={saving}
        isNew={!target.note}
        onkeep={keep}
        ontheirs={(current) => {
          load(current.title, current.body);
          saving.adopt(current);
        }}
        onstored={stored}
      />
    ),
  };
}

export default function BpmnEditor({ onclose, ...target }: BpmnEditorProps) {
  const { draftId, note } = target;
  return (
    <BpmnCanvasEditor
      start={{ title: note?.title ?? "Diagram", xml: note?.body ?? NEW_DIAGRAM_XML }}
      savedTitle={note?.title}
      saving={useNoteDiagramSave(target)}
      check={(xml) => validateInboxDiagram(draftId, xml, note?.id)}
      onclose={onclose}
    />
  );
}

/** The BPMN canvas with its title, import and export. */
export function BpmnCanvasEditor({ start, savedTitle, saving, check, onclose, fullscreen }: BpmnCanvasEditorProps) {
  const host = useRef<HTMLDivElement>(null);
  const canvas = useModeler(host, start.xml);
  const [title, setTitle] = useState(start.title);
  const transfer = useTransfer(canvas, check, title);
  const changed = canvas.dirty || saving.changed || (savedTitle !== undefined && title !== savedTitle);
  const { onunsaved } = saving;
  useEffect(() => {
    onunsaved?.(changed || canvas.naming);
  }, [changed, canvas.naming, onunsaved]);

  const stored = () => canvas.setDirty(false);
  const save = async (against?: string) => {
    const m = canvas.modeler.current;
    if (!m) return;
    const { xml } = await m.saveXML({ format: true });
    if (await saving.save(title, xml ?? "", against)) stored();
  };
  const loadStored = (nextTitle: string, xml: string) => {
    setTitle(nextTitle);
    void canvas.load(xml, false);
  };

  const screen = useCanvasFullscreen(() => refit(canvas.modeler.current, host.current), fullscreen);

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
          disabled={!changed || saving.busy || transfer.busy || !title.trim()}
          onClick={() => {
            transfer.clear();
            void save();
          }}
        >
          Save diagram
        </Btn>
        <TransferControls transfer={transfer} onstart={saving.clear} />
        <FullscreenToggle full={screen.full} ontoggle={screen.toggle} />
        <CloseControl dirty={changed} onclose={onclose} />
      </div>
      {saving.fields}
      <div
        ref={host}
        className={`${CANVAS_CLASS} ${screen.full ? "flex-1 min-h-0" : "h-[480px]"}`}
      />
      {changed && <span className="text-[11px] text-muted">Unsaved changes</span>}
      {canvas.error && (
        <p role="alert" className="m-0 text-xs text-danger">
          This diagram could not be opened: {canvas.error}
        </p>
      )}
      {saving.notices({ keep: (against) => void save(against), load: loadStored, stored })}
      <FailureNotice failure={transfer.failure} />
    </section>
  );
}
