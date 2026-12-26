import { useEffect, useRef, useState } from "react";
import Btn from "../../Btn";
import {
  clearDiagramChat,
  revokeDiagramChatGrant,
  type ChatGrant,
  type DiagramChat,
  type SharedDiagramSummary,
} from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import ChatComposer from "./ChatComposer";
import ProposalCard from "./ProposalCard";
import { useChatCall, useDiagramChat } from "./useDiagramChat";
import WithheldItems from "./WithheldItems";

type Message = DiagramChat["messages"][number];

const AUTHORS: Record<Message["author"], string> = { operator: "You", helper: "Helper", error: "Not answered" };
const ENDED: Record<NonNullable<ChatGrant["endedWhy"]>, string> = {
  revoked: "taken back",
  changed: "ended: it changed",
  provider: "ended: another provider",
};

/** The chat with the diagram helper. Everything in it is shown as plain text:
 *  a reply is a model's, and diagrams can hold anyone's words. */
export default function DiagramChatPanel({
  diagrams,
  selectedId,
  unsavedId,
  onapplied,
  onopen,
}: {
  diagrams: SharedDiagramSummary[];
  selectedId: string | null;
  /** The diagram with unsaved changes in the open editor. */
  unsavedId: string | undefined;
  onapplied: (diagramId: string) => void;
  onopen: (diagramId: string) => void;
}) {
  const { chat, failure, reload } = useDiagramChat();
  const end = useRef<HTMLDivElement>(null);
  const count = chat?.messages.length ?? 0;
  useEffect(() => {
    // Its result is a promise in newer browsers, which React must not be given.
    void end.current?.scrollIntoView?.({ block: "nearest" });
  }, [count]);

  const blocked = !chat
    ? "The conversation is not loaded."
    : chat.turn
      ? "The helper is answering."
      : chat.providerProblem;
  const refresh = () => void reload();

  return (
    <aside aria-label="Diagram helper" className="w-96 shrink-0 min-h-0 flex flex-col border-l border-edge bg-surface">
      <header className="flex items-center gap-2 px-3 py-2 border-b border-edge">
        <h2 className="m-0 flex-1 text-xs font-semibold">Helper</h2>
        <ClearControl disabled={!!chat?.turn} oncleared={refresh} />
      </header>
      <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-3">
        <p className="m-0 text-[11px] text-muted">
          {chat?.provider && `Your messages, diagrams and components go to ${chat.provider}. `}
          Nothing is saved until you apply it. Do not enter patient information.
        </p>
        <FailureNotice failure={failure} />
        {failure && (
          <Btn small className="self-start" onClick={refresh}>
            Try again
          </Btn>
        )}
        {chat && <Conversation chat={chat} unsavedId={unsavedId} onapplied={onapplied} onopen={onopen} refresh={refresh} />}
        {chat?.turn && (
          <p role="status" className="m-0 text-xs text-muted">
            {chat.turn.isWaiting ? "Waiting for a free agent…" : "The helper is answering…"}
          </p>
        )}
        {chat && !chat.turn && <WithheldItems items={chat.withheld} onallowed={refresh} />}
        {chat && <Grants grants={chat.grants} disabled={!!chat.turn} onrevoked={refresh} />}
        <div ref={end} />
      </div>
      <ChatComposer
        diagrams={diagrams}
        selected={diagrams.find((d) => d.id === selectedId)}
        blocked={blocked}
        onsent={refresh}
      />
    </aside>
  );
}

function Conversation({
  chat,
  unsavedId,
  onapplied,
  onopen,
  refresh,
}: {
  chat: DiagramChat;
  unsavedId: string | undefined;
  onapplied: (diagramId: string) => void;
  onopen: (diagramId: string) => void;
  refresh: () => void;
}) {
  if (chat.messages.length === 0) {
    return <p className="m-0 text-xs text-muted">Ask about the shared diagrams, or for a change to one.</p>;
  }
  return (
    <ol aria-label="Conversation" className="m-0 p-0 list-none flex flex-col gap-3">
      {chat.messages.map((m) => (
        <li key={m.id} className="flex flex-col gap-2">
          <div className="text-xs">
            <span className="text-[11px] text-muted">{AUTHORS[m.author]}</span>
            <p className={`m-0 whitespace-pre-wrap break-words ${m.author === "error" ? "text-danger" : ""}`}>{m.text}</p>
          </div>
          {chat.proposals
            .filter((p) => p.messageId === m.id)
            .map((p) => (
              <ProposalCard
                key={p.id}
                proposal={p}
                isUnsaved={p.diagramId !== null && p.diagramId === unsavedId}
                onapplied={(id) => {
                  refresh();
                  onapplied(id);
                }}
                onchanged={refresh}
                onopen={onopen}
              />
            ))}
        </li>
      ))}
    </ol>
  );
}

/** The permissions given so far. Taking one back also keeps what was said
 *  under it from being sent again, so ended ones can be taken back too. */
function Grants({ grants, disabled, onrevoked }: { grants: ChatGrant[]; disabled: boolean; onrevoked: () => void }) {
  const call = useChatCall();
  if (grants.length === 0) return null;
  const revoke = async (id: string) => {
    if (await call.run(() => revokeDiagramChatGrant(id))) onrevoked();
  };
  return (
    <details className="text-[11px]">
      <summary className="cursor-pointer text-muted">Permissions you gave: {grants.length}</summary>
      <ul aria-label="Permissions" className="m-0 mt-1 p-0 list-none flex flex-col gap-1">
        {grants.map((g) => (
          <li key={g.id} className="flex items-center gap-2">
            <span className="flex-1 min-w-0 break-words">
              {g.kind === "message" ? "A message" : `The ${g.kind} ${g.itemId}`} to {g.provider}
              {g.endedWhy && ` (${ENDED[g.endedWhy]})`}
            </span>
            {g.endedWhy !== "revoked" && (
              <Btn small disabled={disabled || call.busy} onClick={() => void revoke(g.id)}>
                Take back
              </Btn>
            )}
          </li>
        ))}
      </ul>
      <FailureNotice failure={call.failure} />
    </details>
  );
}

function ClearControl({ disabled, oncleared }: { disabled: boolean; oncleared: () => void }) {
  const [asking, setAsking] = useState(false);
  const call = useChatCall();
  const clear = async () => {
    if (!(await call.run(clearDiagramChat))) return;
    setAsking(false);
    oncleared();
  };
  if (!asking) {
    return (
      <Btn small disabled={disabled} onClick={() => setAsking(true)}>
        Clear
      </Btn>
    );
  }
  return (
    <div className="flex flex-col gap-1 text-[11px]">
      <span className="text-warning">Delete the messages, proposals and permissions?</span>
      <span className="flex gap-2">
        <Btn small variant="danger-outline" disabled={disabled || call.busy} onClick={() => void clear()}>
          Confirm clear
        </Btn>
        <Btn small onClick={() => setAsking(false)}>
          Cancel
        </Btn>
      </span>
      <FailureNotice failure={call.failure} />
    </div>
  );
}
