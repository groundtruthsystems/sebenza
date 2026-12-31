import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AgentsUiConversationEvent,
  AgentsUiSendMessageResponse,
  AgentsUiWorktreeConversationResponse,
  WorktreeInfo,
} from "./types";

vi.mock("./api", () => ({
  attachWorktreeConversation: vi.fn(),
  connectWorktreeConversationStream: vi.fn(),
  fetchWorktreeConversationHistory: vi.fn(),
  interruptWorktreeConversation: vi.fn(),
  sendWorktreeConversationMessage: vi.fn(),
}));

import MobileChatSurface from "./MobileChatSurface";
import {
  attachWorktreeConversation,
  connectWorktreeConversationStream,
  fetchWorktreeConversationHistory,
  interruptWorktreeConversation,
  sendWorktreeConversationMessage,
} from "./api";

function createWorktree(overrides: Partial<WorktreeInfo> = {}): WorktreeInfo {
  return {
    branch: "feature/mobile-chat",
    kind: "linked",
    label: null,
    archived: false,
    agent: "waiting",
    mux: "✓",
    path: "/repo/__worktrees/feature/mobile-chat",
    dir: "/repo/__worktrees/feature/mobile-chat",
    dirty: false,
    unpushed: false,
    status: "idle",
    feedbackState: "none",
    elapsed: "1m",
    profile: null,
    agentName: "claude",
    agentLabel: "Claude",
    agentTerminalStale: false,
    services: [],
    paneCount: 1,
    prs: [],
    creating: false,
    creationPhase: null,
    source: "ui",
    oneshot: null,
    tabs: [],
    activeTabId: null,
    ...overrides,
  };
}

function createConversationResponse(
  provider: "claudeCode" | "codexAppServer" = "claudeCode",
  overrides: Partial<AgentsUiWorktreeConversationResponse["conversation"]> = {},
): AgentsUiWorktreeConversationResponse {
  return {
    worktree: {
      branch: "feature/mobile-chat",
      path: "/repo/__worktrees/feature/mobile-chat",
      archived: false,
      dirty: false,
      unpushed: false,
      status: "idle",
      services: [],
      prs: [],
      creating: false,
      creationPhase: null,
      agentName: provider === "claudeCode" ? "claude" : "codex",
      agentLabel: provider === "claudeCode" ? "Claude" : "Codex",
      agentTerminalStale: false,
      profile: null,
      mux: true,
      conversation: provider === "claudeCode"
        ? {
            provider: "claudeCode",
            conversationId: "session-1",
            cwd: "/repo/__worktrees/feature/mobile-chat",
            lastSeenAt: "2026-04-15T12:00:00.000Z",
            sessionId: "session-1",
          }
        : {
            provider: "codexAppServer",
            conversationId: "thread-1",
            cwd: "/repo/__worktrees/feature/mobile-chat",
            lastSeenAt: "2026-04-15T12:00:00.000Z",
            threadId: "thread-1",
          },
    },
    conversation: {
      provider,
      conversationId: provider === "claudeCode" ? "session-1" : "thread-1",
      cwd: "/repo/__worktrees/feature/mobile-chat",
      running: false,
      activeTurnId: null,
      messages: [],
      ...overrides,
    },
  };
}

async function emitStreamEvent(event: AgentsUiConversationEvent): Promise<void> {
  const callbacks = vi.mocked(connectWorktreeConversationStream).mock.calls[0]?.[1];
  await act(async () => {
    callbacks?.onEvent(event);
  });
}

