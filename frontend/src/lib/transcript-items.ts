// Pure helpers that turn a conversation's messages into transcript rows:
// tool calls paired with their results, AskUserQuestion cards, and plain
// messages. Shared by the worktree chat and the solution job activity feed.
import { ASK_USER_QUESTION_TOOL_NAME, parseAskUserQuestion } from "./ask-user-question";
import type { AgentsUiConversationMessage, AskUserQuestionInput } from "./types";

export type TranscriptItem =
  | { type: "message"; key: string; message: AgentsUiConversationMessage }
  | {
      type: "question";
      key: string;
      tool: AgentsUiConversationMessage;
      input: AskUserQuestionInput;
      answered: boolean;
    }
  | {
      type: "tool";
      key: string;
      tool: AgentsUiConversationMessage;
      result: AgentsUiConversationMessage | null;
    };

export function messageKind(message: AgentsUiConversationMessage): NonNullable<AgentsUiConversationMessage["kind"]> {
  return message.kind ?? "text";
}

export function isVisibleTranscriptMessage(message: AgentsUiConversationMessage): boolean {
  const kind = messageKind(message);
  if ((kind === "text" || kind === "thinking") && message.text.trim().length === 0) {
    return false;
  }
  return true;
}

export function toolStatusLabel(message: AgentsUiConversationMessage): string {
  if (message.status === "inProgress") return "Running";
  if (message.status === "failed") return "Failed";
  return "Completed";
}

export function exitCodeLabel(message: AgentsUiConversationMessage): string | null {
  return message.exitCode === null || message.exitCode === undefined ? null : `exit ${message.exitCode}`;
}

export function formatDuration(durationMs: number | null | undefined): string | null {
  if (durationMs === null || durationMs === undefined) return null;
  if (durationMs < 1000) return `${durationMs}ms`;
  return `${(durationMs / 1000).toFixed(1)}s`;
}

export function showToolInputFade(text: string): boolean {
  return text.split("\n").length > 2 || text.length > 160;
}

export function buildTranscriptItems(messages: AgentsUiConversationMessage[]): TranscriptItem[] {
  const toolUseCallIds = new Set(
    messages
      .filter((message) => messageKind(message) === "toolUse" && message.toolCallId)
      .map((message) => message.toolCallId as string),
  );
  const resultByCallId = new Map<string, AgentsUiConversationMessage>();

  for (const message of messages) {
    if (messageKind(message) === "toolResult" && message.toolCallId && !resultByCallId.has(message.toolCallId)) {
      resultByCallId.set(message.toolCallId, message);
    }
  }

  return messages.flatMap((message): TranscriptItem[] => {
    const kind = messageKind(message);
    if (kind === "toolUse") {
      if (message.toolName === ASK_USER_QUESTION_TOOL_NAME) {
        const input = parseAskUserQuestion(message.text);
        if (input) {
          const answered = messages.some((other) =>
            other.role === "user" && messageKind(other) === "text" && other.order > message.order
          );
          return [{ type: "question", key: message.id, tool: message, input, answered }];
        }
      }
      return [{
        type: "tool",
        key: message.id,
        tool: message,
        result: message.toolCallId ? resultByCallId.get(message.toolCallId) ?? null : null,
      }];
    }

    if (kind === "toolResult" && message.toolCallId && toolUseCallIds.has(message.toolCallId)) {
      return [];
    }

    return [{ type: "message", key: message.id, message }];
  });
}
