import { useState, type KeyboardEvent } from "react";
import Btn from "../../Btn";
import {
  DiagramChatRefused,
  sendDiagramChatMessage,
  type ChatMessageInput,
  type SharedDiagramSummary,
  type WithheldItem,
} from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import { useDiagramLibrary } from "../useDiagramLibrary";
import WithheldItems from "./WithheldItems";
import { useChatCall } from "./useDiagramChat";

const fieldClass = "rounded-md border border-edge bg-surface px-2 text-xs";
const MAX_PICKS = 20;

/** The message being written, with the diagrams and components it is about.
 *  What was typed stays until it is sent. */
export default function ChatComposer({
  diagrams,
  selected,
  blocked,
  onsent,
}: {
  diagrams: SharedDiagramSummary[];
  /** The diagram that is open on the page. */
  selected: SharedDiagramSummary | undefined;
  /** Why nothing can be sent now. */
  blocked: string | null;
  onsent: () => void;
}) {
  const { library } = useDiagramLibrary(true);
  const [text, setText] = useState("");
  const [targets, setTargets] = useState<string[]>([]);
  const [components, setComponents] = useState<string[]>([]);
  const [allowed, setAllowed] = useState("");
  /** What the last refusal asked to be allowed, and the message it was for. */
  const [refusal, setRefusal] = useState<{ sent: ChatMessageInput; items: WithheldItem[] } | null>(null);
  const call = useChatCall();

  const known = library?.entries ?? [];
  const componentIds = components.filter((id) => known.some((c) => c.id === id));
  const others = diagrams.filter((d) => d.id !== selected?.id);
  const targetIds = targets.filter((id) => others.some((d) => d.id === id));
  const picked = diagrams.filter((d) => d.id === selected?.id || targetIds.includes(d.id));
  const allowChanges = picked.some((d) => d.id === allowed) ? allowed : undefined;
  const canSend = !blocked && !call.busy && text.trim() !== "";

  // A permission is offered only for what would be sent now.
  const needed = (refusal?.items ?? []).filter((i) =>
    i.kind === "message" ? refusal?.sent.text === text : refusal?.sent.selectedId === selected?.id,
  );
  const isOutdated = !!refusal && refusal.items.length > 0 && needed.length === 0;

  const send = async () => {
    setRefusal(null);
    const input: ChatMessageInput = { text, selectedId: selected?.id, targetIds, componentIds, allowChanges };
    const sent = await call.run(
      () => sendDiagramChatMessage(input),
      (err) => err instanceof DiagramChatRefused && setRefusal({ sent: input, items: err.refusal.items ?? [] }),
    );
    if (!sent) return;
    // What was typed since is another message.
    setText((now) => (now === input.text ? "" : now));
    // Agreed to for one message only.
    setAllowed("");
    onsent();
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Enter" || !(e.ctrlKey || e.metaKey) || !canSend) return;
    e.preventDefault();
    void send();
  };

  return (
    <form
      aria-label="Message to the helper"
      className="flex flex-col gap-2 p-3 border-t border-edge"
      onSubmit={(e) => {
        e.preventDefault();
        if (canSend) void send();
      }}
    >
      <p className="m-0 text-[11px] text-muted break-words">
        {selected ? `About: ${selected.title}` : "No diagram is chosen. Choose one to ask about it."}
      </p>
      <PickList
        label="Other diagrams it may change"
        options={others.map((d) => ({ id: d.id, name: d.title }))}
        picked={targets}
        onpick={setTargets}
      />
      <PickList
        label="Shared components to use"
        options={known.map((c) => ({ id: c.id, name: `${c.name} (${c.umlType})` }))}
        picked={components}
        onpick={setComponents}
      />
      {picked.length > 0 && (
        <label className="flex flex-col gap-1 text-[11px] text-muted">
          Changes that need no tick, for this message only
          <select className={`h-7 ${fieldClass}`} value={allowChanges ?? ""} onChange={(e) => setAllowed(e.currentTarget.value)}>
            <option value="">None: ask about every change</option>
            {picked.map((d) => (
              <option key={d.id} value={d.id}>
                Changes to {d.title} (removals still ask)
              </option>
            ))}
          </select>
        </label>
      )}
      <textarea
        aria-label="Message"
        placeholder="Ask about the diagrams, or for a change"
        className={`min-h-20 py-1 ${fieldClass}`}
        value={text}
        onChange={(e) => setText(e.currentTarget.value)}
        onKeyDown={onKeyDown}
      />
      <FailureNotice failure={isOutdated ? null : call.failure} />
      <WithheldItems
        items={needed}
        onallowed={(item) => {
          call.clear();
          setRefusal((r) => r && { ...r, items: r.items.filter((i) => i !== item) });
        }}
      />
      <div className="flex items-center gap-2">
        <span className="flex-1 text-[11px] text-muted">{blocked}</span>
        <Btn small type="submit" variant="cta" disabled={!canSend}>
          Send
        </Btn>
      </div>
    </form>
  );
}

function PickList({
  label,
  options,
  picked,
  onpick,
}: {
  label: string;
  options: { id: string; name: string }[];
  picked: string[];
  onpick: (ids: string[]) => void;
}) {
  if (options.length === 0) return null;
  const chosen = options.filter((o) => picked.includes(o.id));
  const toggle = (id: string) => onpick(picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id]);
  return (
    <details className="text-[11px]">
      <summary className="cursor-pointer text-muted break-words">
        {label}: {chosen.length === 0 ? "none" : chosen.map((o) => o.name).join(", ")}
      </summary>
      <fieldset aria-label={label} className="m-0 mt-1 p-0 border-0 max-h-32 overflow-y-auto flex flex-col gap-1">
        {options.map((o) => (
          <label key={o.id} className="flex items-start gap-2 break-words">
            <input
              type="checkbox"
              checked={picked.includes(o.id)}
              disabled={!picked.includes(o.id) && chosen.length >= MAX_PICKS}
              onChange={() => toggle(o.id)}
            />
            <span className="min-w-0">{o.name}</span>
          </label>
        ))}
      </fieldset>
    </details>
  );
}
