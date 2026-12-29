// Saving a diagram to the shared diagrams, for both editors. No refusal
// touches the canvas: a stale save offers the stored diagram or a save over
// it, and one whose diagram is gone can be saved as a new one.
import { useState, type ReactNode, type RefObject } from "react";
import Btn from "../../Btn";
import { createSharedDiagram, updateSharedDiagram, type SharedDiagram } from "../../api";
import { detailsOf, sameDetails, tagsOf } from "./details";
import { useSharedWrite } from "./useSharedWrite";
import WriteNotices from "./WriteNotices";

/** Where a shared editor saves to. */
export interface SharedTarget {
  /** The diagram being edited; absent for a new one. */
  diagram?: SharedDiagram;
  onsaved: (saved: SharedDiagram) => void;
  onclose: () => void;
  /** Told when unsaved changes appear or are gone. */
  onunsaved?: (isUnsaved: boolean) => void;
  /** Whether a BPMN editor is full screen, kept while the page starts it again. */
  fullscreen?: RefObject<boolean>;
}

/** In place of a revision: save as a new diagram. */
const AS_NEW = "new";

export function useSharedSave({ diagram, onsaved }: SharedTarget, type: SharedDiagram["type"]) {
  /** The diagram as last read: what a save replaces. */
  const [base, setBase] = useState(diagram);
  const [details, setDetails] = useState(() => detailsOf(diagram));
  const writer = useSharedWrite<SharedDiagram>();

  const settle = (out: { value: SharedDiagram } | null): boolean => {
    if (!out) return false;
    setBase(out.value);
    setDetails(detailsOf(out.value));
    onsaved(out.value);
    return true;
  };

  const save = async (title: string, body: string, against = base?.revision ?? AS_NEW): Promise<boolean> => {
    const input = { type, title: title.trim(), description: details.description, tags: tagsOf(details, base), body };
    return settle(
      await writer.send((confirmSensitive) => {
        const sent = confirmSensitive ? { ...input, confirmSensitive } : input;
        return base && against !== AS_NEW ? updateSharedDiagram(base.id, sent, against) : createSharedDiagram(sent);
      }),
    );
  };

  /** Take the diagram as it now is, after the editor has loaded it. */
  const adopt = (current: SharedDiagram) => {
    setBase(current);
    setDetails(detailsOf(current));
    writer.clear();
  };

  const changed = !sameDetails(details, detailsOf(base));
  return { writer, base, details, setDetails, changed, save, settle, adopt };
}

export type SharedSave = ReturnType<typeof useSharedSave>;

/** What the last save left to say, and what can be done about it. */
export function SharedSaveNotices({
  saving,
  onkeep,
  ontheirs,
  onstored,
}: {
  saving: SharedSave;
  /** Save again over `against`. */
  onkeep: (against: string) => void;
  ontheirs: (current: SharedDiagram) => void;
  onstored?: () => void;
}) {
  const { writer } = saving;
  const current = writer.refusal?.code === "stale_revision" ? writer.refusal.current : undefined;
  if (current) {
    return (
      <Choice text="This diagram changed since you opened it.">
        <Btn small onClick={() => ontheirs(current)}>
          Load theirs
        </Btn>
        <Btn small variant="accent-outline" disabled={writer.busy} onClick={() => onkeep(current.revision)}>
          Keep mine
        </Btn>
      </Choice>
    );
  }
  if (writer.refusal?.code === "diagram_not_found") {
    return (
      <Choice text="This diagram is no longer there. Your drawing is still here.">
        <Btn small variant="accent-outline" disabled={writer.busy} onClick={() => onkeep(AS_NEW)}>
          Save as new
        </Btn>
      </Choice>
    );
  }
  return (
    <WriteNotices
      writer={writer}
      onconfirm={() =>
        void writer.confirm().then((out) => {
          if (saving.settle(out)) onstored?.();
        })
      }
    />
  );
}

function Choice({ text, children }: { text: string; children: ReactNode }) {
  return (
    <div
      role="alert"
      className="flex flex-wrap items-center gap-2 rounded border border-warning bg-warning/10 px-2 py-1 text-xs"
    >
      <span className="flex-1">{text}</span>
      {children}
    </div>
  );
}
