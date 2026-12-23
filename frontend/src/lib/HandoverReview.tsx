// One project's handover under review, in the normal card or full screen
// (FR-11, FR-15, FR-16). Full screen is a mode of the same review: both modes
// read and write the same review store, so the instruction edit, the reject
// form and the reading position carry across. Full screen is the URL
// `&handover=<slug>&view=full` (fullscreen_request_20261119); leaving it is a
// visible button, Esc (after any open dialog) or browser Back.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import ChatPanel from "./ChatPanel";
import { useEscLayer } from "./escStack";
import { closeFullscreen, focusOpener, openFullscreen, useInboxRoute } from "./fullscreenRoute";
import { renderDraftMarkdown } from "./inboxMarkdown";
import ReviewControls, { focusRing } from "./ReviewControls";
import { useHandoverReview } from "./reviewStore";
import AgentPicker from "./AgentPicker";
import { pairProblem } from "./agentPair";
import {
  ApiRefusal,
  type AgentProfile,
  type ChatThread,
  type FactoryAgent,
  type HandoverCard,
  type SolutionApi,
} from "./solutionApi";

function message(e: unknown): string {
  if (e instanceof ApiRefusal) return e.code ? `${e.message} (${e.code})` : e.message;
  return (e as Error).message;
}

export default function HandoverReview({
  draftId,
  handover: h,
  api,
  designApprovalValid,
  onchanged,
  readOnly = false,
}: {
  draftId: string;
  handover: HandoverCard;
  api: SolutionApi;
  designApprovalValid: boolean;
  /** A closed solution: read the instruction, change nothing. */
  readOnly?: boolean;
  /** Re-read the solution after an action. */
  onchanged: () => void | Promise<void>;
}) {
  const [review, patch] = useHandoverReview(draftId, h.slug);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const route = useInboxRoute();
  const full = route.full && route.item === draftId && route.handover === h.slug && !route.request;
  /** The chat thread, or null while chat is unavailable (503): no entry point. */
  const [chat, setChat] = useState<ChatThread | null>(null);
  const [chatChecked, setChatChecked] = useState(false);
  /** The worktree's agent pair, when the operator opens the picker; until
   *  then the daemon uses the item's designer and project reviewer. */
  const [pairOpen, setPairOpen] = useState(false);
  const [pairAgents, setPairAgents] = useState<FactoryAgent[]>([]);
  const [work, setWork] = useState<AgentProfile | null>(null);
  const [reviewer, setReviewer] = useState<AgentProfile | null>(null);

  const openPair = async () => {
    setPairOpen((open) => !open);
    if (pairOpen || work) return;
    try {
      const [agents, item] = await Promise.all([api.agents(), api.itemAgents(draftId)]);
      setPairAgents(agents.agents);
      setWork(item.effective?.designer ?? null);
      setReviewer(item.effective?.projectReviewer ?? null);
    } catch (e) {
      setError(message(e));
    }
  };
  const canApprove = h.status === "drafted" || h.status === "deferred";
  const pairIssue = work && reviewer ? pairProblem(work, reviewer) : null;

  useEffect(() => {
    let live = true;
    api
      .chat(draftId, h.slug)
      .then((r) => live && setChat(r.chat))
      .catch(() => live && setChat(null))
      .finally(() => live && setChatChecked(true));
    return () => {
      live = false;
    };
  }, [api, draftId, h.slug]);
  const leave = () => closeFullscreen(draftId);
  useEscLayer("fullscreen", full, leave);
  const wasFull = useRef(full);
  useEffect(() => {
    if (wasFull.current && !full) focusOpener();
    wasFull.current = full;
  }, [full]);

  /** Load the instruction. A pending edit is kept unless `fresh` (after a
   *  save, the saved text is the new baseline). */
  const load = async (fresh = false) => {
    try {
      const d = await api.doc(draftId, `handover/${h.slug}.md`);
      patch({
        doc: { content: d.content, hash: d.hash },
        draft: fresh ? d.content : (review.draft ?? d.content),
      });
    } catch (e) {
      setError(message(e));
    }
  };

  useEffect(() => {
    if (full && !review.doc) void load();
    // Load once on entering full screen; `load` reads the latest state.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [full]);

  const act = async (fn: () => Promise<unknown>, after?: () => void) => {
    setBusy(true);
    setError("");
    try {
      await fn();
      after?.();
    } catch (e) {
      setError(message(e));
    } finally {
      setBusy(false);
    }
    await onchanged();
  };

  const controls = (
    <ReviewControls
      draftId={draftId}
      handover={h}
      designApprovalValid={designApprovalValid}
      busy={busy}
      onapprove={() => {
        if (pairIssue) {
          setError(pairIssue);
          return;
        }
        void act(() =>
          pairOpen && work
            ? api.approveHandover(draftId, h.slug, h.instructionHash, {
                work,
                ...(reviewer ? { reviewer } : {}),
              })
            : api.approveHandover(draftId, h.slug, h.instructionHash),
        );
      }}
      ondefer={() => void act(() => api.deferHandover(draftId, h.slug))}
      onreject={(reason, comment) =>
        void act(
          () => api.rejectHandover(draftId, h.slug, reason, comment),
          () => patch({ rejectOpen: false, comment: "" }),
        )
      }
    />
  );

  const pairButton = (
    <button
      type="button"
      className={`px-2 py-0.5 rounded border border-edge ${focusRing}`}
      aria-expanded={pairOpen}
      title="Choose the worktree's work agent and its reviewer/test agent"
      onClick={() => void openPair()}
    >
      Agents
    </button>
  );

  const pairPanel = pairOpen && (
    <div aria-label="Worktree agents" className="flex flex-col gap-2 border border-edge rounded-md p-2">
      <AgentPicker label="Work agent" agents={pairAgents} value={work} onChange={setWork} />
      <AgentPicker
        label="Reviewer / test agent"
        agents={pairAgents}
        value={reviewer}
        reviewer
        onChange={setReviewer}
      />
      {pairIssue && <p className="m-0 text-warning text-xs">{pairIssue}</p>}
    </div>
  );

  const chatButton = chat ? (
    <button
      type="button"
      className={`px-2 py-0.5 rounded border border-edge ${focusRing}`}
      aria-expanded={review.chatOpen}
      onClick={() => patch({ chatOpen: !review.chatOpen })}
    >
      Chat
    </button>
  ) : chatChecked ? (
    <span className="text-muted" title="The zero-tool check has not passed, so chat is off">
      Chat unavailable
    </span>
  ) : null;

  const chatPanel = chat && review.chatOpen && (
    <ChatPanel
      draftId={draftId}
      slug={h.slug}
      api={api}
      thread={chat}
      onthread={setChat}
      onclose={() => patch({ chatOpen: false })}
    />
  );

  const fullButton = (
    <button
      type="button"
      className={`px-2 py-0.5 rounded border border-edge ${focusRing}`}
      data-fullscreen-opener={`handover:${h.slug}`}
      onClick={() => (full ? leave() : openFullscreen(draftId, { handover: h.slug }))}
    >
      {full ? "Exit full screen" : "Full screen"}
    </button>
  );

  const tooLong = h.words != null && h.wordLimit != null && h.words > h.wordLimit;
  const status = (
    <>
      <span className="font-semibold">{h.slug}</span>
      <span>{h.status}</span>
      {h.words != null && (
        <span className={tooLong ? "text-warning" : "text-muted"}>
          {h.words} words{tooLong && ` (over the ${h.wordLimit}-word target)`}
        </span>
      )}
      {h.copyStale && <span className="text-warning">worktree copy is stale</span>}
      {h.rejection && (
        <span className="text-danger">
          Rejected ({h.rejection.reason}): {h.rejection.comment}
        </span>
      )}
    </>
  );

  const body = review.doc && (
    <Reader
      draftId={draftId}
      slug={h.slug}
      tall={full}
      busy={busy}
      readOnly={readOnly}
      onsave={(content, hash) =>
        void act(async () => {
          await api.editHandover(draftId, h.slug, content, hash);
          await load(true);
        })
      }
    />
  );

  return (
    <>
      <div aria-label={`Handover ${h.slug}`} className="border border-edge rounded-md p-2 flex flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2">
          {status}
          <div className="ml-auto flex flex-wrap gap-2">
            {!full && (
              <>
                <button
                  type="button"
                  className={`px-2 py-0.5 rounded border border-edge ${focusRing}`}
                  onClick={() => void load()}
                >
                  Review
                </button>
                {fullButton}
                {!readOnly && chatButton}
                {!readOnly && canApprove && pairButton}
                {!readOnly && controls}
              </>
            )}
            {full && <span className="text-muted">Open full screen</span>}
          </div>
        </div>
        {!full && pairPanel}
        {!full && error && <p role="alert" className="m-0 text-danger">{error}</p>}
        {!full && chatPanel}
        {!full && body}
      </div>
      {full && (
        <div
          role="region"
          aria-label={`Full-screen handover ${h.slug}`}
          className="fixed inset-0 z-50 bg-surface text-primary flex flex-col gap-3 p-4 overflow-hidden"
        >
          <div className="flex flex-wrap items-center gap-2">
            {status}
            <div className="ml-auto flex flex-wrap gap-2">
              {fullButton}
              {!readOnly && chatButton}
              {!readOnly && canApprove && pairButton}
              {!readOnly && controls}
            </div>
          </div>
          {pairPanel}
          {error && <p role="alert" className="m-0 text-danger">{error}</p>}
          <div className="flex-1 min-h-0 flex gap-3">
            <div className="flex-1 min-h-0 flex flex-col">{body}</div>
            {chatPanel && <div className="w-[28rem] shrink-0 overflow-y-auto">{chatPanel}</div>}
          </div>
        </div>
      )}
    </>
  );
}

/** The instruction, rendered and editable, in a scroller whose position is
 *  kept in the review store (restored on every mount, i.e. on mode change). */
function Reader({
  draftId,
  slug,
  tall,
  busy,
  readOnly,
  onsave,
}: {
  draftId: string;
  slug: string;
  tall: boolean;
  busy: boolean;
  readOnly: boolean;
  onsave: (content: string, hash: string) => void;
}) {
  const [review, patch] = useHandoverReview(draftId, slug);
  const ref = useRef<HTMLDivElement>(null);
  const [html, setHtml] = useState("");
  const content = review.draft ?? review.doc?.content ?? "";

  useLayoutEffect(() => {
    if (ref.current) ref.current.scrollTop = review.scrollTop;
    // Restore once per mount; later scrolls write the store.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    let live = true;
    void renderDraftMarkdown(review.doc?.content ?? "").then((x) => live && setHtml(x));
    return () => {
      live = false;
    };
  }, [review.doc?.content]);

  if (!review.doc) return null;
  return (
    <div
      ref={ref}
      data-testid={`handover-reader-${slug}`}
      onScroll={(e) => patch({ scrollTop: e.currentTarget.scrollTop })}
      className={`flex flex-col gap-2 overflow-y-auto ${tall ? "flex-1 min-h-0" : "max-h-[24rem]"}`}
    >
      <div
        className="md-body text-sm"
        // Sanitized by renderDraftMarkdown (DOMPurify + strict mermaid).
        dangerouslySetInnerHTML={{ __html: html }}
      />
      {!readOnly && (
        <>
          <textarea
            aria-label={`Instruction for ${slug}`}
            className={`w-full rounded-md border border-edge bg-surface p-2 ${tall ? "min-h-[16rem]" : "min-h-[8rem]"}`}
            value={content}
            onChange={(e) => patch({ draft: e.currentTarget.value })}
          />
          <button
            type="button"
            className={`self-start px-2 py-0.5 rounded border border-edge ${focusRing}`}
            disabled={busy}
            onClick={() => onsave(content, review.doc!.hash)}
          >
            Save instruction
          </button>
        </>
      )}
    </div>
  );
}
