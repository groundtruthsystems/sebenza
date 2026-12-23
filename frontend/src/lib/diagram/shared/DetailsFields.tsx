import type { ReactNode } from "react";
import { MAX_DESCRIPTION, type Details } from "./details";

const inputClass = "rounded-md border border-edge bg-surface px-2 py-1 text-xs text-primary";

export function LabelledInput({ label, className = "", children }: { label: string; className?: string; children: ReactNode }) {
  return (
    <label className={`flex flex-col gap-1 text-[11px] text-muted ${className}`}>
      {label}
      {children}
    </label>
  );
}

/** The description and tags of a shared diagram. */
export default function DetailsFields({
  details,
  onchange,
  className = "",
}: {
  details: Details;
  onchange: (details: Details) => void;
  className?: string;
}) {
  return (
    <div className={`flex flex-wrap gap-3 ${className}`}>
      <LabelledInput label="Description" className="flex-[2] min-w-48">
        <textarea
          className={`${inputClass} h-12 resize-y`}
          value={details.description}
          maxLength={MAX_DESCRIPTION}
          onChange={(e) => onchange({ ...details, description: e.currentTarget.value })}
        />
      </LabelledInput>
      <LabelledInput label="Tags, separated by commas" className="flex-1 min-w-40">
        <input
          className={inputClass}
          value={details.tags}
          placeholder="dispatch, clinic"
          onChange={(e) => onchange({ ...details, tags: e.currentTarget.value })}
        />
      </LabelledInput>
    </div>
  );
}