describe("MobileChatSurface", () => {
  beforeEach(() => {
    // `shouldAdvanceTime` keeps the fake clock tracking real time so Testing
    // Library's findBy/waitFor polling still fires (it cannot auto-detect
    // vitest fake timers), while advanceTimersByTimeAsync still jumps the clock.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.clearAllMocks();
    vi.mocked(connectWorktreeConversationStream).mockReturnValue(() => {});
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("streams Claude conversations without polling history after sending", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("claudeCode"));
    vi.mocked(sendWorktreeConversationMessage).mockResolvedValue({
      conversationId: "session-1",
      turnId: "turn-1",
      running: true,
      streaming: true,
    } satisfies AgentsUiSendMessageResponse);
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(createConversationResponse("claudeCode"));

    render(<MobileChatSurface worktree={createWorktree()} supportsChat supportsInterrupt />);

    await screen.findByText("No messages yet. Send the first prompt to start this chat.");
    expect(connectWorktreeConversationStream).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Ship it" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    await waitFor(() => {
      expect(sendWorktreeConversationMessage).toHaveBeenCalledWith("feature/mobile-chat", { text: "Ship it" });
    });
    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });
    await screen.findByText("Ship it");

    await vi.advanceTimersByTimeAsync(5000);
    expect(fetchWorktreeConversationHistory).not.toHaveBeenCalled();
  });

  it("reuses one Claude stream across turns instead of reconnecting", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("claudeCode"));
    vi.mocked(sendWorktreeConversationMessage)
      .mockResolvedValueOnce({
        conversationId: "session-1",
        turnId: "turn-1",
        running: true,
        streaming: true,
      } satisfies AgentsUiSendMessageResponse)
      .mockResolvedValueOnce({
        conversationId: "session-1",
        turnId: "turn-2",
        running: true,
        streaming: true,
      } satisfies AgentsUiSendMessageResponse);

    render(<MobileChatSurface worktree={createWorktree()} supportsChat supportsInterrupt />);

    await screen.findByText("No messages yet. Send the first prompt to start this chat.");

    // Turn 1 opens the stream.
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "first" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await screen.findByText("first");
    expect(connectWorktreeConversationStream).toHaveBeenCalledTimes(1);

    // Turn 1 completes — the stream must stay open, not tear down.
    await emitStreamEvent({
      type: "conversationStatus",
      revision: 1,
      conversationId: "session-1",
      running: false,
      activeTurnId: null,
    });

    // Turn 2 must reuse the existing stream. Reconnecting spins up a fresh
    // server-side session that reseeds ordering and interleaves turns into
    // user/user/assistant/assistant.
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "second" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => {
      expect(sendWorktreeConversationMessage).toHaveBeenCalledTimes(2);
    });

    expect(connectWorktreeConversationStream).toHaveBeenCalledTimes(1);
  });

  it("polls Claude history after terminal-routed sends", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("claudeCode"));
    vi.mocked(sendWorktreeConversationMessage).mockResolvedValue({
      conversationId: "session-1",
      turnId: "tmux:turn-1",
      running: true,
      streaming: false,
    } satisfies AgentsUiSendMessageResponse);
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(createConversationResponse("claudeCode", {
      messages: [
        {
          id: "user-1",
          turnId: "turn-1",
          order: 0,
          role: "user",
          kind: "text",
          text: "Ship it",
          status: "completed",
          createdAt: "2026-05-28T10:00:00.000Z",
        },
        {
          id: "assistant-1",
          turnId: "turn-1",
          order: 1,
          role: "assistant",
          kind: "text",
          text: "Done from terminal",
          status: "completed",
          createdAt: "2026-05-28T10:00:01.000Z",
        },
      ],
    }));

    render(<MobileChatSurface worktree={createWorktree()} supportsChat supportsInterrupt />);

    await screen.findByText("No messages yet. Send the first prompt to start this chat.");

    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Ship it" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    await waitFor(() => {
      expect(sendWorktreeConversationMessage).toHaveBeenCalledWith("feature/mobile-chat", { text: "Ship it" });
    });
    await vi.advanceTimersByTimeAsync(1000);

    await waitFor(() => {
      expect(fetchWorktreeConversationHistory).toHaveBeenCalledWith("feature/mobile-chat");
    });
    await screen.findByText("Done from terminal");
  });

  it("does not poll Codex history after sending when the websocket stream is active", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("codexAppServer"));
    vi.mocked(sendWorktreeConversationMessage).mockResolvedValue({
      conversationId: "thread-1",
      turnId: "turn-1",
      running: true,
      streaming: true,
    } satisfies AgentsUiSendMessageResponse);
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(createConversationResponse("codexAppServer"));

    render(<MobileChatSurface worktree={createWorktree({ agentName: "codex" })} supportsChat supportsInterrupt />);

    await screen.findByText("No messages yet. Send the first prompt to start this chat.");
    expect(connectWorktreeConversationStream).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Ship it" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });

    await screen.findByText("Ship it");
    await vi.advanceTimersByTimeAsync(5000);
    expect(fetchWorktreeConversationHistory).not.toHaveBeenCalled();
  });

  it("does not open an idle Codex stream after loading the snapshot", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("codexAppServer"));

    render(<MobileChatSurface worktree={createWorktree({ agentName: "codex" })} supportsChat supportsInterrupt />);

    await screen.findByText("No messages yet. Send the first prompt to start this chat.");

    expect(connectWorktreeConversationStream).not.toHaveBeenCalled();
  });

  it("opens a Codex stream immediately when the snapshot is already running", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("codexAppServer", {
      running: true,
      activeTurnId: "turn-1",
    }));

    render(<MobileChatSurface worktree={createWorktree({ agentName: "codex" })} supportsChat supportsInterrupt />);

    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });
  });

  it("does not duplicate optimistic Codex user messages when the stream upserts the real user item", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("codexAppServer"));
    vi.mocked(sendWorktreeConversationMessage).mockResolvedValue({
      conversationId: "thread-1",
      turnId: "turn-1",
      running: true,
      streaming: true,
    } satisfies AgentsUiSendMessageResponse);

    render(<MobileChatSurface worktree={createWorktree({ agentName: "codex" })} supportsChat supportsInterrupt />);

    await screen.findByText("No messages yet. Send the first prompt to start this chat.");

    fireEvent.change(screen.getByLabelText("Message"), { target: { value: "Ship it" } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));

    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });

    await emitStreamEvent({
      type: "messageUpsert",
      revision: 1,
      conversationId: "thread-1",
      message: {
        id: "user-1",
        turnId: "turn-1",
        order: 0,
        role: "user",
        kind: "text",
        text: "Ship it",
        status: "completed",
        createdAt: "2026-05-28T10:00:00.000Z",
      },
    });

    await waitFor(() => {
      expect(screen.getAllByText("Ship it")).toHaveLength(1);
    });
  });

  it("applies Claude stream deltas", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("claudeCode", {
      running: true,
      activeTurnId: "claude-turn:turn-1",
    }));

    render(<MobileChatSurface worktree={createWorktree()} supportsChat supportsInterrupt />);

    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });

    await emitStreamEvent({
      type: "messageDelta",
      revision: 1,
      conversationId: "session-1",
      turnId: "claude-turn:turn-1",
      itemId: "msg_1:0",
      order: 0,
      delta: "Streaming from Claude",
    });

    await screen.findByText("Streaming from Claude");
  });

  it("ignores stale Codex stream revisions", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("codexAppServer", {
      running: true,
      activeTurnId: "turn-1",
    }));

    render(<MobileChatSurface worktree={createWorktree({ agentName: "codex", agentLabel: "Codex" })} supportsChat supportsInterrupt />);

    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });

    await emitStreamEvent({
      type: "messageDelta",
      revision: 1,
      conversationId: "thread-1",
      turnId: "turn-1",
      itemId: "assistant-1",
      order: 0,
      delta: "Streaming status update",
    });
    await screen.findByText("Streaming status update");

    await emitStreamEvent({
      type: "messageDelta",
      revision: 1,
      conversationId: "thread-1",
      turnId: "turn-1",
      itemId: "assistant-1",
      order: 0,
      delta: " stale",
    });

    await screen.findByText("Streaming status update");
    expect(document.body.textContent).not.toContain("stale");
  });

  it("renders Codex stream events in their explicit order", async () => {
    vi.mocked(attachWorktreeConversation).mockResolvedValue(createConversationResponse("codexAppServer", {
      running: true,
      activeTurnId: "turn-1",
    }));

    render(<MobileChatSurface worktree={createWorktree({ agentName: "codex", agentLabel: "Codex" })} supportsChat supportsInterrupt />);

    await waitFor(() => {
      expect(connectWorktreeConversationStream).toHaveBeenCalledWith(
        "feature/mobile-chat",
        expect.any(Object),
      );
    });

    await emitStreamEvent({
      type: "messageDelta",
      revision: 1,
      conversationId: "thread-1",
      turnId: "turn-1",
      itemId: "assistant-1",
      order: 0,
      delta: "First assistant",
    });
    await emitStreamEvent({
      type: "messageUpsert",
      revision: 2,
      conversationId: "thread-1",
      message: {
        id: "call-1",
        turnId: "turn-1",
        order: 1,
        role: "assistant",
        kind: "toolUse",
        toolName: "shell",
        toolCallId: "call-1",
        text: "pwd",
        status: "completed",
        createdAt: "2026-05-28T10:00:01.000Z",
      },
    });
    await emitStreamEvent({
      type: "messageDelta",
      revision: 3,
      conversationId: "thread-1",
      turnId: "turn-1",
      itemId: "assistant-2",
      order: 2,
      delta: "Second assistant",
    });

    await screen.findByText("First assistant");
    await screen.findByText("Second assistant");

    expect(screen.getByText("First assistant")).toBeInTheDocument();
    expect(screen.getByText("Second assistant")).toBeInTheDocument();
    const text = document.body.textContent ?? "";
    expect(text.indexOf("First assistant")).toBeLessThan(text.indexOf("Completed shell"));
    expect(text.indexOf("Completed shell")).toBeLessThan(text.indexOf("Second assistant"));
  });

  it("polls Claude history for a busy terminal-owned turn and stops when the agent goes idle", async () => {
    const userMessage = {
      id: "user-1",
      turnId: "turn-1",
      order: 0,
      role: "user" as const,
      kind: "text" as const,
      text: "Build the feature",
      status: "completed" as const,
      createdAt: "2026-05-28T10:00:00.000Z",
    };
    vi.mocked(attachWorktreeConversation).mockResolvedValue(
      createConversationResponse("claudeCode", {
        running: false,
        activeTurnId: null,
        messages: [userMessage],
      }),
    );
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(
      createConversationResponse("claudeCode", {
        running: false,
        activeTurnId: null,
        messages: [
          userMessage,
          {
            id: "assistant-1",
            turnId: "turn-1",
            order: 1,
            role: "assistant",
            kind: "text",
            text: "Done from terminal",
            status: "completed",
            createdAt: "2026-05-28T10:00:01.000Z",
          },
        ],
      }),
    );

    const { rerender } = render(
      <MobileChatSurface worktree={createWorktree({ agent: "working", status: "running" })} supportsChat supportsInterrupt />,
    );

    await screen.findByText("Build the feature");
    // A terminal-owned turn has no backend stream to subscribe to.
    expect(connectWorktreeConversationStream).not.toHaveBeenCalled();

    // Polling surfaces the terminal claude's flushed response live.
    await vi.advanceTimersByTimeAsync(1000);
    await waitFor(() => {
      expect(fetchWorktreeConversationHistory).toHaveBeenCalledWith("feature/mobile-chat");
    });
    await screen.findByText("Done from terminal");

    // Polling keeps running while the agent is busy (it must not settle early).
    await vi.advanceTimersByTimeAsync(5000);
    const callsWhileBusy = vi.mocked(fetchWorktreeConversationHistory).mock.calls.length;
    expect(callsWhileBusy).toBeGreaterThan(1);

    // When the run settles and the agent goes idle, polling stops.
    rerender(<MobileChatSurface worktree={createWorktree({ agent: "waiting", status: "idle" })} supportsChat supportsInterrupt />);
    await vi.advanceTimersByTimeAsync(5000);
    expect(vi.mocked(fetchWorktreeConversationHistory).mock.calls.length).toBe(callsWhileBusy);
  });
});

