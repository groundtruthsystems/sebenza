import { useState, type ReactNode } from "react";
import type { LibraryInput } from "../api";
import Btn from "../Btn";
import FailureNotice from "./bpmn/FailureNotice";
import SensitiveConfirm from "./bpmn/SensitiveConfirm";
import { Field, inputClass, PropertiesField } from "./Inspector";
import { inputOf, typeLabel, type ComponentDraft, type ReplacedValue } from "./library";
import type { LibraryWrite } from "./useLibraryWrite";

/** Every value a copy would lose, beside what replaces it. */
export function ReplacedValues({ values }: { values: ReplacedValue[] }) {
  if (!values.length) return <p className="m-0 text-[11px] text-muted">The values are the same.</p>;
  const cell = (v: string | null) => (v ? v : <span className="text-muted">{v === null ? "(none)" : "(empty)"}</span>);
  return (
    <table aria-label="What changes" className="w-full table-fixed text-[11px] break-words [&_td]:align-top [&_td]:pr-1">
      <thead className="text-muted text-left">
        <tr>
          <th className="font-normal">Value</th>
          <th className="font-normal">Here</th>
          <th className="font-normal">Library</th>
        </tr>
      </thead>
      <tbody>
        {values.map((v) => (
          <tr key={v.field}>
            <td className="text-muted">{v.field}</td>
            <td>{cell(v.from)}</td>
            <td>{cell(v.to)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export interface ComponentFormProps<T> {
  /** Names the form. */
  title: string;
  umlType: string;
  start: ComponentDraft;
  writer: LibraryWrite<T>;
  onsave(input: LibraryInput): void;
  onconfirm(): void;
  oncancel(): void;
  /** Said about what is typed so far. */
  hint?(draft: ComponentDraft): ReactNode;
  /** Shown in place of the plain failure text. */
  problem?: ReactNode;
}

/** The fields of one library component, to save a new one or change one. */
export default function ComponentForm<T>({ title, umlType, start, writer, onsave, onconfirm, oncancel, hint, problem }: ComponentFormProps<T>) {
  const [draft, setDraft] = useState(start);
  const set = (patch: Partial<ComponentDraft>) => setDraft({ ...draft, ...patch });
  return (
    <form
      aria-label={title}
      className="flex flex-col gap-2 rounded border border-edge p-2"
      onSubmit={(e) => {
        e.preventDefault();
        onsave(inputOf(umlType, draft));
      }}
    >
      <h4 className="m-0 text-[11px] font-semibold break-words">
        {title} <span className="font-normal text-muted">({typeLabel(umlType)})</span>
      </h4>
      <Field label="Component name">
        <input className={inputClass} value={draft.name} maxLength={120} onChange={(e) => set({ name: e.target.value })} />
      </Field>
      {hint?.(draft)}
      <Field label="Component stereotype">
        <input className={inputClass} value={draft.stereotype} maxLength={40} onChange={(e) => set({ stereotype: e.target.value })} />
      </Field>
      <Field label="Description">
        <textarea className={`${inputClass} min-h-[52px] resize-y`} value={draft.description} maxLength={1000} onChange={(e) => set({ description: e.target.value })} />
      </Field>
      <Field label="Tags">
        <input className={inputClass} value={draft.tags} placeholder="people, clinic" onChange={(e) => set({ tags: e.target.value })} />
      </Field>
      <PropertiesField value={draft.properties} onChange={(properties) => set({ properties })} />
      {writer.pending ? (
        <SensitiveConfirm
          pending={writer.pending}
          failure={writer.failure}
          busy={writer.busy}
          onconfirm={onconfirm}
          oncancel={writer.clear}
          consequence="Saving puts it in the shared library, where every solution can use it. Only the operator can confirm."
        />
      ) : (
        (problem ?? <FailureNotice failure={writer.failure} />)
      )}
      <div className="flex gap-2">
        <Btn small type="submit" variant="cta" disabled={writer.busy || !!writer.pending || !draft.name.trim()}>
          Save component
        </Btn>
        <Btn small type="button" disabled={writer.busy} onClick={oncancel}>
          Cancel
        </Btn>
      </div>
    </form>
  );
}
