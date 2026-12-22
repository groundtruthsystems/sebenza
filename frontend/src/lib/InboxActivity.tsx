import { useCallback, useEffect, useRef, useState } from "react";
import {
  archiveInboxRequest,
  confirmInboxRequest,
  dismissInboxRequest,
  fetchInboxRequestHistory,
  retryInboxNotice,
  fetchInboxComments,
  fetchInboxRequests,
  postInboxComment,
  redeliverInboxComment,
  redactInboxComment,
  redeliverInboxRequest,
  rejectInboxRequest,
  retryInboxTriage,
} from "./api";
import type {
  InboxAgentJob,
  InboxCommentGroups,
  InboxRequest,
  InboxRequestFilter,
} from "./api-contract";
import { isStale, type WorktreeRef } from "./inbox-collab";
import { closeFullscreen, openFullscreen, useInboxRoute } from "./fullscreenRoute";
import InboxComments from "./InboxComments";
import InboxRequestCard from "./InboxRequestCard";
import OperatorSignInDialog from "./OperatorSignInDialog";
import RequestItemFullscreen from "./RequestItemFullscreen";
import { isOperatorRequired } from "./operator";

type Tab = "requests" | "comments";

const EMPTY: InboxCommentGroups = { overall: [], worktrees: [] };

/** The Requests-tab filters, in display order (FR-05). No Archived filter. */
const FILTERS: { id: InboxRequestFilter; label: string }[] = [
  { id: "unanswered", label: "Unanswered" },
  { id: "answered", label: "Answered" },
  { id: "dismissed", label: "Dismissed" },
  { id: "all", label: "All" },
];

/**
 * The open item's requests and comment threads, side by side with the
 * editor. Owns their loading and the operator's decisions; the agent stream
 * lives in the view and arrives here as `lastJob`.
 */
