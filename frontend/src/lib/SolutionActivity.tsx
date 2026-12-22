import { useEffect, useMemo, useRef, useState } from "react";
import { renderCommentMarkdown } from "./inboxMarkdown";
import {
  buildTranscriptItems,
  isVisibleTranscriptMessage,
  messageKind,
  toolStatusLabel,
  type TranscriptItem,
} from "./transcript-items";
import type { AgentsUiConversationMessage, AgentsUiConversationState } from "./types";
import {
  applyConversationMessageDelta,
  applyConversationMessageUpsert,
  applyConversationStatus,
} from "./worktree-conversation";
import type {
  JobFailure,
  JobRun,
  JobStatus,
  JobStep,
  RunDetail,
  RunLogMessage,
  SolutionApi,
  SolutionJob,
} from "./solutionApi";

const STEP_LABELS: Record<string, string> = {
  analyst: "System analyst",
  architect: "Solutions architect",
  reviewer: "Solution reviewer",
  report: "Coordinator report",
  coordinator: "Coordinator",
  handover: "Handover drafting",
  convert: "Worktree conversion",
};

const ACTION_LABELS: Record<string, string> = {
  start_design: "Design",
  next_round: "Review round",
  new_cycle: "New review cycle",
  coordinator: "Coordinator reply",
  draft_handovers: "Handover drafting",
  convert: "Worktree conversion",
};

export const stepLabel = (step: string) => STEP_LABELS[step] ?? step;
const actionLabel = (action: string) => ACTION_LABELS[action] ?? action;

/** `95_000` -> `1m 35s`. */
export function formatElapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  return s >= 60 ? `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s` : `${s}s`;
}

function elapsedOf(startedAt: string, finishedAt: string | null, now: number): number {
  const start = Date.parse(startedAt);
  const end = finishedAt ? Date.parse(finishedAt) : now;
  return Number.isNaN(start) || Number.isNaN(end) ? 0 : end - start;
}

function StatusIcon({ status }: { status: JobStatus }) {
  if (status === "running") return <span className="spinner" aria-hidden="true" />;
  const glyph = status === "succeeded" ? "✓" : status === "interrupted" ? "⏸" : "✕";
  const tone = status === "succeeded" ? "text-success" : status === "interrupted" ? "text-warning" : "text-danger";
  return (
    <span aria-hidden="true" className={tone}>
      {glyph}
    </span>
  );
}

function emptyConversation(runId: string): AgentsUiConversationState {
  return { provider: "claudeCode", conversationId: runId, cwd: "", running: true, activeTurnId: null, messages: [] };
}

/** A persisted log line as a conversation message, so one renderer serves both. */
function fromLog(m: RunLogMessage, order: number): AgentsUiConversationMessage {
  const truncated = m.kind === "truncated";
  return {
    id: m.id ?? `log-${order}`,
    turnId: "",
    order,
    role: m.role === "user" ? "user" : "assistant",
    kind: m.kind === "truncated" ? "text" : m.kind,
    text: truncated ? `… ${m.text}` : m.text,
    status: "completed",
    createdAt: m.createdAt ?? null,
    ...(m.toolName ? { toolName: m.toolName } : {}),
    ...(m.toolCallId ? { toolCallId: m.toolCallId } : {}),
  };
}

function preview(text: string, chars = 140): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > chars ? `…${flat.slice(flat.length - chars)}` : flat;
}

function FeedItem({ item }: { item: TranscriptItem }) {
  if (item.type === "message") {
    const m = item.message;
    if (messageKind(m) === "thinking") {
      return (
        <details className="text-muted italic" aria-label="Reasoning">
          <summary className="cursor-pointer">Reasoning: {preview(m.text)}</summary>
          <p className="m-0 mt-1 whitespace-pre-wrap">{m.text}</p>
        </details>
      );
    }
    if (m.role === "user") {
      return (
        <details className="text-muted" aria-label="Prompt">
          <summary className="cursor-pointer">Prompt sent ({m.text.length.toLocaleString()} characters)</summary>
          <pre className="m-0 mt-1 max-h-60 overflow-auto whitespace-pre-wrap text-[11px]">{m.text}</pre>
        </details>
      );
    }
    return (
      <div
        className="md-body"
        // Sanitized by renderCommentMarkdown (DOMPurify).
        dangerouslySetInnerHTML={{ __html: renderCommentMarkdown(m.text) }}
      />
    );
  }
  const tool = item.tool;
  const result = item.type === "tool" ? item.result : null;
  return (
    <details className="border border-edge rounded px-2 py-1" aria-label={`Tool ${tool.toolName ?? "call"}`}>
      <summary className="cursor-pointer">
        <span className="font-semibold">{tool.toolName ?? "tool"}</span>{" "}
        <span className="text-muted">
          {result ? "done" : toolStatusLabel(tool).toLowerCase()} · {preview(tool.text, 80)}
        </span>
      </summary>
      <pre className="m-0 mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-[11px]">{tool.text}</pre>
      {result && (
        <pre className="m-0 mt-1 max-h-40 overflow-auto whitespace-pre-wrap text-[11px] text-muted">{result.text}</pre>
      )}
    </details>
  );
}

