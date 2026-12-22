import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  convertInboxDraft,
  fetchConversionJob,
  createInboxDraft,
  deleteInboxDraft,
  fetchInboxDraft,
  fetchInboxDrafts,
  loadInboxControlToken,
  patchInboxDraft,
  saveInboxDraftBody,
  setInboxPriority,
  connectInboxAgentStream,
  fetchInboxAgentJob,
  requestInboxDraftHelp,
  updateInboxNote,
  type InboxNote,
} from "./api";
import type { InboxAgentJob, InboxDraftHelpOutput } from "./api-contract";
import { DraftHelpPanel, DraftMergeView } from "./DraftHelp";
import PhiNotice from "./PhiNotice";
import InboxActivity from "./InboxActivity";
import MarkdownEditor from "./MarkdownEditor";
import NavRail from "./NavRail";
import NewDraftDialog from "./NewDraftDialog";
import ConfirmDialog from "./ConfirmDialog";
import Btn from "./Btn";
import GraphTab from "./GraphTab";
import CoordinatorTab from "./CoordinatorTab";
import DesignTab from "./DesignTab";
import { solutionApi } from "./solutionApi";
import NotesPanel, { NoteAdder, isDefaultOnly, notesChangedSinceConversion } from "./NotesPanel";
import RequestFullscreen, { FullscreenOpeners } from "./RequestFullscreen";
import {
  closeFullscreen,
  focusOpener,
  openFullscreen,
  setOriginProvider,
  useFullscreenReturn,
  useInboxRoute,
} from "./fullscreenRoute";
import Toggle from "./Toggle";
import ConvertDraftDialog, { type ConvertTarget } from "./ConvertDraftDialog";
import { fetchProjects } from "./api";
import { createDebouncer, saveDraftBody, type DraftLike } from "./inbox-editor";
import type { ProjectSummary } from "./types";
import PriorityControl, { PriorityBadge } from "./InboxPriority";
import {
  draftHelpOutput,
  sortInboxItems,
  type Priority,
  type PrioritySource,
} from "./inbox-collab";

const AUTOSAVE_MS = 800;

type DraftStatus = "Draft" | "Promoted" | "Dropped";

interface ProjectLink {
  path: string;
  name: string | null;
  resolved: boolean;
}

interface Summary {
  id: string;
  title: string;
  status: DraftStatus;
  createdAt?: string;
  updatedAt: string;
  project: ProjectLink | null;
  priority?: Priority;
  prioritySource?: PrioritySource;
  /** A request's triage or delivery failed and waits on the operator. */
  flagged?: boolean;
  /** Requests a worktree agent is waiting on the operator for. */
  openRequestCount?: number;
  isRaw: boolean;
  /** Set while the item is a closed solution. */
  closedAt?: string;
}

type PageTab = "notes" | "graph" | "coordinator" | "design";

const TAB_LABELS: Record<PageTab, string> = {
  notes: "Notes",
  graph: "Graph",
  coordinator: "Coordinator",
  design: "Design",
};

/** A solution item opens on Coordinator / Design / Graph; a note keeps
 *  Notes / Graph, exactly as before (FR-22). */
function tabsFor(d: { kind?: string } | null): PageTab[] {
  return d?.kind === "solution" ? ["coordinator", "design", "graph"] : ["notes", "graph"];
}

interface Draft extends DraftLike {
  id: string;
  title: string;
  status: DraftStatus;
  project: ProjectLink | null;
  priority?: Priority;
  prioritySource?: PrioritySource;
  raw: { text: string; error: string } | null;
  /** The item's notes (schema v3); absent from older servers. */
  notes?: InboxNote[];
  listHash?: string;
  /** `solution` for a software-factory item; absent for a note. */
  kind?: "note" | "solution";
  conversions?: {
    projectPath: string;
    branch: string;
    baseBranch?: string;
    prompt: string;
    outcome: string;
    error?: string;
    /** The notes this worktree was sent, to flag later edits. */
    notesListHash?: string;
  }[];
}

/** The worktrees an item was converted into, for the comment composer. */
function worktreesOf(draft: Draft): { project: string; branch: string }[] {
  const seen = new Map<string, { project: string; branch: string }>();
  for (const c of draft.conversions ?? []) {
    if (c.outcome !== "created") continue;
    seen.set(`${c.projectPath}\u0000${c.branch}`, {
      project: c.projectPath,
      branch: c.branch,
    });
  }
  return [...seen.values()];
}

