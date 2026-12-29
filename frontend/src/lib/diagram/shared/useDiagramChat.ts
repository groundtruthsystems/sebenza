import { useCallback, useEffect, useRef, useState } from "react";
import { fetchDiagramChat, type DiagramChat } from "../../api";
import { DiagramChatSchema } from "../../api-contract";
import { describeFailure, type Failure } from "../bpmn/refusals";

const POLL_MS = 1500;

/** The helper's conversation, read again while a turn runs. What was read last
 *  stays up when a later read fails, so nothing half decided is lost. */
export function useDiagramChat() {
  const [chat, setChat] = useState<DiagramChat | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [round, setRound] = useState(0);
  const latest = useRef(0);

  const reload = useCallback(async () => {
    const mine = ++latest.current;
    try {
      const next = DiagramChatSchema.parse(await fetchDiagramChat());
      if (mine !== latest.current) return;
      setChat(next);
      setFailure(null);
    } catch (err) {
      if (mine === latest.current) setFailure(describeFailure(err));
    } finally {
      if (mine === latest.current) setRound((n) => n + 1);
    }
  }, []);

  useEffect(() => {
    void reload();
    return () => {
      latest.current++;
    };
  }, [reload]);

  const isRunning = !!chat?.turn;
  useEffect(() => {
    if (!isRunning) return;
    const timer = setTimeout(() => void reload(), POLL_MS);
    return () => clearTimeout(timer);
  }, [isRunning, round, reload]);

  return { chat, failure, reload };
}

/** One call at a time, with what it was refused for. */
export function useChatCall() {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);

  /** Resolves to null when the call failed; `onrefused` sees the error. */
  const run = async <T>(call: () => Promise<T>, onrefused?: (err: unknown) => void): Promise<{ value: T } | null> => {
    setBusy(true);
    setFailure(null);
    try {
      return { value: await call() };
    } catch (err) {
      setFailure(describeFailure(err));
      onrefused?.(err);
      return null;
    } finally {
      setBusy(false);
    }
  };
  return { busy, failure, run, clear: () => setFailure(null) };
}