/** The activity of one run, kept scrolled to the newest item while it runs. */
function RunFeed({ messages, live }: { messages: AgentsUiConversationMessage[]; live: boolean }) {
  const items = useMemo(() => buildTranscriptItems(messages.filter(isVisibleTranscriptMessage)), [messages]);
  const box = useRef<HTMLDivElement | null>(null);
  const pinned = useRef(true);
  useEffect(() => {
    const el = box.current;
    if (el && live && pinned.current) el.scrollTop = el.scrollHeight;
  }, [items, live]);
  if (items.length === 0) {
    return <p className="m-0 text-muted">{live ? "Waiting for the agent's first output…" : "No activity was kept for this run."}</p>;
  }
  return (
    <div
      ref={box}
      role="log"
      aria-live={live ? "polite" : "off"}
      className="flex flex-col gap-2 max-h-96 overflow-y-auto"
      onScroll={(e) => {
        const el = e.currentTarget;
        pinned.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
    >
      {items.map((item) => (
        <FeedItem key={item.key} item={item} />
      ))}
    </div>
  );
}

function detailRows(d: RunDetail): [string, string][] {
  const rows: [string, string][] = [];
  if (d.timedOut) rows.push(["Timed out", `after ${formatElapsed(d.elapsedMs)} (limit ${formatElapsed(d.limitSecs * 1000)})`]);
  else if (d.elapsedMs) rows.push(["Ran for", formatElapsed(d.elapsedMs)]);
  if (d.exitCode !== null) rows.push(["Exit code", String(d.exitCode)]);
  if (d.signal !== null) rows.push(["Killed by signal", String(d.signal)]);
  if (d.resultSubtype) rows.push(["Agent result", d.resultSubtype]);
  if (d.numTurns !== null) rows.push(["Turns used", String(d.numTurns)]);
  if (d.agentError) rows.push(["Agent error", d.agentError]);
  if (d.unparsedLines) rows.push(["Unreadable output lines", String(d.unparsedLines)]);
  return rows;
}

export function FailureCard({ failure }: { failure: JobFailure }) {
  const [copied, setCopied] = useState(false);
  const d = failure.detail;
  return (
    <div role="alert" className="flex flex-col gap-1 border border-danger rounded-md p-2">
      <p className="m-0 text-danger font-semibold">{failure.summary}</p>
      {failure.hint && <p className="m-0">{failure.hint}</p>}
      <details>
        <summary className="cursor-pointer text-muted">Details ({failure.code})</summary>
        <div className="flex flex-col gap-1 mt-1">
          {d && (
            <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
              {detailRows(d).map(([k, v]) => (
                <div key={k} className="contents">
                  <dt className="text-muted">{k}</dt>
                  <dd className="m-0 break-words">{v}</dd>
                </div>
              ))}
            </dl>
          )}
          {d?.stderrTail && (
            <>
              <span className="text-muted">Error output (stderr)</span>
              <pre aria-label="stderr" className="m-0 max-h-48 overflow-auto whitespace-pre-wrap text-[11px] border border-edge rounded p-1">
                {d.stderrTail}
              </pre>
            </>
          )}
          {d?.lastUnparsedLine && (
            <>
              <span className="text-muted">Last unreadable output line</span>
              <pre className="m-0 whitespace-pre-wrap text-[11px]">{d.lastUnparsedLine}</pre>
            </>
          )}
          {d?.replyExcerpt && (
            <>
              <span className="text-muted">The agent's reply</span>
              <pre aria-label="reply" className="m-0 max-h-48 overflow-auto whitespace-pre-wrap text-[11px] border border-edge rounded p-1">
                {d.replyExcerpt}
              </pre>
            </>
          )}
          <button
            type="button"
            className="self-start px-2 py-0.5 rounded border border-edge"
            onClick={() =>
              void navigator.clipboard
                ?.writeText(JSON.stringify(failure, null, 2))
                .then(() => setCopied(true))
                .catch(() => setCopied(false))
            }
          >
            {copied ? "Copied" : "Copy details"}
          </button>
        </div>
      </details>
    </div>
  );
}

function RunHeader({ run, now }: { run: JobRun; now: number }) {
  return (
    <div className="flex flex-wrap items-center gap-2 text-muted">
      <StatusIcon status={run.status} />
      <span>
        {run.agent}
        {run.model ? ` (${run.model})` : ""}
      </span>
      {run.attempt > 1 && (
        <span className="text-warning" title={run.repairReason ?? undefined}>
          attempt {run.attempt}: retrying because {run.repairReason ?? "the first reply was unusable"}
        </span>
      )}
      <span>
        {formatElapsed(elapsedOf(run.startedAt, run.finishedAt, now))}
        {run.status === "running" ? ` of ${formatElapsed(run.limitSecs * 1000)} allowed` : ""}
      </span>
    </div>
  );
}

/**
 * What a solution's design/review job is doing: each step (analyst,
 * architect, reviewer, report) with its time, the running agent's reasoning,
 * replies and tool calls as they stream, a failure explained with its
 * evidence, and earlier jobs to reopen.
 */
export default function SolutionActivity({
  draftId,
  api,
  initial,
  onJobEnded,
  onStreamState,
}: {
  draftId: string;
  api: SolutionApi;
  /** The latest job from the solution view, shown until the stream speaks. */
  initial: SolutionJob | null | undefined;
  /** A job the stream saw running has ended: the parent reloads the view. */
  onJobEnded?: () => void;
  /** Whether the live stream is up (the parent polls while it is not). */
  onStreamState?: (up: boolean) => void;
}) {
  const [live, setLive] = useState<SolutionJob | null | undefined>(undefined);
  const [runs, setRuns] = useState<Record<string, AgentsUiConversationState>>({});
  const [logs, setLogs] = useState<Record<string, AgentsUiConversationMessage[] | "loading" | { error: string }>>({});
  const [viewing, setViewing] = useState<SolutionJob | null>(null);
  const [history, setHistory] = useState<SolutionJob[] | null>(null);
  const [selected, setSelected] = useState<number | null>(null);
  const [now, setNow] = useState(() => Date.now());
  const ended = useRef(onJobEnded);
  ended.current = onJobEnded;
  const streamState = useRef(onStreamState);
  streamState.current = onStreamState;

  useEffect(() => {
    let wasRunning: string | null = null;
    const close = api.stream(draftId, {
      onJob: (job) => {
        streamState.current?.(true);
        setLive(job);
        if (job?.status === "running") wasRunning = job.jobId;
        else if (job && wasRunning === job.jobId) {
          wasRunning = null;
          ended.current?.();
        }
      },
      onRunEvent: (runId, event) =>
        setRuns((all) => {
          const cur = all[runId] ?? emptyConversation(runId);
          const next =
            event.type === "messageDelta"
              ? applyConversationMessageDelta(cur, event)
              : event.type === "messageUpsert"
                ? applyConversationMessageUpsert(cur, event)
                : event.type === "conversationStatus"
                  ? applyConversationStatus(cur, event)
                  : cur;
          return next === cur ? all : { ...all, [runId]: next as AgentsUiConversationState };
        }),
      onDown: () => streamState.current?.(false),
    });
    return close;
  }, [api, draftId]);

  // The stream's record wins once it has spoken; the view's until then.
  const latest = live === undefined ? (initial ?? null) : live;
  const job = viewing ?? latest;
  const running = job?.status === "running";

  useEffect(() => {
    if (!running) return;
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, [running]);

  // A new job (or another one opened) shows its newest step.
  const jobId = job?.jobId;
  useEffect(() => setSelected(null), [jobId]);

  const steps = job?.steps ?? [];
  const stepIndex = selected ?? steps.length - 1;
  const step: JobStep | undefined = steps[stepIndex];

  // Finished runs are read from their persisted log.
  useEffect(() => {
    if (!job || !step) return;
    for (const run of step.runs) {
      if (run.status === "running" || logs[run.runId] !== undefined) continue;
      setLogs((l) => ({ ...l, [run.runId]: "loading" }));
      api
        .runLog(draftId, job.jobId, run.runId)
        .then((r) => setLogs((l) => ({ ...l, [run.runId]: r.messages.map(fromLog) })))
        .catch((e: Error) => setLogs((l) => ({ ...l, [run.runId]: { error: e.message } })));
    }
  }, [api, draftId, job, step, logs]);

  if (!job) return null;

  const messagesFor = (run: JobRun): AgentsUiConversationMessage[] | string => {
    const log = logs[run.runId];
    const stream = runs[run.runId]?.messages;
    if (run.status !== "running" && Array.isArray(log)) return log;
    if (stream) return stream;
    if (log && typeof log === "object" && "error" in log) return `The run's activity could not be loaded: ${log.error}`;
    return run.status === "running" ? [] : "Loading the run's activity…";
  };

  return (
    <section aria-label="Job activity" className="flex flex-col gap-2 border border-edge rounded-md p-2">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-semibold">
          {actionLabel(job.action)}
          {running ? " in progress" : job.status === "succeeded" ? " finished" : job.status === "interrupted" ? " interrupted" : " failed"}
        </span>
        <span className="text-muted">{formatElapsed(elapsedOf(job.startedAt, job.finishedAt, now))}</span>
        {viewing && (
          <button type="button" className="ml-auto px-2 py-0.5 rounded border border-edge" onClick={() => setViewing(null)}>
            Back to the latest job
          </button>
        )}
      </div>

      <ol aria-label="Steps" className="m-0 p-0 list-none flex flex-wrap items-center gap-1">
        {steps.map((s, i) => (
          <li key={`${s.step}-${i}`} className="flex items-center gap-1">
            {i > 0 && <span aria-hidden="true" className="text-muted">→</span>}
            <button
              type="button"
              aria-pressed={i === stepIndex}
              className={`flex items-center gap-1 px-2 py-0.5 rounded border ${i === stepIndex ? "border-accent" : "border-edge"}`}
              onClick={() => setSelected(i)}
            >
              <StatusIcon status={s.status} />
              <span>{stepLabel(s.step)}</span>
              <span className="text-muted">{formatElapsed(elapsedOf(s.startedAt, s.finishedAt, now))}</span>
              {s.runs.length > 1 && <span className="text-warning">×{s.runs.length}</span>}
            </button>
          </li>
        ))}
      </ol>

      {job.failure && <FailureCard failure={job.failure} />}
      {job.warnings.length > 0 && (
        <ul aria-label="Warnings" className="m-0 pl-4 text-warning">
          {job.warnings.map((w, i) => (
            <li key={i}>{w}</li>
          ))}
        </ul>
      )}

      {step && (
        <div aria-label={`${stepLabel(step.step)} activity`} className="flex flex-col gap-2">
          {step.runs.length === 0 && (
            <p className="m-0 text-muted">{step.status === "running" ? "Starting the agent…" : "This step ran no agent."}</p>
          )}
          {step.runs.map((run) => {
            const messages = messagesFor(run);
            return (
              <div key={run.runId} className="flex flex-col gap-1">
                <RunHeader run={run} now={now} />
                {typeof messages === "string" ? (
                  <p className="m-0 text-muted">{messages}</p>
                ) : (
                  <RunFeed messages={messages} live={run.status === "running"} />
                )}
              </div>
            );
          })}
        </div>
      )}

      <details
        onToggle={(e) => {
          if ((e.currentTarget as HTMLDetailsElement).open && history === null) {
            void api
              .jobs(draftId)
              .then((r) => setHistory(r.jobs))
              .catch(() => setHistory([]));
          }
        }}
      >
        <summary className="cursor-pointer text-muted">Earlier jobs</summary>
        {history === null ? (
          <p className="m-0 text-muted">Loading…</p>
        ) : history.length === 0 ? (
          <p className="m-0 text-muted">No earlier jobs.</p>
        ) : (
          <ul className="m-0 p-0 list-none flex flex-col gap-1 mt-1">
            {history.map((h) => (
              <li key={h.jobId}>
                <button
                  type="button"
                  aria-pressed={job.jobId === h.jobId}
                  className="flex items-center gap-2 px-2 py-0.5 rounded border border-edge"
                  onClick={() => setViewing(h.jobId === latest?.jobId ? null : h)}
                >
                  <StatusIcon status={h.status} />
                  <span>{actionLabel(h.action)}</span>
                  <span className="text-muted">{new Date(h.startedAt).toLocaleString()}</span>
                  {h.failure && <span className="text-danger">{h.failure.code}</span>}
                </button>
              </li>
            ))}
          </ul>
        )}
      </details>
    </section>
  );
}
