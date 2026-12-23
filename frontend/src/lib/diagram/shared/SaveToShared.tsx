import { useState } from "react";
import BaseDialog from "../../BaseDialog";
import Btn from "../../Btn";
import { createSharedDiagram, type InboxNote, type SharedDiagram } from "../../api";
import { MAX_TITLE, NO_DETAILS, tagsOf } from "./details";
import DetailsFields, { LabelledInput } from "./DetailsFields";
import SharedPreview from "./SharedPreview";
import { useSharedWrite } from "./useSharedWrite";
import WriteNotices from "./WriteNotices";

/** Saves a copy of a diagram note as a new shared diagram. The note itself is
 *  only read. */
export default function SaveToShared({
  type,
  note,
  onsaved,
  onclose,
}: {
  type: SharedDiagram["type"];
  note: InboxNote;
  onsaved: () => void;
  onclose: () => void;
}) {
  const [title, setTitle] = useState(note.title);
  const [details, setDetails] = useState(NO_DETAILS);
  const writer = useSharedWrite<SharedDiagram>();

  const settle = (out: { value: SharedDiagram } | null) => out && onsaved();
  const save = async () => {
    const input = { type, title: title.trim(), description: details.description, tags: tagsOf(details), body: note.body };
    settle(
      await writer.send((confirmSensitive) =>
        createSharedDiagram(confirmSensitive ? { ...input, confirmSensitive } : input),
      ),
    );
  };

  return (
    <BaseDialog onclose={onclose} maxWidth="720px">
      <section aria-label="Save to shared diagrams" className="flex flex-col gap-3 text-xs">
        <h2 className="m-0 text-sm font-semibold">Save to shared diagrams</h2>
        <p className="m-0 text-muted">Adds a new shared diagram, which any item can import. This note stays as it is.</p>
        <LabelledInput label="Title">
          <input
            className="h-7 rounded-md border border-edge bg-surface px-2 text-xs text-primary"
            value={title}
            maxLength={MAX_TITLE}
            onChange={(e) => {
              writer.clear();
              setTitle(e.currentTarget.value);
            }}
          />
        </LabelledInput>
        <DetailsFields
          details={details}
          onchange={(next) => {
            writer.clear();
            setDetails(next);
          }}
        />
        <div className="max-h-[45vh] overflow-y-auto">
          <SharedPreview diagram={{ type, title: note.title, body: note.body }} />
        </div>
        <WriteNotices writer={writer} onconfirm={() => void writer.confirm().then(settle)} />
        <div className="flex justify-end gap-2">
          <Btn small type="button" onClick={onclose}>
            Close
          </Btn>
          <Btn small type="button" variant="cta" disabled={writer.busy || !title.trim()} onClick={() => void save()}>
            Save to shared
          </Btn>
        </div>
      </section>
    </BaseDialog>
  );
}