describe("OpenCode chat", () => {
  const session = "ses_root1";

  function response(texts: string[], overrides: Partial<AgentsUiWorktreeConversationResponse["conversation"]> = {}) {
    const base = createConversationResponse("claudeCode");
    return {
      worktree: base.worktree,
      conversation: {
        ...base.conversation,
        provider: "opencode" as const,
        conversationId: session,
        messages: texts.map((text, order) => ({
          id: `msg_${order}`,
          turnId: "msg_0",
          order,
          role: order % 2 === 0 ? ("user" as const) : ("assistant" as const),
          text,
          status: "completed" as const,
          createdAt: null,
          kind: "text" as const,
        })),
        ...overrides,
      },
    };
  }

  function opencodeWorktree(overrides: Partial<WorktreeInfo> = {}): WorktreeInfo {
    return createWorktree({ agentName: "opencode", agentLabel: "OpenCode", ...overrides });
  }

  const sent = { conversationId: session, turnId: "opencode-turn:1", running: true, streaming: true } as const;
  const idle = (revision: number): AgentsUiConversationEvent => ({
    type: "conversationStatus", revision, conversationId: session, running: false, activeTurnId: null,
  });

  async function send(text: string): Promise<void> {
    fireEvent.change(screen.getByLabelText("Message"), { target: { value: text } });
    fireEvent.click(screen.getByRole("button", { name: "Send" }));
    await waitFor(() => expect(sendWorktreeConversationMessage).toHaveBeenCalled());
  }

  beforeEach(() => {
    vi.clearAllMocks();
    vi.mocked(connectWorktreeConversationStream).mockReturnValue(() => {});
    vi.mocked(attachWorktreeConversation).mockResolvedValue(response([]));
    vi.mocked(sendWorktreeConversationMessage).mockResolvedValue(sent);
  });
  afterEach(cleanup);

  it("names the session, connects at once, and replaces the live view with history after a turn", async () => {
    vi.mocked(sendWorktreeConversationMessage).mockResolvedValue({ ...sent, note: "The reply may be shared" });
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(response(["hi", "typed in the terminal", "x", "hello"]));
    render(<MobileChatSurface worktree={opencodeWorktree()} supportsChat supportsInterrupt />);
    await screen.findByText(session);
    expect(connectWorktreeConversationStream).toHaveBeenCalledTimes(1);

    await send("hi");
    await screen.findByText("The reply may be shared");
    await emitStreamEvent({
      type: "messageUpsert", revision: 1, conversationId: session,
      message: { id: "prt_1", turnId: sent.turnId, order: 1_000_001, role: "assistant", kind: "text", text: "live only", status: "completed", createdAt: null },
    });
    await screen.findByText("live only");
    await emitStreamEvent(idle(2));

    await screen.findByText("hello");
    screen.getByText("typed in the terminal");
    expect(screen.queryByText("live only")).toBeNull();
    expect(screen.queryByText("The reply may be shared")).toBeNull();
    expect(screen.getAllByText("hi")).toHaveLength(1);
    expect(connectWorktreeConversationStream).toHaveBeenCalledTimes(1);
  });

  it("keeps the turn's error through the reload", async () => {
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(response(["hi"]));
    render(<MobileChatSurface worktree={opencodeWorktree()} supportsChat supportsInterrupt />);
    await screen.findByText(session);
    await send("hi");
    await emitStreamEvent({ type: "error", message: "OpenCode stopped" });
    await emitStreamEvent(idle(1));
    await waitFor(() => expect(fetchWorktreeConversationHistory).toHaveBeenCalled());
    await screen.findByText("OpenCode stopped");
    expect(screen.queryByRole("button", { name: "Interrupt" })).toBeNull();
  });

  it("does not stay running when a turn ends before the send returns", async () => {
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(response(["hi", "quick"]));
    let resolve!: (r: AgentsUiSendMessageResponse) => void;
    vi.mocked(sendWorktreeConversationMessage).mockReturnValue(new Promise((r) => { resolve = r; }));
    render(<MobileChatSurface worktree={opencodeWorktree()} supportsChat supportsInterrupt />);
    await screen.findByText(session);
    await send("hi");
    await emitStreamEvent(idle(1));
    await act(async () => resolve(sent));
    await screen.findByText("quick");
    expect(screen.queryByRole("button", { name: "Interrupt" })).toBeNull();
  });

  it("keeps the turn and its interrupt button when the service cannot be reached", async () => {
    vi.mocked(interruptWorktreeConversation).mockRejectedValue(new Error("The OpenCode service is not running"));
    render(<MobileChatSurface worktree={opencodeWorktree()} supportsChat supportsInterrupt />);
    await screen.findByText(session);
    await send("hi");
    fireEvent.click(await screen.findByRole("button", { name: "Interrupt" }));
    await screen.findByText("The OpenCode service is not running");
    screen.getByRole("button", { name: "Interrupt" });
  });

  it("offers to interrupt a terminal turn, still sends, and shows that turn when it ends", async () => {
    vi.mocked(fetchWorktreeConversationHistory).mockResolvedValue(response(["from the terminal", "done"]));
    const { rerender } = render(<MobileChatSurface worktree={opencodeWorktree({ agent: "working" })} supportsChat supportsInterrupt />);
    await screen.findByText(/started outside this chat/);
    screen.getByRole("button", { name: "Interrupt" });
    screen.getByRole("button", { name: "Send" });
    rerender(<MobileChatSurface worktree={opencodeWorktree({ agent: "waiting" })} supportsChat supportsInterrupt />);
    await screen.findByText("from the terminal");
    expect(screen.queryByText(/started outside this chat/)).toBeNull();
  });

  it("offers no interrupt, for its own turn or a terminal's, where the agent has none", async () => {
    const { rerender } = render(
      <MobileChatSurface worktree={opencodeWorktree({ agent: "working" })} supportsChat supportsInterrupt={false} />,
    );
    await screen.findByText(/started outside this chat/);
    expect(screen.queryByRole("button", { name: "Interrupt" })).toBeNull();
    rerender(<MobileChatSurface worktree={opencodeWorktree()} supportsChat supportsInterrupt={false} />);
    await send("hi");
    await waitFor(() => expect(sendWorktreeConversationMessage).toHaveBeenCalled());
    await screen.findByText("hi");
    expect(screen.queryByRole("button", { name: "Interrupt" })).toBeNull();
  });
});