export default function InboxView() {
  const [drafts, setDrafts] = useState<Summary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [body, setBody] = useState("");
  const [search, setSearch] = useState("");
  const [includeDropped, setIncludeDropped] = useState(false);
  const [status, setStatus] = useState("");
  const [conflict, setConflict] = useState<{ theirs: string; theirHash: string } | null>(
    null,
  );

  // The rail's project-scoped destinations need a project to point at; with
  // none registered they are hidden rather than linking nowhere.
  const [projectBase, setProjectBase] = useState("");
  const [projects, setProjects] = useState<ProjectSummary[]>([]);
  const [showConvert, setShowConvert] = useState(false);
  const [converting, setConverting] = useState(false);
  const [convertError, setConvertError] = useState("");
  const [advisories, setAdvisories] = useState<string[]>([]);
  const [showNewDialog, setShowNewDialog] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState("");

  /** The newest agent-job frame for the open item. */
  const [lastJob, setLastJob] = useState<InboxAgentJob | null>(null);
  const [streamDown, setStreamDown] = useState(false);

  // Draft help: the job we are waiting on, its result, and — when the body
  // moved underneath it — the merge the operator must resolve.
  const [showHelp, setShowHelp] = useState(false);
  /** The item page's view: its notes, or its worktree/task graph. */
  const [pageTab, setPageTab] = useState<PageTab>("notes");
  const [newKind, setNewKind] = useState<"note" | "solution">("note");
  const [coordinatorNotes, setCoordinatorNotes] = useState<Record<string, string>>({});
  /** The note draft help is aimed at; `null` means the plain body. */
  const [helpNote, setHelpNote] = useState<InboxNote | null>(null);
  const [helpPending, setHelpPending] = useState(false);
  const [helpError, setHelpError] = useState("");
  const [helpProposal, setHelpProposal] = useState<InboxDraftHelpOutput | null>(null);
  const helpJobRef = useRef<string | null>(null);
  /** Finished jobs seen on the stream, in case one lands before its id. */
  const finishedJobs = useRef(new Map<string, InboxAgentJob>());
  const [merge, setMerge] = useState<{
    theirs: string;
    label: string;
    mine: string;
    /** What a save of the merged text is checked against. */
    base: DraftLike;
  } | null>(null);
  const [mergeSaving, setMergeSaving] = useState(false);

  const loadedRef = useRef<DraftLike>({ body: "", bodyHash: "" });
  const debouncer = useMemo(() => createDebouncer(AUTOSAVE_MS), []);

  const route = useInboxRoute();
  const listRef = useRef<HTMLUListElement>(null);
  const selectedRef = useRef(selectedId);
  selectedRef.current = selectedId;
  /** A request to scroll into view once its row is listed. */
  const [revealId, setRevealId] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const data = await fetchInboxDrafts({
        search: search || undefined,
        includeDropped,
      });
      // The server already orders the list; sorting again keeps a stale
      // response or a test fixture from ever disagreeing with it.
      setDrafts(sortInboxItems(data.drafts as Summary[]));
    } catch (err) {
      setStatus((err as Error).message);
    }
  }, [search, includeDropped]);

  useEffect(() => {
    void loadInboxControlToken().then(refresh);
  }, [refresh]);

  // `/inbox?item=<id>` (the link an inbox_request notification carries) opens
  // that item once on arrival.
  const deepLinked = useRef(false);

  useEffect(() => {
    void fetchProjects()
      .then((list) => {
        setProjects(list);
        if (list[0]?.prefix) setProjectBase(`/${list[0].prefix}`);
      })
      .catch(() => {
        setProjects([]);
        setProjectBase("");
      });
  }, []);

  useEffect(() => () => debouncer.cancel(), [debouncer]);

  // Follow the open item's system-agent jobs: triage results refresh the
  // requests, a draft-help result fills the proposal.
  const parsedId = draft && !draft.raw ? draft.id : null;
  useEffect(() => {
    if (!parsedId) return;
    setLastJob(null);
    setStreamDown(false);
    finishedJobs.current.clear();
    return connectInboxAgentStream(parsedId, {
      onJob: (job) => {
        if (job.status === "succeeded" || job.status === "failed") {
          finishedJobs.current.set(job.jobId, job);
        }
        setLastJob(job);
      },
      onError: (message) => {
        setStatus(message);
        setStreamDown(true);
      },
      onClose: () => setStreamDown(true),
    });
  }, [parsedId]);

  /** Settle the pending draft-help job from a finished frame. */
  const settleHelp = useCallback((job: InboxAgentJob) => {
    if (job.jobId !== helpJobRef.current) return;
    if (job.status !== "succeeded" && job.status !== "failed") return;
    helpJobRef.current = null;
    setHelpPending(false);
    const output = draftHelpOutput(job);
    if (output) setHelpProposal(output);
    else setHelpError(job.error ?? "Draft help returned no proposal.");
  }, []);

  useEffect(() => {
    if (lastJob?.kind === "draft_help") settleHelp(lastJob);
  }, [lastJob, settleHelp]);

  // Without the stream, poll the one job we are waiting on.
  useEffect(() => {
    if (!streamDown || !helpPending || !parsedId) return;
    const timer = setInterval(() => {
      const jobId = helpJobRef.current;
      if (!jobId) return;
      void fetchInboxAgentJob(parsedId, jobId)
        .then(settleHelp)
        .catch(() => undefined);
    }, 1500);
    return () => clearInterval(timer);
  }, [streamDown, helpPending, parsedId, settleHelp]);

  /** Re-read the list and the open item's priority — never its body, which
   *  the editor owns. */
  const onActivityChanged = useCallback(() => {
    void refresh();
    if (!selectedId) return;
    void fetchInboxDraft(selectedId)
      .then((d) => {
        const fresh = d as Draft;
        setDraft((prev) =>
          prev && prev.id === fresh.id
            ? { ...prev, priority: fresh.priority, prioritySource: fresh.prioritySource }
            : prev,
        );
      })
      .catch(() => undefined);
  }, [refresh, selectedId]);

  const open = useCallback(async (id: string) => {
    debouncer.cancel();
    setConflict(null);
    setMerge(null);
    setHelpProposal(null);
    setHelpPending(false);
    setHelpError("");
    helpJobRef.current = null;
    setSelectedId(id);
    try {
      const d = (await fetchInboxDraft(id)) as Draft;
      setDraft(d);
      setBody(d.body);
      loadedRef.current = { body: d.body, bodyHash: d.bodyHash };
      setStatus("");
    } catch (err) {
      setStatus((err as Error).message);
    }
  }, [debouncer]);

  useEffect(() => {
    setOriginProvider(() => ({
      selection: selectedRef.current,
      scroll: listRef.current?.scrollTop ?? 0,
    }));
    return () => setOriginProvider(null);
  }, []);

  useFullscreenReturn(route, {
    restore: (origin) => {
      if (origin.selection && origin.selection !== selectedRef.current) void open(origin.selection);
      if (listRef.current) listRef.current.scrollTop = origin.scroll;
      focusOpener();
    },
    reveal: (item) => {
      if (!item) return;
      if (item !== selectedRef.current) void open(item);
      setRevealId(item);
    },
  });

  useEffect(() => {
    if (!revealId) return;
    const row = [...(listRef.current?.querySelectorAll<HTMLElement>("[data-item-id]") ?? [])].find(
      (el) => el.dataset.itemId === revealId,
    );
    if (!row) return;
    row.scrollIntoView({ block: "nearest" });
    row.focus();
    setRevealId(null);
  }, [revealId, drafts]);

  // A request card and a handover have their own full-screen views.
  const fullItem = route.full && !route.handover && !route.request ? route.item : null;

  // A handover lives on the Design tab, so its full-screen URL opens that tab.
  useEffect(() => {
    if (route.handover) setPageTab("design");
  }, [route.handover]);

  /** Re-read the open item after a note write changed its shape, so the
   *  plain editor and its save token match the server again. */
  const reloadDraft = useCallback(async () => {
    if (!selectedId) return;
    try {
      const d = (await fetchInboxDraft(selectedId)) as Draft;
      setDraft(d);
      setBody(d.body);
      loadedRef.current = { body: d.body, bodyHash: d.bodyHash };
    } catch (err) {
      setStatus((err as Error).message);
    }
  }, [selectedId]);

  const activeTab: PageTab = tabsFor(draft).includes(pageTab) ? pageTab : tabsFor(draft)[0];

  // The coordinator badge needs the solution fold; notes never fetch it.
  useEffect(() => {
    if (draft?.kind !== "solution") {
      setCoordinatorNotes({});
      return;
    }
    let alive = true;
    void solutionApi
      .view(draft.id)
      .then((v) => alive && setCoordinatorNotes(v.state.coordinatorNotes ?? {}))
      .catch(() => alive && setCoordinatorNotes({}));
    return () => {
      alive = false;
    };
  }, [draft?.id, draft?.kind, draft?.listHash]);

  const onNotesChanged = (notes: InboxNote[], listHash: string) => {
    setDraft((d) => (d ? { ...d, notes, listHash } : d));
    // Crossing between one default note and several changes how the body is
    // stored, so the plain editor's token must be refreshed.
    void reloadDraft();
    void refresh();
  };

  useEffect(() => {
    if (deepLinked.current) return;
    deepLinked.current = true;
    const item = new URLSearchParams(window.location.search).get("item");
    if (item) void open(item);
  }, [open]);

  /** The hash-gated PUT, for autosave, draft help and merges alike. */
  const saveDeps = useCallback(
    (id: string) => ({
      save: async (expectedHash: string, b: string) => {
        const saved = (await saveInboxDraftBody(id, expectedHash, b)) as Draft;
        return { bodyHash: saved.bodyHash };
      },
      reload: async () => (await fetchInboxDraft(id)) as Draft,
    }),
    [],
  );

  const persist = useCallback(
    async (next: string) => {
      if (!selectedId) return;
      const outcome = await saveDraftBody(
        saveDeps(selectedId),
        loadedRef.current,
        next,
      );
      switch (outcome.kind) {
        case "saved":
          loadedRef.current = { body: next, bodyHash: outcome.bodyHash };
          setStatus("Saved");
          void refresh();
          break;
        case "unchanged":
          break;
        case "conflict":
          setConflict({ theirs: outcome.theirs, theirHash: outcome.theirHash });
          setStatus("This draft changed on disk.");
          break;
        case "error":
          setStatus(outcome.message);
          break;
      }
    },
    [selectedId, refresh, saveDeps],
  );

  const requestHelp = async (instruction: string) => {
    if (!draft) return;
    setHelpPending(true);
    setHelpError("");
    setHelpProposal(null);
    try {
      const { jobId } = helpNote
        ? await requestInboxDraftHelp(draft.id, instruction || undefined, helpNote.id)
        : await requestInboxDraftHelp(draft.id, instruction || undefined);
      helpJobRef.current = jobId;
      const early = finishedJobs.current.get(jobId);
      if (early) settleHelp(early);
    } catch (err) {
      setHelpPending(false);
      setHelpError((err as Error).message);
    }
  };

  /** Write `next` against `base`; a 409 (re)opens the merge. */
  const applyBody = async (base: DraftLike, next: string, mine: string) => {
    if (!selectedId) return;
    const outcome = await saveDraftBody(saveDeps(selectedId), base, next);
    switch (outcome.kind) {
      case "saved":
      case "unchanged": {
        const bodyHash = outcome.kind === "saved" ? outcome.bodyHash : base.bodyHash;
        setBody(next);
        loadedRef.current = { body: next, bodyHash };
        setMerge(null);
        setConflict(null);
        setHelpProposal(null);
        setStatus("Saved");
        void refresh();
        break;
      }
      case "conflict":
        setMerge({
          theirs: outcome.theirs,
          label: "On disk",
          mine,
          base: { body: outcome.theirs, bodyHash: outcome.theirHash },
        });
        setStatus("This draft changed on disk.");
        break;
      case "error":
        setStatus(outcome.message);
        break;
    }
  };

  const acceptHelp = async () => {
    if (!helpProposal) return;
    if (helpNote && draft) {
      // Aimed at one note: replace that note only, against its hash.
      const out = await updateInboxNote(
        draft.id,
        helpNote.id,
        { body: helpProposal.proposed_body },
        helpNote.hash,
      );
      if (out.kind === "conflict") {
        setStatus("That note changed since you asked; reload it and ask again.");
        return;
      }
      setDraft((d) => (d ? { ...d, notes: out.notes, listHash: out.listHash } : d));
      setHelpProposal(null);
      setHelpNote(null);
      setStatus("Saved");
      return;
    }
    debouncer.cancel();
    const proposed = helpProposal.proposed_body;
    const loaded = loadedRef.current;
    // Unsaved typing would be lost by a straight write; merge it instead.
    if (body !== loaded.body) {
      setMerge({ theirs: body, label: "Current draft", mine: proposed, base: loaded });
      return;
    }
    await applyBody(loaded, proposed, proposed);
  };

  const saveMerged = async (merged: string) => {
    if (!merge) return;
    setMergeSaving(true);
    try {
      await applyBody(merge.base, merged, merge.mine);
    } finally {
      setMergeSaving(false);
    }
  };

  const onBodyChange = (next: string) => {
    setBody(next);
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
    if (!conflict || !selectedId) return;
    // Adopt their hash, then write our body over it. Only the body moves —
    // the conversion history in frontmatter is the server's to keep.
    loadedRef.current = { body: conflict.theirs, bodyHash: conflict.theirHash };
    setConflict(null);
    await persist(body);
  };

  const onCreate = async (title: string) => {
    setCreating(true);
    setCreateError("");
    try {
      const d = (await createInboxDraft(title, newKind === "solution" ? "solution" : undefined)) as Draft;
      setShowNewDialog(false);
      await refresh();
      await open(d.id);
    } catch (err) {
      // Reported in the dialog, which stays open so the title is not lost.
      setCreateError((err as Error).message);
    } finally {
      setCreating(false);
    }
  };

  const onDelete = async () => {
    if (!draft) return;
    // `confirmed` is what lets the server delete a promoted draft; it refuses
    // otherwise, so the dialog above is the gate, not a formality.
    const promoted = draft.status === "Promoted";
    setDeleting(true);
    setDeleteError("");
    try {
      await deleteInboxDraft(draft.id, promoted);
      setConfirmDelete(false);
      setDraft(null);
      setSelectedId(null);
      setBody("");
      await refresh();
    } catch (err) {
      setDeleteError((err as Error).message);
    } finally {
      setDeleting(false);
    }
  };

  /** Start a fan-out, then poll until it settles.
   *
   *  Polling rather than the WebSocket: the snapshot route is authoritative,
   *  and a dialog that lives for a few seconds does not need a socket. */
  const onConvert = async (targets: ConvertTarget[]) => {
    if (!draft) return;
    setConverting(true);
    setConvertError("");
    try {
      const { jobId, advisories } = await convertInboxDraft(draft.id, targets);
      // Advisories never block: the wave is already running. They are shown
      // alongside the result so a pasted secret or an unsandboxed agent is at
      // least noticed.
      const warnings = advisories.map((a) => a.message);
      for (;;) {
        const job = await fetchConversionJob(jobId);
        if (job.finished) {
          const created = job.outcomes.filter(
            (o) => o.outcome === "created",
          ).length;
          const failed = job.outcomes.filter((o) => o.outcome !== "created");
          setShowConvert(false);
          setStatus(
            failed.length === 0
              ? `Created ${created} worktree${created === 1 ? "" : "s"}.`
              : `Created ${created} of ${job.total}. Failed: ${failed
                  .map((f) => `${f.branch} (${f.error ?? "unknown"})`)
                  .join(", ")}`,
          );
          setAdvisories(warnings);
          await refresh();
          await open(draft.id);
          return;
        }
        await new Promise((r) => setTimeout(r, 600));
      }
    } catch (err) {
      // Stays open with the rows intact so the targets can be corrected.
      setConvertError((err as Error).message);
    } finally {
      setConverting(false);
    }
  };

  /** The previous wave, so a second conversion starts from what was done
   *  before rather than a blank form. */
  const previousTargets = (): ConvertTarget[] | undefined => {
    const past = draft?.conversions;
    if (!past || past.length === 0) return undefined;
    const seen = new Set<string>();
    const out: ConvertTarget[] = [];
    for (const c of past) {
      const key = `${c.projectPath}::${c.branch}`;
      if (seen.has(key)) continue;
      seen.add(key);
      out.push({
        projectPath: c.projectPath,
        branch: c.branch,
        baseBranch: c.baseBranch,
        prompt: c.prompt,
      });
    }
    return out;
  };

  const onDrop = async () => {
    if (!draft) return;
    try {
      await patchInboxDraft(draft.id, { status: "Dropped" });
      await refresh();
      await open(draft.id);
    } catch (err) {
      setStatus((err as Error).message);
    }
  };

  const onPriority = async (priority: Priority | null) => {
    if (!draft) return;
    try {
      const updated = (await setInboxPriority(draft.id, priority)) as Draft;
      setDraft((prev) =>
        prev && prev.id === updated.id
          ? {
              ...prev,
              priority: updated.priority,
              prioritySource: updated.prioritySource,
            }
          : prev,
      );
      await refresh();
    } catch (err) {
      setStatus((err as Error).message);
    }
  };

  return (
    <div className="flex h-dvh bg-surface text-primary">
      <NavRail active="inbox" projectBase={projectBase} />
      {fullItem && (
        <RequestFullscreen item={fullItem} doc={route.doc} onClose={() => closeFullscreen(fullItem)} />
      )}
      {showNewDialog && (
        <NewDraftDialog
          loading={creating}
          error={createError}
          oncreate={(title) => void onCreate(title)}
          oncancel={() => setShowNewDialog(false)}
        />
      )}
      {showConvert && draft && (
        <ConvertDraftDialog
          draftTitle={draft.title}
          draftId={draft.id}
          projects={projects}
          previousTargets={previousTargets()}
          loading={converting}
          error={convertError}
          onconvert={(targets) => void onConvert(targets)}
          oncancel={() => setShowConvert(false)}
        />
      )}
      {confirmDelete && draft && (
        <ConfirmDialog
          message={
            draft.status === "Promoted"
              ? `"${draft.title}" has been converted into worktrees. Deleting it discards the only record of the prompts that were sent. Delete anyway?`
              : `Delete "${draft.title}"?`
          }
          confirmLabel="Delete"
          loading={deleting}
          error={deleteError}
          onconfirm={() => void onDelete()}
          oncancel={() => setConfirmDelete(false)}
        />
      )}

      <aside className="bg-sidebar border-r border-edge flex flex-col overflow-hidden shrink-0 w-[260px]">
        <div className="p-4 border-b border-edge">
          <div className="flex items-center justify-between">
            <h1 className="text-base font-semibold truncate">Inbox</h1>
            <button
              className="h-8 px-2 gap-1.5 rounded-md border border-edge bg-surface text-accent text-xs flex items-center justify-center cursor-pointer hover:bg-hover"
              onClick={() => {
                setCreateError("");
                setNewKind("note");
                setShowNewDialog(true);
              }}
              title="New draft"
            >
              <span className="text-lg leading-none">+</span> New
            </button>
            <button
              className="h-8 px-2 gap-1.5 rounded-md border border-edge bg-surface text-accent text-xs flex items-center justify-center cursor-pointer hover:bg-hover"
              onClick={() => {
                setCreateError("");
                setNewKind("solution");
                setShowNewDialog(true);
              }}
              title="New solution"
            >
              <span className="text-lg leading-none">+</span> Solution
            </button>
          </div>
          <div className="mt-3 flex flex-col gap-2">
            <div className="relative">
              <input
                type="search"
                value={search}
                onChange={(e) => setSearch(e.currentTarget.value)}
                className="w-full h-7 rounded-md border border-edge bg-surface px-2 pr-6 text-xs text-primary placeholder:text-muted focus:outline-none focus:border-accent"
                placeholder="Search drafts"
                aria-label="Search drafts"
              />
            </div>
          </div>
          <div className="mt-2 flex items-center gap-2 text-[11px] text-muted">
            <label className="flex items-center gap-2 cursor-pointer">
              <Toggle
                checked={includeDropped}
                size="sm"
                aria-label="Show dropped drafts"
                onToggle={setIncludeDropped}
              />
              <span>Show dropped</span>
            </label>
          </div>
        </div>

        <ul ref={listRef} aria-label="Requests" className="list-none overflow-y-auto flex-1 min-h-0 p-2">
          {drafts.length === 0 && (
            <li className="px-3 py-4 text-xs text-muted text-center">
              No drafts yet.
            </li>
          )}
          {drafts.map((d) => {
            const isActive = d.id === selectedId;
            return (
              <li key={d.id} className="mb-0.5 relative group">
                <button
                  type="button"
                  data-item-id={d.id}
                  aria-current={isActive ? "true" : undefined}
                  onClick={() => void open(d.id)}
                  className={`w-full px-3 py-2.5 rounded-md border cursor-pointer flex flex-col gap-1 text-left text-sm bg-transparent hover:bg-hover ${
                    isActive ? "bg-active border-accent" : "border-transparent"
                  } ${d.status === "Dropped" ? "opacity-60" : ""}`}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    {!d.isRaw && (
                      <PriorityBadge
                        priority={d.priority ?? "P2"}
                        source={d.prioritySource ?? "agent"}
                      />
                    )}
                    <span className="font-medium truncate">
                      {d.isRaw ? "(unparseable)" : d.title || "(untitled)"}
                    </span>
                    {d.closedAt && (
                      <span
                        className="ml-auto shrink-0 rounded border border-edge px-1 text-[10px] text-muted"
                        title="Closed as complete; open it from Archived solutions"
                      >
                        Closed
                      </span>
                    )}
                    {(d.openRequestCount ?? 0) > 0 && (
                      <span
                        className="ml-auto shrink-0 rounded-full bg-danger px-1.5 text-[10px] font-semibold text-white"
                        aria-label={`${d.openRequestCount} open request${d.openRequestCount === 1 ? "" : "s"}`}
                        title="A worktree agent is waiting on you"
                      >
                        {d.openRequestCount}
                      </span>
                    )}
                    {d.flagged && (
                      <span
                        className="ml-auto shrink-0 h-2 w-2 rounded-full bg-danger"
                        role="img"
                        aria-label="Needs attention: a request's triage or delivery failed"
                        title="Needs attention: a request's triage or delivery failed"
                      />
                    )}
                  </span>
                  <span className="flex min-w-0 flex-wrap items-center gap-1.5 text-[10px] text-muted">
                    {d.status !== "Draft" && (
                      <span className="shrink-0 px-1.5 py-0.5 rounded border border-edge">
                        {d.status}
                      </span>
                    )}
                    {d.project && (
                      <span
                        className={`shrink-0 px-1.5 py-0.5 rounded border ${
                          d.project.resolved
                            ? "border-edge"
                            : "border-danger text-danger"
                        }`}
                      >
                        {d.project.resolved ? d.project.name : "unresolved project"}
                      </span>
                    )}
                    {d.isRaw && (
                      <span className="shrink-0 text-danger">does not parse</span>
                    )}
                  </span>
                </button>
                <button
                  type="button"
                  aria-label={`Open ${d.isRaw ? "(unparseable)" : d.title || "(untitled)"} full screen`}
                  title="Full screen"
                  data-fullscreen-opener={`row:${d.id}`}
                  onClick={() => openFullscreen(d.id)}
                  className="absolute bottom-1.5 right-1.5 h-5 w-5 rounded border border-edge bg-surface text-[11px] leading-none text-muted cursor-pointer opacity-0 group-hover:opacity-100 focus-visible:opacity-100 hover:text-primary"
                >
                  &#x2922;
                </button>
              </li>
            );
          })}
        </ul>
      </aside>

      <main className="flex-1 min-w-0 flex flex-col overflow-hidden">
        <div className="bg-topbar border-b border-edge flex items-center justify-between gap-3 px-4 min-h-12">
          <div className="flex items-center gap-2 min-w-0">
            <h2 className="text-sm font-semibold truncate">
              {draft ? draft.title : "Inbox"}
            </h2>
            {draft && draft.status !== "Draft" && (
              <span className="shrink-0 text-[10px] px-1.5 py-0.5 rounded border border-edge text-muted">
                {draft.status}
              </span>
            )}
            {draft &&
              !draft.raw &&
              notesChangedSinceConversion(draft.conversions ?? [], draft.listHash ?? "") && (
                <span
                  className="shrink-0 text-[10px] px-1.5 py-0.5 rounded border border-warning text-warning"
                  title="Worktrees received the notes as they were at conversion; later edits do not reach them."
                >
                  Notes changed since conversion
                </span>
              )}
          </div>
          {draft && !draft.raw && (
            <div className="flex items-center gap-2 shrink-0">
              {status && <span className="text-[11px] text-muted">{status}</span>}
              <Btn
                aria-label="Open request full screen"
                data-fullscreen-opener={`detail:${draft.id}`}
                onClick={() => openFullscreen(draft.id)}
              >
                Full screen
              </Btn>
              <Btn
                variant={showHelp ? "accent-outline" : "default"}
                onClick={() => setShowHelp((v) => !v)}
                aria-pressed={showHelp}
              >
                Draft help
              </Btn>
              <PriorityControl
                priority={draft.priority ?? "P2"}
                source={draft.prioritySource ?? "agent"}
                onchange={(p) => void onPriority(p)}
              />
              <Btn
                variant="accent-outline"
                onClick={() => {
                  setConvertError("");
                  setShowConvert(true);
                }}
              >
                Convert
              </Btn>
              <Btn onClick={() => void onDrop()}>Drop</Btn>
              <Btn
                variant="danger-outline"
                onClick={() => {
                  setDeleteError("");
                  setConfirmDelete(true);
                }}
              >
                Delete
              </Btn>
            </div>
          )}
        </div>

        {advisories.length > 0 && (
          <div
            className="px-4 py-2 text-[11px] bg-warning/10 border-b border-warning flex items-start gap-3"
            role="status"
          >
            <ul className="flex-1 m-0 list-none flex flex-col gap-1">
              {advisories.map((a) => (
                <li key={a}>{a}</li>
              ))}
            </ul>
            <button
              type="button"
              className="shrink-0 text-muted hover:text-primary cursor-pointer"
              onClick={() => setAdvisories([])}
              aria-label="Dismiss warnings"
            >
              &times;
            </button>
          </div>
        )}

        {!draft && status && (
          <p
            className="px-4 py-3 text-xs text-danger bg-danger/10 border-b border-danger"
            role="alert"
          >
            {status}
          </p>
        )}

        {!draft && (
          <div className="flex-1 flex items-center justify-center text-xs text-muted">
            Select a draft, or create one.
          </div>
        )}

        {draft?.raw && (
          <div className="p-4 overflow-auto">
            <p className="text-xs text-danger mb-2">
              This draft does not parse: {draft.raw.error}
            </p>
            <pre className="text-[11px] text-muted whitespace-pre-wrap font-mono">
              {draft.raw.text}
            </pre>
          </div>
        )}

        {draft && !draft.raw && (
          <>
            {conflict && (
              <div
                className="flex items-center gap-3 px-4 py-2 text-xs bg-warning/10 border-b border-warning"
                role="alert"
              >
                <p className="flex-1 m-0">
                  This draft changed on disk while you were editing. Keep your
                  version, or load theirs?
                </p>
                <Btn small onClick={takeTheirs}>
                  Load theirs
                </Btn>
                <Btn small variant="accent-outline" onClick={() => void keepMine()}>
                  Keep mine
                </Btn>
              </div>
            )}
            <div className="flex-1 min-h-0 flex">
              <div className="flex-1 min-w-0 min-h-0 flex flex-col">
                <FullscreenOpeners
                  request={draft}
                  isSolution={draft.kind === "solution"}
                  onOpen={(doc) => openFullscreen(draft.id, { doc })}
                />
                <div role="tablist" aria-label="Item view" className="flex border-b border-edge bg-sidebar">
                  {tabsFor(draft).map((t) => (
                    <button
                      key={t}
                      type="button"
                      role="tab"
                      aria-selected={activeTab === t}
                      className={`px-3 py-1.5 text-xs border-b-2 cursor-pointer ${activeTab === t ? "border-accent text-primary" : "border-transparent text-muted hover:text-primary"}`}
                      onClick={() => setPageTab(t)}
                    >
                      {TAB_LABELS[t]}
                    </button>
                  ))}
                </div>
                {activeTab === "graph" ? (
                  <GraphTab draftId={draft.id} />
                ) : activeTab === "coordinator" ? (
                  <CoordinatorTab
                    key={draft.id}
                    draftId={draft.id}
                    notes={draft.notes ?? []}
                    listHash={draft.listHash ?? ""}
                    coordinatorNotes={coordinatorNotes}
                    onNotesChanged={onNotesChanged}
                    onStale={() => void reloadDraft()}
                  />
                ) : activeTab === "design" ? (
                  <DesignTab key={draft.id} draftId={draft.id} />
                ) : (
                  <>
                <PhiNotice className="px-4 py-1 border-b border-edge bg-sidebar" />
                {showHelp && (
                  <DraftHelpPanel
                    current={helpNote ? helpNote.body : body}
                    pending={helpPending}
                    error={helpError}
                    proposal={helpProposal}
                    onrequest={(i) => void requestHelp(i)}
                    onaccept={() => void acceptHelp()}
                    ondiscard={() => setHelpProposal(null)}
                    onclose={() => {
                      setShowHelp(false);
                      setHelpNote(null);
                    }}
                  />
                )}
                {merge && (
                  <DraftMergeView
                    key={`${merge.base.bodyHash}:${merge.label}`}
                    theirs={merge.theirs}
                    theirsLabel={merge.label}
                    mine={merge.mine}
                    saving={mergeSaving}
                    onsave={(m) => void saveMerged(m)}
                    oncancel={() => setMerge(null)}
                  />
                )}
                {isDefaultOnly(draft.notes ?? []) ? (
                  <>
                    <NoteAdder
                      draftId={draft.id}
                      listHash={draft.listHash ?? ""}
                      onchange={onNotesChanged}
                      onstale={() => void reloadDraft()}
                      beforeAdd={async () => {
                        // Typing still waiting for autosave goes first, so the
                        // new note is added to the body the operator sees.
                        debouncer.cancel();
                        if (body !== loadedRef.current.body) await persist(body);
                      }}
                    />
                    <MarkdownEditor
                      value={body}
                      onChange={onBodyChange}
                      ariaLabel="Draft body"
                      onNotice={setStatus}
                    />
                  </>
                ) : (
                  <NotesPanel
                    draftId={draft.id}
                    notes={draft.notes ?? []}
                    listHash={draft.listHash ?? ""}
                    onchange={onNotesChanged}
                    onstale={() => void reloadDraft()}
                    onhelp={(note) => {
                      setHelpNote(note);
                      setHelpProposal(null);
                      setShowHelp(true);
                    }}
                  />
                )}
                  </>
                )}
              </div>
              <InboxActivity
                draftId={draft.id}
                worktrees={worktreesOf(draft)}
                lastJob={lastJob}
                onchanged={onActivityChanged}
              />
            </div>
          </>
        )}
      </main>
    </div>
  );
}
