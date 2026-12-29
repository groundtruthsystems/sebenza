/**
 * State an inbox item page shares wherever it is shown: the hash-gated body
 * editor and the item's system-agent job stream. Lifted out of InboxView so a
 * solution workspace can show the same item without a second copy of either.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { connectInboxAgentStream, fetchInboxDraft, saveInboxDraftBody } from "./api";
import type { InboxAgentJob } from "./api-contract";
import { createDebouncer, saveDraftBody, type DraftLike } from "./inbox-editor";

export const AUTOSAVE_MS = 800;

export const CLOSED_STATUS =
  "This solution was closed as complete; your text was not saved. Reopen it to keep editing.";

/** Calls `onReturn` when the page is looked at again: its tab becomes visible,
 *  or a Back restores it as it was left. */
export function useOnReturn(onReturn: () => void) {
  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === "visible") onReturn();
    };
    const onRestored = (e: PageTransitionEvent) => {
      if (e.persisted) onReturn();
    };
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("pageshow", onRestored);
    return () => {
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("pageshow", onRestored);
    };
  }, [onReturn]);
}

export const LEFT_UNSAVED_STATUS = "The last change to the item you left was not saved.";

export interface DraftConflict {
  theirs: string;
  theirHash: string;
}

/** The hash-gated PUT, for autosave, draft help and merges alike. */
export function draftSaveDeps(id: string) {
  return {
    save: async (expectedHash: string, b: string) => {
      const saved = (await saveInboxDraftBody(id, expectedHash, b)) as DraftLike;
      return { bodyHash: saved.bodyHash };
    },
    reload: async () => (await fetchInboxDraft(id)) as DraftLike,
  };
}

/**
 * The plain body editor of item `id`: typing autosaves against the hash the
 * body was loaded at, and a 409 surfaces as a conflict for the operator.
 */
export function useDraftEditor({
  id,
  setStatus,
  onSaved,
}: {
  id: string | null;
  setStatus: (status: string) => void;
  onSaved: () => void;
}) {
  const [body, setBody] = useState("");
  const [conflict, setConflict] = useState<DraftConflict | null>(null);
  /** A save found the item closed: the typing is kept, nothing more is sent. */
  const [closed, setClosed] = useState(false);
  const loadedRef = useRef<DraftLike>({ body: "", bodyHash: "" });
  const bodyRef = useRef(body);
  bodyRef.current = body;
  const debouncer = useMemo(() => createDebouncer(AUTOSAVE_MS), []);
  /** Counts what the editor was given to edit. A save that ends in a later
   *  one says nothing about the text now shown. */
  const editing = useRef(0);

  useEffect(() => () => debouncer.cancel(), [debouncer]);

  /** Stop editing the item: whatever is still being saved no longer counts. */
  const leave = useCallback(() => {
    debouncer.cancel();
    editing.current++;
    setConflict(null);
  }, [debouncer]);

  /** Show `d` as loaded: the body and the token its next save checks. */
  const load = useCallback((d: DraftLike) => {
    editing.current++;
    setClosed(false);
    setBody(d.body);
    loadedRef.current = { body: d.body, bodyHash: d.bodyHash };
  }, []);

  const persist = useCallback(
    async (next: string) => {
      if (!id) return;
      const started = editing.current;
      const outcome = await saveDraftBody(draftSaveDeps(id), loadedRef.current, next);
      if (started !== editing.current) {
        if (outcome.kind === "saved") onSaved();
        else if (outcome.kind !== "unchanged") setStatus(LEFT_UNSAVED_STATUS);
        return;
      }
      switch (outcome.kind) {
        case "saved":
          loadedRef.current = { body: next, bodyHash: outcome.bodyHash };
          setStatus("Saved");
          onSaved();
          break;
        case "unchanged":
          break;
        case "conflict":
          setConflict({ theirs: outcome.theirs, theirHash: outcome.theirHash });
          setStatus("This draft changed on disk.");
          break;
        case "closed":
          setClosed(true);
          setStatus(CLOSED_STATUS);
          break;
        case "error":
          setStatus(outcome.message);
          break;
      }
    },
    [id, onSaved, setStatus],
  );

  /** A save made outside this editor found the item closed. */
  const markClosed = () => {
    setClosed(true);
    setStatus(CLOSED_STATUS);
  };

  /** The item is open again: make it editable and, with `saveTyped`, save the
   *  text a refused save left behind. Its hash is still checked, so a body
   *  that moved meanwhile surfaces as a conflict. */
  const reopen = (saveTyped: boolean) => {
    if (!closed) return;
    setClosed(false);
    setStatus("");
    if (saveTyped && bodyRef.current !== loadedRef.current.body) void persist(bodyRef.current);
  };

  const onBodyChange = (next: string) => {
    setBody(next);
    if (closed) return;
    setStatus("");
    debouncer.schedule(() => void persist(next));
  };

  const takeTheirs = () => {
    if (!conflict) return;
    setBody(conflict.theirs);
    loadedRef.current = { body: conflict.theirs, bodyHash: conflict.theirHash };
    setConflict(null);
    setStatus("Reloaded from disk.");
  };

  const keepMine = async () => {
    if (!conflict || !id) return;
    // Adopt their hash, then write our body over it. Only the body moves —
    // the conversion history in frontmatter is the server's to keep.
    loadedRef.current = { body: conflict.theirs, bodyHash: conflict.theirHash };
    setConflict(null);
    await persist(body);
  };

  return {
    body,
    setBody,
    closed,
    conflict,
    setConflict,
    loadedRef,
    debouncer,
    editing,
    leave,
    load,
    persist,
    markClosed,
    reopen,
    onBodyChange,
    takeTheirs,
    keepMine,
  };
}

/** Item `id`'s system-agent jobs: the newest frame, and whether the stream
 *  dropped (callers then poll the one job they wait on). */
export function useInboxAgentJobs(id: string | null, onError: (message: string) => void) {
  const [lastJob, setLastJob] = useState<InboxAgentJob | null>(null);
  const [streamDown, setStreamDown] = useState(false);
  /** Finished jobs seen on the stream, in case one lands before its id. */
  const finishedJobs = useRef(new Map<string, InboxAgentJob>());
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;

  useEffect(() => {
    if (!id) return;
    setLastJob(null);
    setStreamDown(false);
    finishedJobs.current.clear();
    return connectInboxAgentStream(id, {
      onJob: (job) => {
        if (job.status === "succeeded" || job.status === "failed") {
          finishedJobs.current.set(job.jobId, job);
        }
        setLastJob(job);
      },
      onError: (message) => {
        onErrorRef.current(message);
        setStreamDown(true);
      },
      onClose: () => setStreamDown(true),
    });
  }, [id]);

  return { lastJob, streamDown, finishedJobs };
}