export default function InboxActivity({
  draftId,
  worktrees,
  lastJob,
  onchanged,
  readOnly = false,
}: {
  draftId: string;
  worktrees: WorktreeRef[];
  /** The newest `inbox.job` frame for this item, if any. */
  lastJob: InboxAgentJob | null;
  /** A decision or a finished triage may move priority or the list flag. */
  onchanged: () => void;
  /** A closed solution: requests and threads read, nothing is decided or
   *  posted, and redaction needs the operator. */
  readOnly?: boolean;
}) {
  const [tab, setTab] = useState<Tab>("requests");
  const [groups, setGroups] = useState<InboxCommentGroups>(EMPTY);
  const [requests, setRequests] = useState<InboxRequest[]>([]);
  const [filter, setFilter] = useState<InboxRequestFilter>("all");
  const [error, setError] = useState("");
  /** A confirm the server refused until the operator signs in. */
  const [signIn, setSignIn] = useState<{
    requestId: string;
    confirm: { contentHash: string; body?: string };
  } | null>(null);
  /** Requests with a triage job queued or running. */
  const [triaging, setTriaging] = useState<Set<string>>(new Set());
  // Held in a ref so a new callback identity never replays a stream frame.
  const changed = useRef(onchanged);
  changed.current = onchanged;

  const load = useCallback(async () => {
    const [c, r] = await Promise.allSettled([
      fetchInboxComments(draftId),
      fetchInboxRequests(draftId, filter),
    ]);
    if (c.status === "fulfilled") setGroups(c.value);
    if (r.status === "fulfilled") setRequests(r.value.requests);
    const failed = [c, r].find((x) => x.status === "rejected");
    setError(failed ? ((failed as PromiseRejectedResult).reason as Error).message : "");
  }, [draftId, filter]);

  useEffect(() => {
    setGroups(EMPTY);
    setRequests([]);
    setTriaging(new Set());
    setSignIn(null);
    void load();
  }, [load]);

  useEffect(() => {
    if (!lastJob || lastJob.draftId !== draftId || lastJob.kind !== "triage") return;
    const rid = lastJob.requestId;
    const live = lastJob.status === "queued" || lastJob.status === "running";
    if (rid) {
      setTriaging((prev) => {
        const next = new Set(prev);
        if (live) next.add(rid);
        else next.delete(rid);
        return next;
      });
    }
    if (!live) {
      void load();
      changed.current();
    }
  }, [lastJob, draftId, load]);

  /** Run a decision, then re-read; a stale one re-reads too, so the card
   *  shows what changed before the operator tries again. */
  const decide = async (fn: () => Promise<unknown>) => {
    try {
      await fn();
    } catch (err) {
      if (isStale(err)) void load();
      throw err;
    }
    await load();
    changed.current();
  };

  const route = useInboxRoute();
  const fullRequestId = route.full && route.item === draftId ? route.request : null;

  /** Confirm, using the operator token for a solution problem. A missing
   *  session opens the sign-in dialog and leaves the card's text in place.
   *  A worktree confirm omits the operator option so it keeps the control token. */
  const submitConfirm = async (
    requestId: string,
    confirm: { contentHash: string; body?: string },
    origin?: InboxRequest["origin"],
  ) => {
    try {
      if (origin === "solution_problem") {
        await confirmInboxRequest(draftId, requestId, confirm, { operator: true });
      } else {
        await confirmInboxRequest(draftId, requestId, confirm);
      }
    } catch (err) {
      if (isOperatorRequired(err)) setSignIn({ requestId, confirm });
      throw err;
    }
  };

  /** After the dialog has a session, resubmit that confirm with the operator token. */
  const resubmitAfterSignIn = async () => {
    if (!signIn) return;
    const pending = signIn;
    await confirmInboxRequest(draftId, pending.requestId, pending.confirm, {
      operator: true,
    });
    setSignIn(null);
    try {
      await load();
      changed.current();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  };

  /** The operator's decisions for one request, shared by the sidebar card and
   *  its full-screen view. */
  const actions = (requestId: string) => ({
    onconfirm: (c: { contentHash: string; body?: string }) =>
      decide(() =>
        submitConfirm(requestId, c, requests.find((r) => r.requestId === requestId)?.origin),
      ),
    onreject: (reason: string) => decide(() => rejectInboxRequest(draftId, requestId, reason)),
    onredeliver: () => decide(() => redeliverInboxRequest(draftId, requestId)),
    onretry: () =>
      decide(async () => {
        await retryInboxTriage(draftId, requestId);
        setTriaging((prev) => new Set(prev).add(requestId));
      }),
    ondismiss: () => decide(() => dismissInboxRequest(draftId, requestId)),
    onarchive: () => decide(() => archiveInboxRequest(draftId, requestId)),
    onretrynotice: () => decide(() => retryInboxNotice(draftId, requestId)),
    onhistory: () => fetchInboxRequestHistory(draftId, requestId),
  });

  const flagged = requests.some((r) => r.flagged);
  const commentCount =
    groups.overall.length +
    groups.worktrees.reduce((n, w) => n + w.comments.length, 0);

  const tabClass = (t: Tab) =>
    `flex-1 h-9 text-xs cursor-pointer border-b-2 ${
      tab === t
        ? "border-accent text-primary"
        : "border-transparent text-muted hover:text-primary"
    }`;

  return (
    <aside className="w-[360px] shrink-0 border-l border-edge bg-sidebar flex flex-col min-h-0">
      {fullRequestId && (
        <RequestItemFullscreen
          draftId={draftId}
          requestId={fullRequestId}
          triaging={triaging.has(fullRequestId)}
          onClose={() => closeFullscreen(draftId)}
          {...actions(fullRequestId)}
        />
      )}
      <div role="tablist" className="flex border-b border-edge">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "requests"}
          className={tabClass("requests")}
          onClick={() => setTab("requests")}
        >
          Requests <span className="text-muted">{requests.length}</span>
          {flagged && (
            <span
              className="inline-block ml-1 h-1.5 w-1.5 rounded-full bg-danger align-middle"
              title="A request needs you"
            />
          )}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "comments"}
          className={tabClass("comments")}
          onClick={() => setTab("comments")}
        >
          Comments <span className="text-muted">{commentCount}</span>
        </button>
      </div>
      {error && (
        <p className="m-0 px-3 py-2 text-[11px] text-danger border-b border-edge" role="alert">
          {error}
        </p>
      )}
      {tab === "requests" ? (
        <div className="flex-1 min-h-0 overflow-y-auto p-3 flex flex-col gap-2">
          <div role="group" aria-label="Filter requests" className="flex gap-1">
            {FILTERS.map((f) => (
              <button
                key={f.id}
                type="button"
                aria-pressed={filter === f.id}
                onClick={() => setFilter(f.id)}
                className={`h-6 px-2 rounded-md border text-[11px] cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent ${
                  filter === f.id
                    ? "border-accent text-accent bg-accent/10"
                    : "border-edge text-muted hover:text-primary"
                }`}
              >
                {f.label}
              </button>
            ))}
          </div>
          {requests.length === 0 && (
            <p className="m-0 text-[11px] text-muted">
              {filter === "all" ? (
                <>
                  No requests. Worktree agents raise them with{" "}
                  <code>sebenza-agentctl request</code>.
                </>
              ) : (
                "No requests match this filter."
              )}
            </p>
          )}
          <fieldset disabled={readOnly} className="contents">
            {requests.map((r) => (
              <InboxRequestCard
                key={r.requestId}
                request={r}
                triaging={triaging.has(r.requestId)}
                onOpenFullscreen={() => openFullscreen(draftId, { request: r.requestId })}
                {...actions(r.requestId)}
              />
            ))}
          </fieldset>
        </div>
      ) : (
        <div className="flex-1 min-h-0">
          <InboxComments
            groups={groups}
            worktrees={worktrees}
            onpost={async (body, worktree, deliver) => {
              const { comment } = await postInboxComment(
                draftId,
                body,
                worktree,
                deliver,
              );
              await load();
              return comment;
            }}
            onredeliver={async (eventId) => {
              await redeliverInboxComment(draftId, eventId);
              await load();
            }}
            onredact={async (eventId) => {
              await redactInboxComment(draftId, eventId, { operator: readOnly });
              await load();
            }}
            readOnly={readOnly}
          />
        </div>
      )}
      {signIn && (
        <OperatorSignInDialog onclose={() => setSignIn(null)} onsignedin={resubmitAfterSignIn} />
      )}
    </aside>
  );
}
