// One request card full screen: a worktree-agent or solution-problem request,
// read at the width of the page. It loads the card itself, so a direct link
// shows the same thing as the button on the sidebar card. The decision
// controls are the sidebar's; this view only refetches after one so a filter
// change underneath cannot drop the open card.
import { useCallback, useEffect, useRef, useState } from "react";
import { fetchInboxRequests } from "./api";
import type { InboxRequest, InboxRequestHistory } from "./api-contract";
import { useEscLayer } from "./escStack";
import InboxRequestCard from "./InboxRequestCard";

type Loaded = { kind: "loading" } | { kind: "missing" } | { kind: "ok"; value: InboxRequest };

type Confirm = { contentHash: string; body?: string };

export default function RequestItemFullscreen({
  draftId,
  requestId,
  triaging = false,
  onClose,
  onconfirm,
  onreject,
  onredeliver,
  onretry,
  ondismiss,
  onarchive,
  onretrynotice,
  onhistory,
}: {
  draftId: string;
  requestId: string;
  triaging?: boolean;
  onClose: () => void;
  onconfirm: (confirm: Confirm) => Promise<void>;
  onreject: (reason: string) => Promise<void>;
  onredeliver: () => Promise<void>;
  onretry: () => Promise<void>;
  ondismiss?: () => Promise<void>;
  onarchive?: () => Promise<void>;
  onretrynotice?: () => Promise<void>;
  onhistory?: () => Promise<InboxRequestHistory>;
}) {
  const [request, setRequest] = useState<Loaded>({ kind: "loading" });
  const closeRef = useRef<HTMLButtonElement>(null);
  useEscLayer("fullscreen", true, onClose);
  useEffect(() => closeRef.current?.focus(), []);

  const fetchRequest = useCallback(async (): Promise<Loaded> => {
    const { requests } = await fetchInboxRequests(draftId, "all");
    const found = requests.find((r) => r.requestId === requestId);
    return found ? { kind: "ok", value: found } : { kind: "missing" };
  }, [draftId, requestId]);

  useEffect(() => {
    let live = true;
    setRequest({ kind: "loading" });
    void fetchRequest()
      .then((next) => live && setRequest(next))
      .catch(() => live && setRequest({ kind: "missing" }));
    return () => {
      live = false;
    };
  }, [fetchRequest]);

  /** Run a decision, then re-read this card. A failed re-read keeps the card. */
  const rerun = async (fn: () => Promise<unknown>) => {
    try {
      await fn();
    } finally {
      try {
        setRequest(await fetchRequest());
      } catch {
        // The decision already reported its own error. Leave the card up.
      }
    }
  };

  const title = request.kind === "ok" ? request.value.title : "";
  const label = title ? `Full-screen request ${title}` : "Full-screen request";

  return (
    <div
      role="region"
      aria-label={label}
      className="fixed inset-0 z-50 bg-surface text-primary flex flex-col overflow-hidden"
    >
      <div className="bg-topbar border-b border-edge flex items-center gap-3 px-4 min-h-12">
        <h2 className="m-0 text-sm font-semibold truncate">{title || "Request"}</h2>
        <button
          ref={closeRef}
          type="button"
          aria-label="Close full screen"
          className="ml-auto h-8 px-3 rounded-md border border-edge bg-surface text-xs cursor-pointer hover:bg-hover focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent"
          onClick={onClose}
        >
          Close
        </button>
      </div>
      <div className="flex-1 min-h-0 overflow-y-auto p-6">
        <div className="max-w-3xl mx-auto w-full">
          {request.kind === "loading" && <p className="m-0 text-xs text-muted">Loading…</p>}
          {request.kind === "missing" && (
            <p role="alert" className="m-0 px-4 py-3 text-xs text-danger bg-danger/10 border border-danger rounded-md">
              This request was not found, or you cannot open it.
            </p>
          )}
          {request.kind === "ok" && (
            <InboxRequestCard
              reading
              request={request.value}
              triaging={triaging}
              onconfirm={(c) => rerun(() => onconfirm(c))}
              onreject={(reason) => rerun(() => onreject(reason))}
              onredeliver={() => rerun(onredeliver)}
              onretry={() => rerun(onretry)}
              ondismiss={ondismiss ? () => rerun(ondismiss) : undefined}
              onarchive={onarchive ? () => rerun(onarchive) : undefined}
              onretrynotice={onretrynotice ? () => rerun(onretrynotice) : undefined}
              onhistory={onhistory}
            />
          )}
        </div>
      </div>
    </div>
  );
}
