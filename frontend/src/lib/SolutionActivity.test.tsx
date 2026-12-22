import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import DesignTab from "./DesignTab";
import SolutionActivity, { formatElapsed } from "./SolutionActivity";
import type { JobRun, SolutionJob, SolutionStreamCallbacks } from "./solutionApi";
import { fakeApi, view } from "./solutionTestApi";

afterEach(cleanup);

const T0 = "2026-12-07T10:00:00Z";

function run(over: Partial<JobRun> = {}): JobRun {
  return {
    runId: "role:01ID:system-analyst:R1",
    attempt: 1,
    repairReason: null,
    agent: "claude",
    model: "claude-opus-5-5",
    limitSecs: 600,
    status: "running",
    startedAt: T0,
    finishedAt: null,
    detail: null,
    loggedMessages: 0,
    ...over,
  };
}

function job(over: Partial<SolutionJob> = {}): SolutionJob {
  return {
    jobId: "01JOB",
    itemId: "01ID",
    action: "start_design",
    status: "running",
    startedAt: T0,
    finishedAt: null,
    steps: [{ step: "analyst", status: "running", startedAt: T0, finishedAt: null, runs: [run()] }],
    failure: null,
    warnings: [],
    ...over,
  };
}

/** A fake stream the test drives: it records the callbacks it was given. */
function fakeStream() {
  const handle: { cb?: SolutionStreamCallbacks; closed: boolean } = { closed: false };
  const stream = vi.fn((_id: string, cb: SolutionStreamCallbacks) => {
    handle.cb = cb;
    return () => {
      handle.closed = true;
    };
  });
  return { stream, handle };
}

const failed = job({
  status: "failed",
  finishedAt: "2026-12-07T10:10:00Z",
  steps: [
    {
      step: "reviewer",
      status: "failed",
      startedAt: T0,
      finishedAt: "2026-12-07T10:10:00Z",
      runs: [
        run({
          runId: "role:01ID:solution-reviewer:R9",
          status: "failed",
          finishedAt: "2026-12-07T10:10:00Z",
          detail: {
            exitCode: 1,
            signal: null,
            timedOut: false,
            elapsedMs: 4200,
            limitSecs: 600,
            resultSubtype: null,
            numTurns: null,
            agentError: null,
            stderrTail: "Invalid API key · Please run /login",
            unparsedLines: 0,
            lastUnparsedLine: null,
            replyExcerpt: null,
          },
        }),
      ],
    },
  ],
  failure: {
    code: "agent_failed",
    step: "reviewer",
    summary: "The solution reviewer failed: the CLI exited with status 1; stderr: Invalid API key · Please run /login.",
    hint: "The claude CLI does not appear to be signed in, or its credentials were rejected.",
    detail: null,
  },
});
failed.failure!.detail = failed.steps[0].runs[0].detail;

describe("SolutionActivity", () => {
  it("formats elapsed time", () => {
    expect(formatElapsed(4_200)).toBe("4s");
    expect(formatElapsed(95_000)).toBe("1m 35s");
  });

  it("streams the running agent's reasoning, collapsed until opened", async () => {
    const { stream, handle } = fakeStream();
    const api = fakeApi({ stream });
    render(<SolutionActivity draftId="01ID" api={api} initial={job()} />);
    expect(stream).toHaveBeenCalledWith("01ID", expect.anything());

    const steps = screen.getByRole("list", { name: "Steps" });
    expect(within(steps).getByRole("button", { name: /System analyst/ })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("Waiting for the agent's first output…")).toBeInTheDocument();

    act(() => {
      handle.cb!.onJob(job());
      handle.cb!.onRunEvent("role:01ID:system-analyst:R1", {
        type: "messageDelta",
        revision: 1,
        conversationId: "role:01ID:system-analyst:R1",
        turnId: "t",
        itemId: "m:0",
        kind: "thinking",
        order: 1,
        delta: "Weighing the invoice flows",
      });
      handle.cb!.onRunEvent("role:01ID:system-analyst:R1", {
        type: "messageDelta",
        revision: 2,
        conversationId: "role:01ID:system-analyst:R1",
        turnId: "t",
        itemId: "m:1",
        kind: "text",
        order: 2,
        delta: "Drafting requirements",
      });
    });

    const reasoning = screen.getByRole("group", { name: "Reasoning" });
    expect(reasoning).not.toHaveAttribute("open");
    expect(within(reasoning).getByText(/Reasoning: Weighing the invoice flows/)).toBeInTheDocument();
    await userEvent.click(within(reasoning).getByText(/Reasoning:/));
    expect(reasoning).toHaveAttribute("open");
    expect(screen.getByText("Drafting requirements")).toBeInTheDocument();
    expect(screen.getByText(/of 10m 00s allowed/)).toBeInTheDocument();
  });

  it("tells the parent when a job it watched ends", () => {
    const { stream, handle } = fakeStream();
    const onJobEnded = vi.fn();
    render(<SolutionActivity draftId="01ID" api={fakeApi({ stream })} initial={job()} onJobEnded={onJobEnded} />);
    act(() => handle.cb!.onJob(job()));
    expect(onJobEnded).not.toHaveBeenCalled();
    act(() => handle.cb!.onJob(job({ status: "succeeded", finishedAt: T0 })));
    expect(onJobEnded).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Design finished")).toBeInTheDocument();
  });

  it("explains a failure and shows its evidence on request", async () => {
    render(<SolutionActivity draftId="01ID" api={fakeApi()} initial={failed} />);
    const alert = screen.getByRole("alert");
    expect(within(alert).getByText(failed.failure!.summary)).toBeInTheDocument();
    expect(within(alert).getByText(/does not appear to be signed in/)).toBeInTheDocument();
    await userEvent.click(within(alert).getByText("Details (agent_failed)"));
    expect(within(alert).getByLabelText("stderr")).toHaveTextContent("Invalid API key");
    expect(within(alert).getByText("Exit code").nextSibling).toHaveTextContent("1");
  });

  it("reads a finished run from its persisted log", async () => {
    const runLog = vi.fn().mockResolvedValue({
      messages: [
        { role: "user", kind: "text", text: "ROLE: solution-reviewer\n…" },
        { role: "assistant", kind: "thinking", text: "Checking the affected projects" },
        { role: "assistant", kind: "toolUse", text: '{"path":"design.md"}', toolName: "Read", toolCallId: "c1" },
        { role: "user", kind: "toolResult", text: "# Design", toolCallId: "c1" },
      ],
    });
    render(<SolutionActivity draftId="01ID" api={fakeApi({ runLog })} initial={failed} />);
    expect(await screen.findByRole("group", { name: "Tool Read" })).toBeInTheDocument();
    expect(runLog).toHaveBeenCalledWith("01ID", "01JOB", "role:01ID:solution-reviewer:R9");
    expect(screen.getByRole("group", { name: "Prompt" })).toHaveTextContent(/Prompt sent/);
    expect(screen.getByRole("group", { name: "Reasoning" })).toHaveTextContent(/Checking the affected projects/);
  });

  it("reopens an earlier job", async () => {
    const older = job({ jobId: "01OLD", status: "failed", action: "next_round", steps: [], failure: { ...failed.failure!, summary: "The old one failed." } });
    const jobs = vi.fn().mockResolvedValue({ jobs: [failed, older] });
    render(<SolutionActivity draftId="01ID" api={fakeApi({ jobs })} initial={failed} />);
    await userEvent.click(screen.getByText("Earlier jobs"));
    await userEvent.click(await screen.findByRole("button", { name: /Review round/ }));
    expect(screen.getByText("The old one failed.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Back to the latest job" }));
    expect(screen.getByText(failed.failure!.summary)).toBeInTheDocument();
  });
});

