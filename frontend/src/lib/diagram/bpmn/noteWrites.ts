// Note writes that may need the operator's confirmation (Q7, UC-01c). A
// write that hits the sensitive-content scan comes back 422
// `sensitive_content`; the operator may confirm it, and the client resends
// the same write with `confirmSensitive` and the operator token. Agents hold
// only the control token, so they can never confirm.
import { useState } from "react";
import {
  addInboxNote,
  NoteRefused,
  updateInboxNote,
  type InboxNote,
  type NoteRefusal,
  type NoteWriteOutcome,
} from "../../api";
import { createApiClient } from "../../api-contract";
import { clearOperatorToken, OperatorRequired, operatorToken } from "../../operator";
import { describeFailure, type Failure } from "./refusals";

/** A note write: add a note, or update one. */
export type NoteWrite =
  | {
      kind: "add";
      draftId: string;
      note: { type: string; title: string; body: string; afterId?: string };
      expectedListHash: string;
    }
  | {
      kind: "update";
      draftId: string;
      noteId: string;
      patch: { type?: string; title?: string; body?: string };
      expectedHash: string;
    };

const client = createApiClient("");

/** Send `write`. Unconfirmed writes go through the api.ts wrappers with the
 *  control token; a confirmed one carries the operator token, and throws
 *  {@link OperatorRequired} without an operator session or on a 403. */
export async function sendNoteWrite(write: NoteWrite, confirmed = false): Promise<NoteWriteOutcome> {
  if (!confirmed) {
    return write.kind === "add"
      ? addInboxNote(write.draftId, write.note, write.expectedListHash)
      : updateInboxNote(write.draftId, write.noteId, write.patch, write.expectedHash);
  }
  const token = await operatorToken();
  if (!token) throw new OperatorRequired();
  let res = await sendConfirmed(write, { authorization: `Bearer ${token}` });
  // A restarted daemon voids the operator token: fetch a new one, retry once.
  if (Number(res.status) === 401) {
    clearOperatorToken();
    const fresh = await operatorToken();
    if (!fresh) throw new OperatorRequired();
    res = await sendConfirmed(write, { authorization: `Bearer ${fresh}` });
  }
  return outcomeOf(res);
}

function sendConfirmed(write: NoteWrite, extraHeaders: Record<string, string>) {
  if (write.kind === "add") {
    return client.addInboxNote({
      params: { id: write.draftId },
      body: { ...write.note, expectedListHash: write.expectedListHash, confirmSensitive: true },
      extraHeaders,
    });
  }
  return client.updateInboxNote({
    params: { id: write.draftId, nid: encodeURIComponent(write.noteId) },
    body: { ...write.patch, expectedHash: write.expectedHash, confirmSensitive: true },
    extraHeaders,
  });
}

type WriteBody = {
  notes?: InboxNote[];
  listHash?: string;
  note?: InboxNote;
  current?: InboxNote | null;
  error?: string;
  code?: string;
};

function outcomeOf({ status, body: raw }: { status: number; body: unknown }): NoteWriteOutcome {
  const body = (raw ?? {}) as WriteBody;
  if (status === 200 || status === 201) {
    return { kind: "ok", notes: body.notes ?? [], listHash: body.listHash ?? "", note: body.note };
  }
  if (status === 409 && body.code !== "solution_closed") {
    return { kind: "conflict", current: body.current ?? null, listHash: body.listHash ?? "" };
  }
  if (status === 403 && body.code === "operator_required") throw new OperatorRequired();
  const refusal = { ...(raw as object), error: typeof body.error === "string" ? body.error : `HTTP ${status}` };
  throw new NoteRefused(status, refusal as NoteRefusal);
}

/** A write the scan refused, waiting for the operator's decision. */
export interface PendingConfirm {
  write: NoteWrite;
  refusal: NoteRefusal;
}

const isSensitive = (err: unknown): err is NoteRefused =>
  err instanceof NoteRefused && err.refusal.code === "sensitive_content";

/**
 * Send note writes, holding a sensitive-content refusal for the operator to
 * confirm or cancel. `send` and `confirm` resolve to the outcome, or to null
 * when the write was refused, failed, or waits for confirmation.
 */
export function useNoteWrite() {
  const [pending, setPending] = useState<PendingConfirm | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [busy, setBusy] = useState(false);

  const run = async (write: NoteWrite, confirmed: boolean): Promise<NoteWriteOutcome | null> => {
    setBusy(true);
    setFailure(null);
    try {
      const out = await sendNoteWrite(write, confirmed);
      setPending(null);
      return out;
    } catch (err) {
      if (!confirmed && isSensitive(err)) setPending({ write, refusal: err.refusal });
      else setFailure(describeFailure(err));
      return null;
    } finally {
      setBusy(false);
    }
  };

  return {
    pending,
    failure,
    busy,
    send: (write: NoteWrite) => run(write, false),
    confirm: () => (pending ? run(pending.write, true) : Promise.resolve(null)),
    cancel: () => setPending(null),
    clear: () => setFailure(null),
  };
}
