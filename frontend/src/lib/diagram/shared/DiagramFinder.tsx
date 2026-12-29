import { useState } from "react";
import Btn from "../../Btn";
import type { SharedDiagrams } from "../../api";
import type { Failure } from "../bpmn/refusals";
import FailureNotice from "../bpmn/FailureNotice";
import { matching, TYPE_LABELS, type TypeFilter } from "./details";

const inputClass = "h-7 rounded-md border border-edge bg-surface px-2 text-xs";

/** The shared diagrams, searched and filtered, with one of them chosen. */
export default function DiagramFinder({
  list,
  failure,
  chosen,
  marks = {},
  onchoose,
  onretry,
}: {
  /** Null while it loads. */
  list: SharedDiagrams | null;
  failure: Failure | null;
  chosen: string | null;
  /** A line more for some diagrams, by id. */
  marks?: Record<string, string>;
  onchoose: (id: string) => void;
  onretry: () => void;
}) {
  const [search, setSearch] = useState("");
  const [type, setType] = useState<TypeFilter>("all");
  const shown = matching(list?.entries ?? [], search, type);

  return (
    <div className="flex flex-col gap-2 min-h-0">
      <div className="flex gap-2">
        <input
          type="search"
          aria-label="Search diagrams"
          placeholder="Title, description or tag"
          className={`${inputClass} flex-1 min-w-0`}
          value={search}
          onChange={(e) => setSearch(e.currentTarget.value)}
        />
        <select
          aria-label="Diagram type"
          className={inputClass}
          value={type}
          onChange={(e) => setType(e.currentTarget.value as TypeFilter)}
        >
          <option value="all">All types</option>
          <option value="uml">UML</option>
          <option value="diagram">BPMN</option>
        </select>
      </div>
      {failure && (
        <div className="flex flex-col items-start gap-2">
          <FailureNotice failure={failure} />
          <Btn small type="button" onClick={onretry}>
            Try again
          </Btn>
        </div>
      )}
      {!list && !failure && <p className="m-0 text-xs text-muted">Loading diagrams…</p>}
      {list && shown.length === 0 && (
        <p className="m-0 text-xs text-muted">
          {list.entries.length === 0 ? "There are no shared diagrams yet." : "No diagram matches."}
        </p>
      )}
      <ul aria-label="Shared diagrams" className="m-0 p-0 list-none flex-1 min-h-0 overflow-y-auto flex flex-col gap-1">
        {shown.map((d) => (
          <li key={d.id}>
            <button
              type="button"
              aria-pressed={d.id === chosen}
              className={`w-full text-left px-2 py-1.5 rounded-md border text-xs cursor-pointer ${
                d.id === chosen ? "border-accent bg-active" : "border-transparent hover:bg-hover"
              }`}
              onClick={() => onchoose(d.id)}
            >
              <span className="flex items-center gap-2">
                <span className="px-1 rounded border border-edge text-muted">{TYPE_LABELS[d.type]}</span>
                <span className="font-semibold break-words min-w-0">{d.title}</span>
              </span>
              {d.tags.length > 0 && <span className="block text-[11px] text-muted break-words">{d.tags.join(", ")}</span>}
              {marks[d.id] && <span className="block text-[11px] text-warning break-words">{marks[d.id]}</span>}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