// TS-70: a handover approval runs as a `convert` job; finished or
// interrupted, it is labelled like any other job, its step too.
describe("convert jobs", () => {
  it("labels a finished and an interrupted conversion", async () => {
    const step = { step: "convert", status: "succeeded" as const, startedAt: T0, finishedAt: T0, runs: [] };
    const done = job({ jobId: "01CV1", action: "convert", status: "succeeded", finishedAt: T0, steps: [step] });
    const cut = job({ jobId: "01CV2", action: "convert", status: "interrupted", finishedAt: T0, steps: [{ ...step, status: "interrupted" as never }] });
    const jobs = vi.fn().mockResolvedValue({ jobs: [done, cut] });
    render(<SolutionActivity draftId="01ID" api={fakeApi({ jobs })} initial={done} />);
    expect(screen.getByText(/Worktree conversion finished/)).toBeInTheDocument();
    expect(screen.getAllByText("Worktree conversion").length).toBeGreaterThan(0);
    await userEvent.click(screen.getByText("Earlier jobs"));
    const earlier = within(screen.getByText("Earlier jobs").closest("details") as HTMLElement);
    expect(await earlier.findAllByRole("button", { name: /Worktree conversion/ })).toHaveLength(2);
    await userEvent.click(earlier.getAllByRole("button", { name: /Worktree conversion/ })[1]);
    expect(screen.getByText(/Worktree conversion interrupted/)).toBeInTheDocument();
  });
});

describe("DesignTab job controls", () => {
  it("disables the actions while one is being sent", async () => {
    let release!: () => void;
    const startDesign = vi.fn(() => new Promise<void>((r) => (release = r)));
    const api = fakeApi({ startDesign });
    render(<DesignTab draftId="01ID" api={api} pollMs={60_000} />);
    const start = await screen.findByRole("button", { name: "Start design" });
    await userEvent.click(start);
    expect(start).toBeDisabled();
    await userEvent.click(start);
    expect(startDesign).toHaveBeenCalledTimes(1);
    await act(async () => release());
    await waitFor(() => expect(start).not.toBeDisabled());
  });

  it("shows the job's activity and polls quickly only when the stream is down", async () => {
    const intervals = vi.spyOn(window, "setInterval");
    try {
      const { stream, handle } = fakeStream();
      const running = view({ job: { running: true, step: "analyst" }, jobRecord: job() }, { phase: "designing" });
      render(<DesignTab draftId="01ID" api={fakeApi({ view: vi.fn().mockResolvedValue(running), stream })} pollMs={1_000} />);
      expect(await screen.findByRole("region", { name: "Job activity" })).toBeInTheDocument();
      expect(screen.getByText(/Working: System analyst/)).toBeInTheDocument();
      const pollDelay = () => intervals.mock.calls.map((c) => c[1]).filter((d) => d === 1_000 || d === 4_000).at(-1);
      // Before the stream speaks: the normal rate.
      expect(pollDelay()).toBe(1_000);
      act(() => handle.cb!.onJob(job()));
      await waitFor(() => expect(pollDelay()).toBe(4_000));
      act(() => handle.cb!.onDown());
      await waitFor(() => expect(pollDelay()).toBe(1_000));
    } finally {
      intervals.mockRestore();
    }
  });
});
