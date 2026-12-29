import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

const drafts = vi.fn();
const draft = vi.fn();
const patch = vi.fn();
const del = vi.fn();
const save = vi.fn();
const setPriority = vi.fn();
const comments = vi.fn();
const postComment = vi.fn();
const requests = vi.fn();
const confirmRequest = vi.fn();
const draftHelp = vi.fn();
const updateNote = vi.fn();
const addNote = vi.fn();
const sharedEntry = {
  id: "01JFAKE0000000000000000001",
  type: "uml",
  title: "Dispatch",
  description: "",
  tags: [],
  createdAt: "",
  updatedAt: "",
};
const graphFetch = vi.fn();
type StreamCallbacks = {
  onJob: (job: Record<string, unknown>) => void;
  onError: (message: string) => void;
};
let stream: StreamCallbacks | null = null;

vi.mock("./api", () => ({
  fetchInboxDrafts: (...a: unknown[]) => drafts(...a),
  fetchInboxDraft: (...a: unknown[]) => draft(...a),
  patchInboxDraft: (...a: unknown[]) => patch(...a),
  createInboxDraft: vi.fn(),
  deleteInboxDraft: (...a: unknown[]) => del(...a),
  saveInboxDraftBody: (...a: unknown[]) => save(...a),
  loadInboxControlToken: () => Promise.resolve(),
  fetchProjects: () => Promise.resolve([{ prefix: "demo", name: "demo" }]),
  setInboxPriority: (...a: unknown[]) => setPriority(...a),
  fetchInboxComments: (...a: unknown[]) => comments(...a),
  postInboxComment: (...a: unknown[]) => postComment(...a),
  fetchInboxRequests: (...a: unknown[]) => requests(...a),
  confirmInboxRequest: (...a: unknown[]) => confirmRequest(...a),
  rejectInboxRequest: vi.fn(),
  redeliverInboxRequest: vi.fn(),
  retryInboxTriage: vi.fn(),
  redactInboxComment: vi.fn(),
  requestInboxDraftHelp: (...a: unknown[]) => draftHelp(...a),
  updateInboxNote: (...a: unknown[]) => updateNote(...a),
  addInboxNote: (...a: unknown[]) => addNote(...a),
  fetchSharedDiagrams: () => Promise.resolve({ entries: [sharedEntry], unreadable: [] }),
  fetchSharedDiagram: () => Promise.resolve({ ...sharedEntry, body: "flowchart LR\n  a --> b", revision: "r1" }),
  deleteInboxNote: vi.fn(),
  reorderInboxNotes: vi.fn(),
  fetchInboxSummary: () => Promise.resolve({ openRequests: 0 }),
  fetchInboxGraph: (...a: unknown[]) => graphFetch(...a),
  fetchInboxAgentJob: vi.fn(),
  connectInboxAgentStream: (_id: string, cb: StreamCallbacks) => {
    stream = cb;
    return () => {
      stream = null;
    };
  },
}));

// Mermaid pulls a large async graph that has no place in a list-behaviour test.
vi.mock("./inboxMarkdown", () => ({
  // Mirrors the real renderer's edit button for a diagram, so the preview's
  // click delegation can be exercised.
  renderDraftMarkdown: (s: string, o?: { editableDiagrams?: boolean }) =>
    Promise.resolve(
      o?.editableDiagrams && s.includes("```mermaid")
        ? `<p>prose</p><div class="diagram-block"><button type="button" data-diagram-edit="0">Edit diagram</button></div>`
        : `<p>${s}</p>`,
    ),
  sanitize: (s: string) => s,
  renderCommentMarkdown: (s: string) => `<p>${s}</p>`,
  renderMermaidSvg: () => Promise.resolve("<svg></svg>"),
}));

// The solution tabs talk to their own client; list behaviour never needs it.
vi.mock("./solutionApi", async () => {
  const { fakeApi } = await import("./solutionTestApi");
  const actual = await vi.importActual<typeof import("./solutionApi")>("./solutionApi");
  return { ...actual, solutionApi: fakeApi() };
});

import InboxView from "./InboxView";
import * as inboxApi from "./api";
import { solutionApi } from "./solutionApi";
import { view as solutionView } from "./solutionTestApi";

beforeAll(() => {
  if (!HTMLDialogElement.prototype.showModal) {
    HTMLDialogElement.prototype.showModal = function () {
      this.open = true;
    };
    HTMLDialogElement.prototype.close = function () {
      this.open = false;
    };
  }
});

const summary = (over: Partial<Record<string, unknown>> = {}) => ({
  id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
  title: "Rework the scorer",
  status: "Draft",
  updatedAt: "2026-09-28T00:00:00Z",
  project: null,
  isRaw: false,
  ...over,
});

const ID = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

const full = (over: Partial<Record<string, unknown>> = {}) => ({
  id: ID,
  title: "Rework the scorer",
  status: "Draft",
  createdAt: "2026-09-28T00:00:00Z",
  updatedAt: "2026-09-28T00:00:00Z",
  body: "## notes",
  bodyHash: "h1",
  project: null,
  priority: "P2",
  prioritySource: "agent",
  conversions: [],
  raw: null,
  ...over,
});

const job = (over: Partial<Record<string, unknown>> = {}) => ({
  jobId: "J1",
  draftId: ID,
  kind: "draft_help",
  requestId: null,
  attempt: 1,
  status: "succeeded",
  output: { jobKind: "draft_help", proposed_body: "proposed body", summary: "Tightened." },
  error: null,
  reseeded: false,
  enqueuedAt: "",
  startedAt: null,
  finishedAt: null,
  ...over,
});

beforeEach(() => {
  vi.clearAllMocks();
  stream = null;
  drafts.mockResolvedValue({ drafts: [summary()] });
  comments.mockResolvedValue({ overall: [], worktrees: [] });
  requests.mockResolvedValue({ requests: [] });
});

describe("InboxView", () => {
  it("lists drafts", async () => {
    render(<InboxView />);
    expect(await screen.findByText("Rework the scorer")).toBeInTheDocument();
  });

  it("shows a resolved project by name and an unresolved one as unresolved", async () => {
    drafts.mockResolvedValue({
      drafts: [
        summary({
          id: "01AAA",
          title: "Linked",
          project: { path: "/code/acme", name: "acme", resolved: true },
        }),
        summary({
          id: "01BBB",
          title: "Moved",
          project: { path: "/gone", name: null, resolved: false },
        }),
      ],
    });
    render(<InboxView />);
    expect(await screen.findByText("acme")).toBeInTheDocument();
    expect(await screen.findByText("unresolved project")).toBeInTheDocument();
  });

  it("labels an unparseable draft rather than showing a blank row", async () => {
    drafts.mockResolvedValue({
      drafts: [summary({ title: "", isRaw: true })],
    });
    render(<InboxView />);
    expect(await screen.findByText("(unparseable)")).toBeInTheDocument();
  });

  // TS-10 (inbox_completed_filter)
  it("lists completed items, labelled and dimmed, only when asked", async () => {
    const user = userEvent.setup();
    const active = summary({ id: "01A", title: "Active one" });
    const completed = [
      summary({ id: "01B", title: "Shipped", closedAt: "2026-12-20T10:00:00Z" }),
      summary({ id: "01C", title: "Never mind", status: "Dropped" }),
    ];
    drafts.mockImplementation((q: { includeCompleted?: boolean }) =>
      Promise.resolve({ drafts: q.includeCompleted ? [active, ...completed] : [active] }),
    );
    render(<InboxView />);
    await screen.findByText("Active one");
    expect(drafts).toHaveBeenLastCalledWith({ search: undefined, includeCompleted: false });
    expect(screen.queryByText("Shipped")).toBeNull();
    expect(screen.queryByText(/show dropped/i)).toBeNull();

    await user.click(screen.getByLabelText("Show completed items"));
    const row = async (title: string) => (await screen.findByText(title)).closest("button") as HTMLElement;
    expect(within(await row("Shipped")).getByText("Closed")).toBeInTheDocument();
    expect(await row("Shipped")).toHaveClass("opacity-60");
    expect(within(await row("Never mind")).getAllByText("Dropped")).toHaveLength(1);
    expect(await row("Never mind")).toHaveClass("opacity-60");
    expect(await row("Active one")).not.toHaveClass("opacity-60");

    await user.type(screen.getByLabelText(/search drafts/i), "s");
    await waitFor(() => expect(drafts).toHaveBeenLastCalledWith({ search: "s", includeCompleted: true }));
  });

  // TS-10 (inbox_completed_filter)
  it("lists items that do not parse, and marks a closed one", async () => {
    const open = summary({ id: "01A", title: "", isRaw: true });
    const closed = summary({ id: "01B", title: "", isRaw: true, closedAt: "2026-12-20T10:00:00Z" });
    drafts.mockImplementation((q: { includeCompleted?: boolean }) =>
      Promise.resolve({ drafts: q.includeCompleted ? [open, closed] : [open] }),
    );
    render(<InboxView />);
    expect(await screen.findAllByText("(unparseable)")).toHaveLength(1);
    await userEvent.setup().click(screen.getByLabelText("Show completed items"));
    await waitFor(() => expect(screen.getAllByText("(unparseable)")).toHaveLength(2));
    const rows = screen.getAllByText("(unparseable)").map((t) => t.closest("button") as HTMLElement);
    expect(rows.map((r) => within(r).queryByText("Closed") !== null).sort()).toEqual([false, true]);
  });

  it("passes the search box through to the server", async () => {
    const user = userEvent.setup();
    render(<InboxView />);
    await waitFor(() => expect(drafts).toHaveBeenCalled());
    await user.type(screen.getByLabelText(/search drafts/i), "scorer");
    await waitFor(() =>
      expect(drafts).toHaveBeenLastCalledWith(
        expect.objectContaining({ search: "scorer" }),
      ),
    );
  });

  it("opens a draft into the editor", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue({
      id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
      title: "Rework the scorer",
      status: "Draft",
      body: "## notes",
      bodyHash: "h1",
      project: null,
      raw: null,
    });
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    expect(await screen.findByLabelText("Draft body")).toHaveValue("## notes");
  });

  it("shows the parse error for an unparseable draft instead of an editor", async () => {
    const user = userEvent.setup();
    drafts.mockResolvedValue({ drafts: [summary({ title: "", isRaw: true })] });
    draft.mockResolvedValue({
      id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
      title: "",
      status: "Draft",
      body: "",
      bodyHash: "",
      project: null,
      raw: { text: "---\nbroken\n", error: "bad yaml" },
    });
    render(<InboxView />);
    await user.click(await screen.findByText("(unparseable)"));
    expect(await screen.findByText(/bad yaml/)).toBeInTheDocument();
    expect(screen.queryByLabelText("Draft body")).not.toBeInTheDocument();
  });

  it("confirms before deleting, and warns harder for a promoted draft", async () => {
    const user = userEvent.setup();
    drafts.mockResolvedValue({
      drafts: [summary({ title: "Shipped", status: "Promoted" })],
    });
    draft.mockResolvedValue({
      id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
      title: "Shipped",
      status: "Promoted",
      body: "x",
      bodyHash: "h",
      project: null,
      raw: null,
    });
    del.mockResolvedValue({ ok: true });

    render(<InboxView />);
    await user.click(await screen.findByText("Shipped"));
    await user.click(await screen.findByRole("button", { name: "Delete" }));

    // The warning names the real consequence, not a generic "are you sure".
    expect(
      await screen.findByText(/only record of the prompts/i),
    ).toBeInTheDocument();
    expect(del).not.toHaveBeenCalled();

    // Two "Delete" buttons exist once the dialog is up: the toolbar's and the
    // dialog's confirm. The confirm is the one that acts.
    const dialog = document.querySelector("dialog")!;
    await user.click(within(dialog).getByRole("button", { name: "Delete" }));
    await waitFor(() =>
      // `confirmed` must be true or the server refuses a promoted draft.
      expect(del).toHaveBeenCalledWith("01ARZ3NDEKTSV4RRFFQ69G5FAV", true),
    );
  });

  it("cancelling the delete leaves the draft alone", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue({
      id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
      title: "Rework the scorer",
      status: "Draft",
      body: "x",
      bodyHash: "h",
      project: null,
      raw: null,
    });
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.click(await screen.findByRole("button", { name: "Delete" }));
    const dialog = document.querySelector("dialog")!;
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(del).not.toHaveBeenCalled();
  });

  it("badges each item's priority and who set it", async () => {
    drafts.mockResolvedValue({
      drafts: [summary({ priority: "P1", prioritySource: "operator" })],
    });
    render(<InboxView />);
    const badge = await screen.findByText("P1");
    expect(badge).toHaveAttribute("title", expect.stringMatching(/operator/i));
  });

  it("lists by priority, then newest", async () => {
    drafts.mockResolvedValue({
      drafts: [
        summary({ id: "01C", title: "Later", priority: "P3", createdAt: "2026-09-30T00:00:00Z" }),
        summary({ id: "01B", title: "Newer", priority: "P1", createdAt: "2026-09-29T00:00:00Z" }),
        summary({ id: "01A", title: "Urgent", priority: "P0", createdAt: "2026-09-01T00:00:00Z" }),
        summary({ id: "01D", title: "Older", priority: "P1", createdAt: "2026-09-02T00:00:00Z" }),
      ],
    });
    render(<InboxView />);
    await screen.findByText("Urgent");
    const titles = screen
      .getAllByRole("listitem")
      .map((li) => within(li).queryByText(/^(Urgent|Newer|Older|Later)$/)?.textContent);
    expect(titles).toEqual(["Urgent", "Newer", "Older", "Later"]);
  });

  // TS-55: a failed triage or delivery flags the item in the list.
  it("flags an item whose requests need the operator", async () => {
    drafts.mockResolvedValue({
      drafts: [
        summary({ id: "01A", title: "Stuck", flagged: true }),
        summary({ id: "01B", title: "Fine", flagged: false }),
      ],
    });
    render(<InboxView />);
    const stuck = (await screen.findByText("Stuck")).closest("li")!;
    expect(within(stuck).getByLabelText(/needs attention/i)).toBeInTheDocument();
    const fine = screen.getByText("Fine").closest("li")!;
    expect(within(fine).queryByLabelText(/needs attention/i)).toBeNull();
  });

  it("sets a priority override from the open item", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    setPriority.mockResolvedValue(full({ priority: "P0", prioritySource: "operator" }));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.selectOptions(await screen.findByLabelText("Priority"), "P0");
    expect(setPriority).toHaveBeenCalledWith(ID, "P0");
    expect(await screen.findByText(/operator override/i)).toBeInTheDocument();
    await waitFor(() => expect(drafts.mock.calls.length).toBeGreaterThan(1));
  });

  // TS-66: the editor carries the PHI / provider warning while open.
  it("warns in the editor that PHI is prohibited and content goes to the model provider", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await screen.findByLabelText("Draft body");
    const notes = screen.getAllByRole("note");
    expect(notes.some((n) => /PHI/.test(n.textContent ?? "") && /model provider/i.test(n.textContent ?? ""))).toBe(true);
  });

  // TS-02: proposal shown; accepting puts it in the editor via the hash-gated PUT.
  it("applies an accepted draft-help proposal through the hash-gated save", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    draftHelp.mockResolvedValue({ jobId: "J1" });
    save.mockResolvedValue(full({ body: "proposed body", bodyHash: "h2" }));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.click(await screen.findByRole("button", { name: "Draft help" }));
    await user.type(screen.getByLabelText("Draft help instruction"), "tighten");
    await user.click(screen.getByRole("button", { name: "Ask agent" }));
    expect(draftHelp).toHaveBeenCalledWith(ID, "tighten");

    await waitFor(() => expect(stream).not.toBeNull());
    // Another job's result is not ours to show.
    act(() => stream!.onJob(job({ jobId: "OTHER", output: { jobKind: "draft_help", proposed_body: "nope", summary: "x" } })));
    expect(screen.queryByText("nope")).toBeNull();
    act(() => stream!.onJob(job()));

    const region = await screen.findByRole("region", { name: "Draft help proposal" });
    expect(within(region).getByText("Tightened.")).toBeInTheDocument();
    expect(save).not.toHaveBeenCalled();
    await user.click(within(region).getByRole("button", { name: "Accept" }));
    await waitFor(() => expect(save).toHaveBeenCalledWith(ID, "h1", "proposed body"));
    expect(screen.getByLabelText("Draft body")).toHaveValue("proposed body");
  });

  // TS-04: the body moved; both versions shown; saved only once resolved.
  it("opens a merge view on a 409 and saves only the resolved text", async () => {
    const user = userEvent.setup();
    draft
      .mockResolvedValueOnce(full())
      .mockResolvedValue(full({ body: "disk edit", bodyHash: "h2" }));
    draftHelp.mockResolvedValue({ jobId: "J1" });
    save
      .mockRejectedValueOnce(new Error("HTTP 409"))
      .mockResolvedValue(full({ body: "merged", bodyHash: "h3" }));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.click(await screen.findByRole("button", { name: "Draft help" }));
    await user.click(screen.getByRole("button", { name: "Ask agent" }));
    await waitFor(() => expect(stream).not.toBeNull());
    act(() => stream!.onJob(job()));
    await user.click(await screen.findByRole("button", { name: "Accept" }));

    const merge = await screen.findByRole("region", { name: "Resolve conflict" });
    expect(within(merge).getByLabelText("On disk")).toHaveTextContent("disk edit");
    expect(within(merge).getByLabelText("Proposed")).toHaveTextContent("proposed body");
    expect(save).toHaveBeenCalledTimes(1);

    const merged = within(merge).getByLabelText("Merged body");
    await user.clear(merged);
    await user.type(merged, "merged");
    expect(save).toHaveBeenCalledTimes(1);
    await user.click(within(merge).getByRole("button", { name: "Save merged" }));
    await waitFor(() => expect(save).toHaveBeenLastCalledWith(ID, "h2", "merged"));
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "Resolve conflict" })).toBeNull(),
    );
    expect(screen.getByLabelText("Draft body")).toHaveValue("merged");
  });

  it("shows the item's requests and confirms one", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    const req = {
      requestId: "R1",
      worktree: { project: "/code/acme", branch: "fix-x" },
      title: "Which loader?",
      body: "?",
      status: "proposed",
      flagged: false,
      proposalId: "P1",
      proposal: "Use the new one.",
      proposalHash: "ph",
      proposalWarnings: [],
      contentHash: null,
      confirmedText: null,
      lastReason: null,
      lastError: null,
      attempts: 0,
      warnings: [],
      openedAt: "2026-09-30T00:00:00Z",
    };
    requests.mockResolvedValue({ requests: [req] });
    confirmRequest.mockResolvedValue({ request: { ...req, status: "resolved" } });
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.click(await screen.findByRole("tab", { name: /Requests/ }));
    expect(await screen.findByText("Which loader?")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Confirm" }));
    expect(confirmRequest).toHaveBeenCalledWith(ID, "R1", { contentHash: "ph" });
    await waitFor(() => expect(requests.mock.calls.length).toBeGreaterThan(1));
  });

  it("posts a comment and refreshes the threads", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(
      full({
        conversions: [
          { projectPath: "/code/acme", branch: "fix-x", prompt: "p", outcome: "created", at: "" },
        ],
      }),
    );
    postComment.mockResolvedValue({
      comment: {
        eventId: "E1",
        ts: "",
        author: "operator",
        caller: null,
        kind: "note",
        body: "hi",
        title: null,
        requestId: null,
        parentEventId: null,
        warnings: [],
        redacted: false,
      },
    });
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.click(await screen.findByRole("tab", { name: /Comments/ }));
    await user.selectOptions(await screen.findByLabelText("Comment thread"), "acme · fix-x");
    await user.type(screen.getByLabelText("Comment"), "hi");
    await user.click(screen.getByRole("button", { name: "Post comment" }));
    expect(postComment).toHaveBeenCalledWith(
      ID,
      "hi",
      { project: "/code/acme", branch: "fix-x" },
      true,
    );
    await waitFor(() => expect(comments.mock.calls.length).toBeGreaterThan(1));
  });

  it("refreshes requests and priority when a triage job finishes", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await waitFor(() => expect(stream).not.toBeNull());
    const before = requests.mock.calls.length;
    act(() =>
      stream!.onJob(job({ kind: "triage", requestId: "R1", status: "succeeded", output: null })),
    );
    await waitFor(() => expect(requests.mock.calls.length).toBeGreaterThan(before));
  });

  describe("diagrams", () => {
    const FENCE_BODY = "## notes\n\n```mermaid\nclassDiagram\n  class Order\n```\n\nafter";

    it("inserts a diagram drawn from the toolbar at the cursor", async () => {
      const user = userEvent.setup();
      draft.mockResolvedValue(full({ body: "## notes" }));
      render(<InboxView />);
      await user.click(await screen.findByText("Rework the scorer"));
      const textarea = (await screen.findByLabelText("Draft body")) as HTMLTextAreaElement;
      textarea.setSelectionRange(8, 8);

      await user.click(screen.getByRole("button", { name: "Insert or edit a diagram" }));
      await user.click(await screen.findByRole("button", { name: /Class diagram/ }));
      await user.click(screen.getByRole("button", { name: "+ Class" }));
      await user.click(screen.getByRole("button", { name: "Insert diagram" }));

      expect(screen.queryByRole("dialog", { name: "Diagram editor" })).toBeNull();
      expect(textarea.value).toMatch(/^## notes\n\n```mermaid\nclassDiagram\n  class Class\n  %% sebenza:layout .*\n```\n$/);
    });

    it("edits a diagram from the preview's edit button, leaving the prose alone", async () => {
      const user = userEvent.setup();
      draft.mockResolvedValue(full({ body: FENCE_BODY }));
      render(<InboxView />);
      await user.click(await screen.findByText("Rework the scorer"));
      await user.click(await screen.findByRole("button", { name: "Edit diagram" }));

      await user.click(await screen.findByRole("tab", { name: "source" }));
      const src = screen.getByLabelText("Mermaid source");
      await user.clear(src);
      await user.type(src, "flowchart LR\n  a --> b");
      await user.click(screen.getByRole("button", { name: "Update diagram" }));

      expect(screen.getByLabelText("Draft body")).toHaveValue(
        "## notes\n\n```mermaid\nflowchart LR\n  a --> b\n```\n\nafter",
      );
    });

    it("opens the fence under the cursor rather than inserting a new one", async () => {
      const user = userEvent.setup();
      draft.mockResolvedValue(full({ body: FENCE_BODY }));
      render(<InboxView />);
      await user.click(await screen.findByText("Rework the scorer"));
      const textarea = (await screen.findByLabelText("Draft body")) as HTMLTextAreaElement;
      const inside = FENCE_BODY.indexOf("class Order");
      textarea.setSelectionRange(inside, inside);

      await user.click(screen.getByRole("button", { name: "Insert or edit a diagram" }));
      expect(await screen.findByRole("button", { name: "Update diagram" })).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: "Cancel" }));
      expect(textarea).toHaveValue(FENCE_BODY);
    });
  });
});

// TS-15 characterisation: the editor's autosave, conflict and item-switch
// behaviour, pinned before its state moves into a shared hook.
describe("InboxView note editing", () => {
  const SECOND = "01ARZ3NDEKTSV4RRFFQ69G5FAW";
  const wait = { timeout: 3000 };

  it("autosaves typing against the loaded hash", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    save.mockResolvedValue(full({ body: "## notes!", bodyHash: "h2" }));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.type(await screen.findByLabelText("Draft body"), "!");
    await waitFor(() => expect(save).toHaveBeenCalledWith(ID, "h1", "## notes!"), wait);
    expect(save).toHaveBeenCalledTimes(1);
    expect(await screen.findByText("Saved")).toBeInTheDocument();
  });

  it("offers Keep mine and Load theirs on a conflict", async () => {
    const user = userEvent.setup();
    draft
      .mockResolvedValueOnce(full())
      .mockResolvedValue(full({ body: "disk edit", bodyHash: "h2" }));
    save
      .mockRejectedValueOnce(new Error("HTTP 409"))
      .mockResolvedValue(full({ body: "## notes!", bodyHash: "h3" }));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.type(await screen.findByLabelText("Draft body"), "!");
    const alert = await screen.findByText(/changed on disk while you were editing/, undefined, wait);
    expect(screen.getByLabelText("Draft body")).toHaveValue("## notes!");
    await user.click(within(alert.closest("[role=alert]") as HTMLElement).getByRole("button", { name: "Keep mine" }));
    await waitFor(() => expect(save).toHaveBeenLastCalledWith(ID, "h2", "## notes!"));
  });

  it("loads theirs on request, dropping the unsaved typing", async () => {
    const user = userEvent.setup();
    draft
      .mockResolvedValueOnce(full())
      .mockResolvedValue(full({ body: "disk edit", bodyHash: "h2" }));
    save.mockRejectedValueOnce(new Error("HTTP 409"));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.type(await screen.findByLabelText("Draft body"), "!");
    await screen.findByText(/changed on disk while you were editing/, undefined, wait);
    await user.click(screen.getByRole("button", { name: "Load theirs" }));
    expect(screen.getByLabelText("Draft body")).toHaveValue("disk edit");
    expect(screen.getByText("Reloaded from disk.")).toBeInTheDocument();
  });

  it("switching items drops a pending autosave and loads the other body", async () => {
    const user = userEvent.setup();
    drafts.mockResolvedValue({
      drafts: [summary(), summary({ id: SECOND, title: "Second item", updatedAt: "2026-09-27T00:00:00Z" })],
    });
    draft.mockImplementation(async (id: string) =>
      id === SECOND ? full({ id: SECOND, title: "Second item", body: "second body", bodyHash: "s1" }) : full(),
    );
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.type(await screen.findByLabelText("Draft body"), "!");
    await user.click(screen.getByText("Second item"));
    await waitFor(() => expect(screen.getByLabelText("Draft body")).toHaveValue("second body"));
    await new Promise((r) => setTimeout(r, 1000));
    expect(save).not.toHaveBeenCalled();
  });
});

// The inbox's view of a closed solution (UC-05) and of an accepted one
// that someone tries to drop (UC-01c).
describe("InboxView closed solutions", () => {
  const closedAt = "2026-12-20T10:00:00Z";
  const wait = { timeout: 3000 };

  // TS-39: a closed solution is marked Closed in the list.
  it("marks a closed solution in the list", async () => {
    drafts.mockResolvedValue({ drafts: [summary({ kind: "solution", closedAt })] });
    render(<InboxView />);
    const row = (await screen.findByText("Rework the scorer")).closest("button, li, a") as HTMLElement;
    expect(within(row).getByText("Closed")).toBeInTheDocument();
  });

  // TS-54: its item view reads but offers no edit, convert, drop or delete,
  // and points to the workspace.
  it("opens a closed solution read-only", async () => {
    const user = userEvent.setup();
    drafts.mockResolvedValue({ drafts: [summary({ closedAt })] });
    draft.mockResolvedValue(full({ closedAt }));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    const note = await screen.findByRole("note", { name: "Closed solution" });
    expect(note).toHaveTextContent("read-only");
    expect(within(note).getByRole("link", { name: "Open its workspace" })).toHaveAttribute(
      "href",
      `/inbox/solutions/${ID}`,
    );
    for (const name of ["Convert", "Drop", "Delete", "Draft help"]) {
      expect(screen.queryByRole("button", { name })).toBeNull();
    }
    expect(screen.getByLabelText("Draft body")).toBeDisabled();
    expect(screen.queryByLabelText("Comment")).toBeNull();
  });

  // TS-49: a stale tab's save answered 409 solution_closed keeps the typing,
  // shows the closed state and offers no merge.
  it("keeps a stale tab's draft when the save finds the solution closed", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    const { ApiResponseError } = await import("./api-contract/client");
    save.mockRejectedValue(new ApiResponseError("This solution is closed.", 409, "solution_closed"));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.type(await screen.findByLabelText("Draft body"), " more");
    expect(await screen.findByText(/closed as complete; your text was not saved/, undefined, wait)).toBeInTheDocument();
    expect(screen.getByLabelText("Draft body")).toHaveValue("## notes more");
    expect(screen.queryByText(/changed on disk while you were editing/)).toBeNull();
    expect(screen.getByRole("note", { name: "Closed solution" })).toHaveTextContent("read-only");
    expect(draft).toHaveBeenCalledTimes(1);
  });

  // TS-68: dropping an accepted solution is refused with use_close; the page
  // says so and points to Close, and nothing else changes.
  it("points to Close when an accepted solution cannot be dropped", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full({ kind: "solution" }));
    const { ApiResponseError } = await import("./api-contract/client");
    patch.mockRejectedValue(new ApiResponseError("Use close.", 409, "use_close"));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    await user.click(await screen.findByRole("button", { name: "Drop" }));
    const alert = await screen.findByText(/is not dropped: close it as complete instead/);
    expect(within(alert.closest("[role=alert]") as HTMLElement).getByRole("link")).toHaveAttribute(
      "href",
      `/inbox/solutions/${ID}`,
    );
    expect(patch).toHaveBeenCalledWith(ID, { status: "Dropped" });
  });
});

describe("InboxView notes", () => {
  const A = { id: "n1", type: "general", title: "Problem", body: "Graph view", hash: "ha" };
  const B = { id: "ac11", type: "acceptance_criteria", title: "Acceptance Criteria", body: "- AC", hash: "hb" };
  const multi = (over: Partial<Record<string, unknown>> = {}) =>
    full({ body: "<!-- markers -->", notes: [A, B], listHash: "lh", ...over });

  it("edits a multi-note item note by note", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(multi());
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    expect(await screen.findByRole("region", { name: "Note: Acceptance Criteria" })).toBeInTheDocument();
    expect(screen.queryByLabelText("Draft body")).toBeNull();
  });

  // TS-20: the reload turns the plain body into a list of notes, which must
  // not close the picker over it.
  it("keeps the import picker open when a reload adds notes to a plain item", async () => {
    const n1 = { id: "n1", type: "general", title: "Note", body: "## notes", hash: "h1" };
    const n2 = { id: "n2", type: "context", title: "Theirs", body: "x", hash: "h2" };
    draft.mockResolvedValueOnce(full({ notes: [n1], listHash: "l1" }));
    draft.mockResolvedValue(full({ notes: [n1, n2], listHash: "l2" }));
    addNote.mockResolvedValueOnce({ kind: "conflict", current: null, listHash: "l2" });
    addNote.mockResolvedValueOnce({ kind: "ok", notes: [n1, n2], listHash: "l3" });
    render(<InboxView />);
    await userEvent.click(await screen.findByText("Rework the scorer"));
    await userEvent.click(await screen.findByRole("button", { name: "Import diagram" }));
    await userEvent.click(await screen.findByRole("button", { name: /Dispatch/ }));
    await screen.findByLabelText("Title of the new note");
    await userEvent.click(screen.getByRole("button", { name: "Import" }));
    expect(await screen.findByText(/notes changed since you opened them/)).toBeInTheDocument();
    expect(await screen.findByRole("region", { name: "Note: Theirs" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Import" }));
    await waitFor(() => expect(screen.queryByLabelText("Title of the new note")).toBeNull());
    expect(addNote.mock.calls.map((c) => c[2])).toEqual(["l1", "l2"]);
    expect(screen.getAllByRole("button", { name: "Import diagram" })).toHaveLength(1);
  });

  it("keeps the plain editor for a single default note, with Add note", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(
      full({ notes: [{ id: "n1", type: "general", title: "Note", body: "## notes", hash: "h" }], listHash: "lh" }),
    );
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    expect(await screen.findByLabelText("Draft body")).toHaveValue("## notes");
    expect(screen.getByRole("button", { name: "Add note" })).toBeInTheDocument();
  });

  // TS-67: notes edited after the last conversion are flagged.
  it("flags notes changed since conversion", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(
      multi({ conversions: [{ projectPath: "/p", branch: "b", prompt: "", outcome: "created", at: "t", notesListHash: "old" }] }),
    );
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    expect(await screen.findByText("Notes changed since conversion")).toBeInTheDocument();
  });

  // TS-72: draft help aimed at one note replaces that note only.
  it("applies draft help to the note it was asked about", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(multi());
    draftHelp.mockResolvedValue({ jobId: "J1" });
    updateNote.mockResolvedValue({ kind: "ok", notes: [A, { ...B, body: "proposed body", hash: "hb2" }], listHash: "lh2" });
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    const b = await screen.findByRole("region", { name: "Note: Acceptance Criteria" });
    await user.click(within(b).getByRole("button", { name: "Improve with agent" }));
    await user.click(screen.getByRole("button", { name: "Ask agent" }));
    expect(draftHelp).toHaveBeenCalledWith(ID, undefined, "ac11");
    await waitFor(() => expect(stream).not.toBeNull());
    act(() => stream!.onJob(job()));
    const region = await screen.findByRole("region", { name: "Draft help proposal" });
    await user.click(within(region).getByRole("button", { name: "Accept" }));
    await waitFor(() =>
      expect(updateNote).toHaveBeenCalledWith(ID, "ac11", { body: "proposed body" }, "hb"),
    );
    expect(updateNote).toHaveBeenCalledTimes(1);
    expect(save).not.toHaveBeenCalled();
  });
});

describe("InboxView graph tab", () => {
  it("switches the item page to its graph", async () => {
    const user = userEvent.setup();
    draft.mockResolvedValue(full());
    graphFetch.mockResolvedValue({
      kind: "graph",
      graph: {
        draftId: ID, generatedAt: "t", etag: "e", truncated: false,
        progress: { done: 0, total: 0 }, failed: 0, unavailable: 0, worktrees: [], edges: [],
      },
    });
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    expect(await screen.findByLabelText("Draft body")).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: "Graph" }));
    expect(await screen.findByText(/not been converted into worktrees yet/)).toBeInTheDocument();
    expect(graphFetch).toHaveBeenCalledWith(ID, undefined, expect.any(AbortSignal));
    expect(screen.queryByLabelText("Draft body")).toBeNull();
    await user.click(screen.getByRole("tab", { name: "Notes" }));
    expect(await screen.findByLabelText("Draft body")).toBeInTheDocument();
  });

  // TS-01: "+ Solution" creates a solution item, which opens on exactly
  // Coordinator, Design and Graph; a note keeps Notes and Graph (TS-55).
  it("opens a new solution item on Coordinator, Design and Graph", async () => {
    const user = userEvent.setup();
    const solution = full({ id: "01SOL", title: "Billing", kind: "solution", notes: [], listHash: "" });
    vi.mocked(inboxApi.createInboxDraft).mockResolvedValue(solution as never);
    drafts.mockResolvedValue({ drafts: [summary({ id: "01SOL", title: "Billing" })] });
    draft.mockResolvedValue(solution);
    render(<InboxView />);
    await user.click(await screen.findByTitle("New solution"));
    await user.type(screen.getByPlaceholderText("What is this about?"), "Billing");
    await user.click(screen.getByRole("button", { name: "Create" }));
    expect(inboxApi.createInboxDraft).toHaveBeenCalledWith("Billing", "solution");
    const tabs = await screen.findByRole("tablist", { name: "Item view" });
    await waitFor(() =>
      expect(within(tabs).getAllByRole("tab").map((t) => t.textContent)).toEqual([
        "Coordinator",
        "Design",
        "Graph",
      ]),
    );
    expect(await screen.findByRole("region", { name: "Coordinator chat" })).toBeInTheDocument();
  });

  it("keeps Notes and Graph for a plain note", async () => {
    draft.mockResolvedValue(full());
    render(<InboxView />);
    await userEvent.click(await screen.findByText("Rework the scorer"));
    const tabs = await screen.findByRole("tablist", { name: "Item view" });
    expect(within(tabs).getAllByRole("tab").map((t) => t.textContent)).toEqual(["Notes", "Graph"]);
  });
});

describe("InboxView full screen", () => {
  const ids = Array.from({ length: 30 }, (_, i) => `req-${String(i + 1).padStart(2, "0")}`);
  const listed = [
    summary({ id: "req-a", title: "Sample request A" }),
    summary({ id: "req-b", title: "Sample request B" }),
    summary({ id: "req-s", title: "Sample solution" }),
    ...ids.map((id) => summary({ id, title: `Sample request ${id}` })),
  ];
  const notes = [
    { id: "n1", type: "general", title: "Problem", body: "Slow invoices", hash: "h1" },
    { id: "n2", type: "constraints", title: "Constraints", body: "Only synthetic data", hash: "h2" },
  ];
  const items: Record<string, unknown> = {
    "req-a": full({ id: "req-a", title: "Sample request A", body: "Body of A" }),
    "req-b": full({ id: "req-b", title: "Sample request B", body: "Body of B" }),
    "req-s": full({ id: "req-s", title: "Sample solution", kind: "solution", body: "Brief body", notes, listHash: "lh" }),
  };
  const fsRegion = () => screen.queryByRole("region", { name: "Full-screen request" });
  const list = () => screen.getByRole("list", { name: "Requests" });
  const row = (id: string) => list().querySelector<HTMLElement>(`[data-item-id="${id}"]`);

  beforeEach(() => {
    window.history.replaceState(null, "", "/inbox");
    drafts.mockResolvedValue({ drafts: listed });
    draft.mockImplementation((id: string) =>
      id in items ? Promise.resolve(items[id]) : Promise.reject(new Error("Not found (404)")),
    );
    Element.prototype.scrollIntoView = vi.fn();
  });

  afterEach(() => {
    window.history.replaceState(null, "", "/inbox");
  });

  async function openFromList(user: ReturnType<typeof userEvent.setup>) {
    await user.click(await screen.findByText("Sample request B"));
    await waitFor(() => expect(row("req-b")).toHaveAttribute("aria-current", "true"));
    list().scrollTop = 300;
    await user.click(screen.getByRole("button", { name: "Open Sample request B full screen" }));
    expect(await screen.findByRole("region", { name: "Full-screen request" })).toBeInTheDocument();
    list().scrollTop = 0;
  }

  function expectListRestored() {
    expect(fsRegion()).toBeNull();
    expect(window.location.pathname + window.location.search).toBe("/inbox");
    expect(row("req-b")).toHaveAttribute("aria-current", "true");
    expect(list().scrollTop).toBe(300);
  }

  // TS-01: entry from the list saves route, selection and scroll; Close restores them.
  it("opens from the list and Close restores the list context", async () => {
    const user = userEvent.setup();
    const push = vi.spyOn(window.history, "pushState");
    render(<InboxView />);
    await openFromList(user);
    expect(push).toHaveBeenCalledWith(
      expect.objectContaining({ fullscreen: { route: "/inbox", selection: "req-b", scroll: 300 } }),
      "",
      "/inbox?item=req-b&view=full",
    );
    expect(within(fsRegion()!).getByRole("heading", { name: "Sample request B" })).toBeInTheDocument();
    const length = window.history.length;
    await user.click(screen.getByRole("button", { name: "Close full screen" }));
    expectListRestored();
    expect(window.history.length).toBe(length);
    push.mockRestore();
  });

  // TS-02: Esc and browser Back restore the list context too.
  it("restores the list context on Esc and on Back", async () => {
    const user = userEvent.setup();
    render(<InboxView />);
    await openFromList(user);
    await user.keyboard("{Escape}");
    expectListRestored();
    await user.click(screen.getByRole("button", { name: "Open Sample request B full screen" }));
    expect(await screen.findByRole("region", { name: "Full-screen request" })).toBeInTheDocument();
    list().scrollTop = 0;
    act(() => window.history.back());
    await waitFor(() => expect(fsRegion()).toBeNull());
    expectListRestored();
  });

  // TS-03: entry from the detail returns to the detail on Close, Esc and Back.
  it.each(["close", "esc", "back"])("returns to the request detail (%s)", async (how) => {
    const user = userEvent.setup();
    window.history.replaceState(null, "", "/inbox?item=req-b");
    render(<InboxView />);
    expect(await screen.findByLabelText("Draft body")).toHaveValue("Body of B");
    await user.click(screen.getByRole("button", { name: "Open request full screen" }));
    expect(window.location.search).toBe("?item=req-b&view=full");
    expect(await screen.findByRole("region", { name: "Full-screen request" })).toBeInTheDocument();
    if (how === "close") await user.click(screen.getByRole("button", { name: "Close full screen" }));
    else if (how === "esc") await user.keyboard("{Escape}");
    else act(() => window.history.back());
    await waitFor(() => expect(fsRegion()).toBeNull());
    expect(window.location.search).toBe("?item=req-b");
    expect(row("req-b")).toHaveAttribute("aria-current", "true");
    expect(screen.getByLabelText("Draft body")).toHaveValue("Body of B");
  });

  // TS-04: the brief, the requirements and a note each open full screen via doc=.
  it.each([
    ["brief", "Open brief full screen", "Brief body"],
    ["requirements", "Open requirements full screen", "# R"],
    ["n2", "Open note Constraints full screen", "Only synthetic data"],
  ])("opens the %s document full screen and returns to the detail", async (key, opener, text) => {
    const user = userEvent.setup();
    window.history.replaceState(null, "", "/inbox?item=req-s");
    render(<InboxView />);
    await user.click(await screen.findByRole("button", { name: opener }));
    expect(new URLSearchParams(window.location.search).get("doc")).toBe(key);
    const region = await screen.findByRole("region", { name: "Full-screen request" });
    expect(await within(region).findByText(text)).toBeInTheDocument();
    await user.click(within(region).getByRole("button", { name: "Close full screen" }));
    expect(fsRegion()).toBeNull();
    expect(window.location.search).toBe("?item=req-s");
    expect(row("req-s")).toHaveAttribute("aria-current", "true");
  });

  // TS-05: after a direct load, Close and Esc land on the request, selected and in view.
  it.each(["close", "esc"])("lands on the request after a direct load (%s)", async (how) => {
    const user = userEvent.setup();
    window.history.replaceState(null, "", "/inbox?item=req-a&view=full");
    render(<InboxView />);
    const region = await screen.findByRole("region", { name: "Full-screen request" });
    expect(await within(region).findByRole("heading", { name: "Sample request A" })).toBeInTheDocument();
    await screen.findByText("Sample request B");
    if (how === "close") await user.click(screen.getByRole("button", { name: "Close full screen" }));
    else await user.keyboard("{Escape}");
    expect(fsRegion()).toBeNull();
    expect(window.location.search).toBe("?item=req-a");
    await waitFor(() => expect(row("req-a")).toHaveAttribute("aria-current", "true"));
    const scrolled = vi.mocked(Element.prototype.scrollIntoView).mock.contexts;
    expect(scrolled).toContain(row("req-a"));
  });

  // TS-06: after a direct load, Back follows browser history without re-entering.
  it("follows browser history on Back after a direct load", async () => {
    window.history.replaceState(null, "", "/elsewhere");
    window.history.pushState(null, "", "/inbox?item=req-a&view=full");
    render(<InboxView />);
    expect(await screen.findByRole("region", { name: "Full-screen request" })).toBeInTheDocument();
    const push = vi.spyOn(window.history, "pushState");
    const replace = vi.spyOn(window.history, "replaceState");
    act(() => window.history.back());
    await waitFor(() => expect(fsRegion()).toBeNull());
    expect(window.location.pathname).toBe("/elsewhere");
    expect(push).not.toHaveBeenCalled();
    expect(replace).not.toHaveBeenCalled();
    push.mockRestore();
    replace.mockRestore();
  });

  // TS-07: an unknown or inaccessible id, or an unknown doc key, shows not-found.
  it.each([
    ["/inbox?item=req-missing&view=full", "Not found (404)"],
    ["/inbox?item=req-locked&view=full", "Forbidden (403)"],
  ])("shows not-found for %s", async (url, error) => {
    draft.mockImplementation((id: string) =>
      id in items ? Promise.resolve(items[id]) : Promise.reject(new Error(error)),
    );
    window.history.replaceState(null, "", url);
    render(<InboxView />);
    const region = await screen.findByRole("region", { name: "Full-screen request" });
    expect(await within(region).findByRole("alert")).toHaveTextContent(/not found/i);
    expect(within(region).getByRole("button", { name: "Close full screen" })).toBeInTheDocument();
  });

  it("shows not-found for an unknown document of a valid request", async () => {
    window.history.replaceState(null, "", "/inbox?item=req-a&view=full&doc=nope");
    render(<InboxView />);
    const region = await screen.findByRole("region", { name: "Full-screen request" });
    expect(await within(region).findByRole("alert")).toHaveTextContent(/document was not found/i);
  });

  // TS-11: focus returns to the opener; Close has an accessible name.
  it("returns focus to the control that opened it", async () => {
    const user = userEvent.setup();
    render(<InboxView />);
    await screen.findByText("Sample request B");
    const opener = screen.getByRole("button", { name: "Open Sample request B full screen" });
    opener.focus();
    await user.keyboard("{Enter}");
    const close = await screen.findByRole("button", { name: "Close full screen" });
    expect(close).toHaveFocus();
    await user.keyboard("{Escape}");
    expect(fsRegion()).toBeNull();
    expect(opener).toHaveFocus();
  });

  it("opens a request card full screen, not the notes, and Close returns focus", async () => {
    const user = userEvent.setup();
    window.history.replaceState(null, "", "/inbox?item=req-a");
    requests.mockResolvedValue({
      requests: [{
        requestId: "R1",
        worktree: { project: "/code/acme", branch: "fix-x" },
        title: "Which loader?",
        body: "Should I use the new loader?",
        status: "proposed",
        flagged: false,
        proposalId: "P1",
        proposal: "Use the new one.",
        proposalHash: "ph",
        proposalWarnings: [],
        contentHash: null,
        confirmedText: null,
        lastReason: null,
        lastError: null,
        attempts: 0,
        warnings: [],
        openedAt: "2026-09-30T00:00:00Z",
        summary: { request: "fix-x: Which loader?", result: null },
        notice: null,
      }],
    });
    render(<InboxView />);
    const opener = await screen.findByRole("button", { name: "Open Which loader? full screen" });
    await user.click(opener);
    const full = await screen.findByRole("region", { name: "Full-screen request Which loader?" });
    expect(screen.queryByRole("region", { name: "Full-screen request" })).toBeNull();
    expect(within(full).getByText("Should I use the new loader?")).toBeInTheDocument();
    await user.click(within(full).getByRole("button", { name: "Close full screen" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: /Full-screen request/ })).toBeNull());
    expect(opener).toHaveFocus();
    expect(window.location.search).toBe("?item=req-a");
  });

  // TS-08: a handover's full-screen URL opens the Design tab and that handover, not the request view.
  it("opens a handover full screen from its URL", async () => {
    const card = {
      project: "/code/acme", slug: "acme", status: "drafted" as const, instructionHash: "ih",
      approvalValid: false, copyStale: false, rejection: null,
    };
    const viewMock = vi.mocked(solutionApi.view);
    viewMock.mockResolvedValue(solutionView({ handovers: [card] }));
    try {
      window.history.replaceState(null, "", "/inbox?item=req-s&handover=acme&view=full");
      render(<InboxView />);
      expect(await screen.findByRole("region", { name: "Full-screen handover acme" })).toBeInTheDocument();
      expect(fsRegion()).toBeNull();
      expect(screen.getByRole("tab", { name: "Design" })).toHaveAttribute("aria-selected", "true");
    } finally {
      viewMock.mockResolvedValue(solutionView());
    }
  });
});

// Items leaving, returning to and hidden from the active list
// (inbox_completed_filter_20261225).
describe("InboxView active list", () => {
  const closedAt = "2026-12-20T10:00:00Z";
  const wait = { timeout: 3000 };
  const type = (text: string) => userEvent.setup().type(screen.getByLabelText(/search drafts/i), text);
  const showCompleted = () => userEvent.setup().click(screen.getByLabelText("Show completed items"));
  const closedNote = () => screen.queryByRole("note", { name: "Closed solution" });

  const comeBack = {
    visibilitychange: () => document.dispatchEvent(new Event("visibilitychange")),
    pageshow: () => window.dispatchEvent(Object.assign(new Event("pageshow"), { persisted: true })),
  };

  async function openItem() {
    render(<InboxView />);
    await userEvent.setup().click(await screen.findByText("Rework the scorer"));
    return screen.findByLabelText("Draft body");
  }

  afterEach(() => window.history.replaceState(null, "", "/"));

  // TS-11
  it("takes a dropped item off the list and keeps it open", async () => {
    draft.mockResolvedValue(full());
    patch.mockResolvedValue({});
    await openItem();
    drafts.mockResolvedValue({ drafts: [] });
    draft.mockResolvedValue(full({ status: "Dropped" }));
    await userEvent.setup().click(screen.getByRole("button", { name: "Drop" }));
    expect(await screen.findByText("No active items.")).toBeInTheDocument();
    expect(screen.getByLabelText("Draft body")).toHaveValue("## notes");
  });

  // TS-12
  it.each(["visibilitychange", "pageshow"] as const)("follows a close and a reopen elsewhere on %s", async (event) => {
    draft.mockResolvedValue(full());
    const editor = await openItem();
    expect(editor).toBeEnabled();

    drafts.mockResolvedValue({ drafts: [] });
    draft.mockResolvedValue(full({ closedAt }));
    act(() => void comeBack[event]());
    await waitFor(() => expect(closedNote()).toBeInTheDocument());
    expect(screen.getByLabelText("Draft body")).toBeDisabled();
    expect(screen.getByText("No active items.")).toBeInTheDocument();

    drafts.mockResolvedValue({ drafts: [summary()] });
    draft.mockResolvedValue(full());
    act(() => void comeBack[event]());
    await waitFor(() => expect(closedNote()).toBeNull());
    expect(screen.getByLabelText("Draft body")).toBeEnabled();
    expect(await screen.findByRole("button", { name: /^P2.*Rework the scorer|Rework the scorer$/ })).toBeInTheDocument();
  });

  // TS-12: replies for the same item that come back out of order.
  describe("late replies for the open item", () => {
    /** Every item read from here on waits; answer them by number. */
    const hold = () => {
      const replies: ((d: unknown) => void)[] = [];
      draft.mockImplementation(() => new Promise((resolve) => replies.push(resolve)));
      return async (n: number, d: unknown) => {
        await waitFor(() => expect(replies.length).toBeGreaterThan(n));
        await act(async () => replies[n](d));
      };
    };
    const visible = () => act(() => void comeBack.visibilitychange());

    it("keeps a newer close over an older open", async () => {
      draft.mockResolvedValue(full());
      await openItem();
      const reply = hold();
      visible();
      visible();
      await reply(1, full({ closedAt }));
      await reply(0, full());
      expect(closedNote()).toBeInTheDocument();
      expect(screen.getByLabelText("Draft body")).toBeDisabled();
    });

    it("keeps a newer reopen over an older close", async () => {
      draft.mockResolvedValue(full({ closedAt }));
      await openItem();
      const reply = hold();
      visible();
      visible();
      await reply(1, full());
      await reply(0, full({ closedAt }));
      expect(closedNote()).toBeNull();
      expect(screen.getByLabelText("Draft body")).toBeEnabled();
    });

    it("still loads an item whose first read is overtaken", async () => {
      const reply = hold();
      render(<InboxView />);
      await userEvent.setup().click(await screen.findByText("Rework the scorer"));
      visible();
      await reply(1, full({ closedAt }));
      expect(closedNote()).toBeInTheDocument();
      await reply(0, full());
      expect(closedNote()).toBeInTheDocument();
      expect(screen.getByLabelText("Draft body")).toHaveValue("## notes");
    });

    it("does not send refused text again for a read older than the refusal", async () => {
      const { ApiResponseError } = await import("./api-contract/client");
      save.mockReset().mockRejectedValue(new ApiResponseError("This solution is closed.", 409, "solution_closed"));
      draft.mockResolvedValue(full());
      const editor = await openItem();
      const reply = hold();
      visible();
      await userEvent.setup().type(editor, " more");
      await waitFor(() => expect(closedNote()).toBeInTheDocument(), wait);
      await reply(0, full());
      expect(closedNote()).toBeInTheDocument();
      expect(save).toHaveBeenCalledTimes(1);
    });
  });

  // TS-12: whatever finishes after another item was picked stays off it.
  describe("switching items", () => {
    const OTHER = "01ARZ3NDEKTSV4RRFFQ69G5FB0";
    const other = (over = {}) => full({ id: OTHER, title: "Second", ...over });
    const both = () => drafts.mockResolvedValue({ drafts: [summary(), summary({ id: OTHER, title: "Second" })] });
    const pick = (title: string) => userEvent.setup().click(screen.getByText(title, { selector: "li *" }));
    const visible = () => act(() => void comeBack.visibilitychange());
    const later = () => {
      let resolve = (_: unknown) => {};
      let reject = (_: unknown) => {};
      const promise = new Promise((yes, no) => ([resolve, reject] = [yes, no]));
      return { promise, resolve: (v: unknown) => act(async () => resolve(v)), reject: () => act(async () => reject(new Error("offline"))) };
    };

    it("never edits one item under another's name when a read fails", async () => {
      both();
      draft.mockResolvedValue(full());
      await openItem();
      const [first, second] = [later(), later()];
      draft.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
      await pick("Second");
      expect(screen.queryByLabelText("Draft body")).toBeNull();
      visible();
      await second.reject();
      expect(await screen.findByText("offline")).toBeInTheDocument();
      await first.resolve(other());
      expect(screen.queryByLabelText("Draft body")).toBeNull();
      expect(save).not.toHaveBeenCalled();

      draft.mockResolvedValue(other({ body: "## notes" }));
      visible();
      expect(await screen.findByLabelText("Draft body")).toHaveValue("## notes");
      expect(screen.queryByText("offline")).toBeNull();
      save.mockReset().mockResolvedValue(other({ body: "## notes!", bodyHash: "h2" }));
      await userEvent.setup().type(screen.getByLabelText("Draft body"), "!");
      await waitFor(() => expect(save).toHaveBeenCalledWith(OTHER, "h1", "## notes!"), wait);
    });

    it.each([
      ["saved", () => Promise.resolve(full({ body: "## notes!", bodyHash: "LATE" }))],
      ["failed", () => Promise.reject(new Error("offline"))],
    ])("keeps a save that %s late off the next item", async (how, outcome) => {
      both();
      draft.mockImplementation((id: string) => Promise.resolve(id === OTHER ? other() : full()));
      const slow = later();
      save.mockReset().mockReturnValueOnce(slow.promise.then(outcome));
      await userEvent.setup().type(await openItem(), "!");
      await waitFor(() => expect(save).toHaveBeenCalledTimes(1), wait);
      await pick("Second");
      await waitFor(() => expect(screen.getByLabelText("Draft body")).toHaveValue("## notes"));
      await slow.resolve(null);
      const lost = screen.queryByText("The last change to the item you left was not saved.");
      expect(lost !== null).toBe(how === "failed");
      save.mockResolvedValue(other({ body: "## notes?", bodyHash: "h2" }));
      await userEvent.setup().type(screen.getByLabelText("Draft body"), "?");
      await waitFor(() => expect(save).toHaveBeenLastCalledWith(OTHER, "h1", "## notes?"), wait);
    });

    it.each(["still loading", "loaded"])("keeps a late note conflict off the next item, %s", async (when) => {
      both();
      const n1 = { id: "n1", type: "general", title: "Note", body: "## notes", hash: "h1" };
      const second = later();
      draft.mockImplementation((id: string) =>
        id === OTHER ? second.promise : Promise.resolve(full({ notes: [n1], listHash: "l1" })),
      );
      await openItem();
      const write = later();
      addNote.mockReset().mockReturnValueOnce(write.promise);
      await userEvent.setup().click(screen.getByRole("button", { name: "Add note" }));
      await waitFor(() => expect(addNote).toHaveBeenCalledTimes(1));
      await pick("Second");
      if (when === "loaded") await second.resolve(other({ body: "second text" }));
      const reads = draft.mock.calls.length;
      await write.resolve({ kind: "conflict", current: null, listHash: "l2" });
      expect(draft.mock.calls.length).toBe(reads);
      if (when !== "loaded") await second.resolve(other({ body: "second text" }));
      expect(await screen.findByLabelText("Draft body")).toHaveValue("second text");
      save.mockReset().mockResolvedValue(other({ body: "second text!", bodyHash: "h2" }));
      await userEvent.setup().type(screen.getByLabelText("Draft body"), "!");
      await waitFor(() => expect(save).toHaveBeenCalledWith(OTHER, "h1", "second text!"), wait);
    });

    it("stays on the next item when a drop of the last one ends", async () => {
      both();
      draft.mockImplementation((id: string) => Promise.resolve(id === OTHER ? other({ body: "second text" }) : full()));
      await openItem();
      const dropped = later();
      patch.mockReset().mockReturnValueOnce(dropped.promise);
      await userEvent.setup().click(screen.getByRole("button", { name: "Drop" }));
      await waitFor(() => expect(patch).toHaveBeenCalledTimes(1));
      await pick("Second");
      await waitFor(() => expect(screen.getByLabelText("Draft body")).toHaveValue("second text"));
      await dropped.resolve({});
      expect(screen.getByLabelText("Draft body")).toHaveValue("second text");
    });

    /** Open the first item, then pick the second, whose text is "second text". */
    const openBoth = async (first = {}) => {
      both();
      draft.mockImplementation((id: string) => Promise.resolve(id === OTHER ? other({ body: "second text" }) : full(first)));
      await openItem();
    };
    const pickSecond = async () => {
      await pick("Second");
      await waitFor(() => expect(screen.getByLabelText("Draft body")).toHaveValue("second text"));
    };
    const stillOnSecond = () => expect(screen.getByLabelText("Draft body")).toHaveValue("second text");

    it("stays on the next item when an answer to a request of the last one ends", async () => {
      const req = {
        requestId: "R1", worktree: { project: "/code/acme", branch: "fix-x" }, title: "Which loader?", body: "?",
        status: "proposed", flagged: false, proposalId: "P1", proposal: "Use the new one.", proposalHash: "ph",
        proposalWarnings: [], contentHash: null, confirmedText: null, lastReason: null, lastError: null,
        attempts: 0, warnings: [], openedAt: "2026-09-30T00:00:00Z",
      };
      requests.mockImplementation((id: string) => Promise.resolve({ requests: id === ID ? [req] : [] }));
      const answered = later();
      confirmRequest.mockReset().mockReturnValueOnce(answered.promise);
      await openBoth();
      await userEvent.setup().click(await screen.findByRole("button", { name: "Confirm" }));
      await pickSecond();
      draft.mockClear();
      await answered.resolve({ request: { ...req, status: "resolved" } });
      await waitFor(() => expect(draft).toHaveBeenCalled());
      expect(draft.mock.calls.map((c) => c[0])).toEqual([OTHER]);
      stillOnSecond();
    });

    it("does not tell the next item that it cannot be dropped", async () => {
      const { ApiResponseError } = await import("./api-contract/client");
      await openBoth();
      const dropped = later();
      patch.mockReset().mockReturnValueOnce(
        dropped.promise.then(() => Promise.reject(new ApiResponseError("Close it instead.", 409, "use_close"))),
      );
      await userEvent.setup().click(screen.getByRole("button", { name: "Drop" }));
      await pickSecond();
      await dropped.resolve(null);
      expect(screen.queryByText(/An accepted solution is not dropped/)).toBeNull();
      expect(screen.getByText("The item you left was not dropped: Close it instead.")).toBeInTheDocument();
    });

    /** Confirm the deletion of the open item, then leave its dialog. */
    const startDelete = async () => {
      const user = userEvent.setup();
      await user.click(screen.getByRole("button", { name: "Delete" }));
      const dialog = document.querySelector("dialog")!;
      await user.click(within(dialog).getByText("Delete"));
      act(() => dialog.close());
      await waitFor(() => expect(document.querySelector("dialog")).toBeNull());
    };

    it.each(["done", "refused"])("stays on the next item when a delete of the last one is %s", async (how) => {
      await openBoth();
      const deleted = later();
      del.mockReset().mockReturnValueOnce(deleted.promise);
      await startDelete();
      await pickSecond();
      if (how === "done") await deleted.resolve({ ok: true });
      else await deleted.reject();
      stillOnSecond();
      expect(screen.queryByText("The item you left was not deleted: offline") !== null).toBe(how === "refused");
    });

    it("sends no waiting text of an item that was deleted", async () => {
      await openBoth();
      save.mockReset().mockResolvedValue(full());
      del.mockReset().mockResolvedValue({ ok: true });
      await userEvent.setup().type(screen.getByLabelText("Draft body"), "!");
      await startDelete();
      await waitFor(() => expect(screen.queryByLabelText("Draft body")).toBeNull());
      await act(() => new Promise((r) => setTimeout(r, 1000)));
      expect(save).not.toHaveBeenCalled();
    });

    it("does not apply help for one note to the whole item after leaving and returning", async () => {
      const notes = [
        { id: "n1", type: "general", title: "Problem", body: "Graph view", hash: "ha" },
        { id: "n2", type: "context", title: "Context", body: "Text", hash: "hb" },
      ];
      both();
      draft.mockImplementation((id: string) =>
        Promise.resolve(id === OTHER ? other() : full({ body: "<!-- markers -->", notes, listHash: "lh" })),
      );
      const asked = later();
      draftHelp.mockReset().mockReturnValue(asked.promise);
      const user = userEvent.setup();
      render(<InboxView />);
      await user.click(await screen.findByText("Rework the scorer"));
      const context = await screen.findByRole("region", { name: "Note: Context" });
      await user.click(within(context).getByRole("button", { name: "Improve with agent" }));
      await user.click(screen.getByRole("button", { name: "Ask agent" }));
      await pick("Second");
      await screen.findByLabelText("Draft body");
      await pick("Rework the scorer");
      await screen.findByRole("region", { name: "Note: Context" });
      await asked.resolve({ jobId: "J1" });
      act(() => stream!.onJob(job()));
      expect(screen.queryByRole("button", { name: "Accept" })).toBeNull();
    });

    it("keeps draft help asked for one item off the next", async () => {
      both();
      draft.mockImplementation((id: string) => Promise.resolve(id === OTHER ? other() : full()));
      await openItem();
      const asked = later();
      draftHelp.mockReset().mockReturnValue(asked.promise);
      const user = userEvent.setup();
      await user.click(screen.getByRole("button", { name: "Draft help" }));
      await user.click(await screen.findByRole("button", { name: "Ask agent" }));
      await pick("Second");
      await screen.findByLabelText("Draft body");
      await asked.resolve({ jobId: "J1" });
      act(() => stream!.onJob(job()));
      expect(screen.queryByRole("button", { name: "Accept" })).toBeNull();
    });
  });

  // TS-13
  it("shows a closed solution opened by link as read-only", async () => {
    window.history.replaceState(null, "", `/inbox?item=${ID}`);
    drafts.mockResolvedValue({ drafts: [] });
    draft.mockResolvedValue(full({ closedAt }));
    render(<InboxView />);
    await waitFor(() => expect(closedNote()).toBeInTheDocument());
    expect(screen.getByLabelText("Draft body")).toBeDisabled();
    for (const name of ["Convert", "Drop", "Delete", "Draft help"]) {
      expect(screen.queryByRole("button", { name })).toBeNull();
    }
  });

  // TS-13
  it("says that a closed solution which does not parse is closed", async () => {
    window.history.replaceState(null, "", `/inbox?item=${ID}`);
    drafts.mockResolvedValue({ drafts: [] });
    draft.mockResolvedValue(full({ closedAt, raw: { text: "---\nbroken", error: "bad yaml" } }));
    render(<InboxView />);
    expect(await screen.findByText(/does not parse/)).toBeInTheDocument();
    expect(closedNote()).toBeInTheDocument();
  });

  // TS-15
  it("refreshes for the current filters after a slow save", async () => {
    drafts.mockImplementation((q: { includeCompleted?: boolean }) =>
      Promise.resolve({
        drafts: q.includeCompleted ? [summary(), summary({ id: "01Z", title: "Old", closedAt })] : [summary()],
      }),
    );
    draft.mockResolvedValue(full());
    let finish = (_: unknown) => {};
    save.mockReset().mockReturnValue(new Promise((resolve) => (finish = resolve)));
    const editor = await openItem();
    await showCompleted();
    expect(await screen.findByText("Old")).toBeInTheDocument();
    await userEvent.setup().type(editor, "!");
    await waitFor(() => expect(save).toHaveBeenCalled(), wait);
    await showCompleted();
    await waitFor(() => expect(screen.queryByText("Old")).toBeNull());
    drafts.mockClear();
    await act(async () => finish(full({ body: "## notes!", bodyHash: "h2" })));
    await waitFor(() => expect(drafts).toHaveBeenCalled());
    expect(drafts).toHaveBeenLastCalledWith({ search: undefined, includeCompleted: false });
    expect(screen.queryByText("Old")).toBeNull();
  });

  // TS-14
  describe("empty list", () => {
    const answer = (active: unknown[], all: unknown[] | Error) =>
      drafts.mockImplementation((q: { includeCompleted?: boolean }) => {
        if (!q.includeCompleted) return Promise.resolve({ drafts: active });
        return all instanceof Error ? Promise.reject(all) : Promise.resolve({ drafts: all });
      });

    it("says so when nothing is active, or nothing exists", async () => {
      answer([], []);
      render(<InboxView />);
      expect(await screen.findByText("No active items.")).toBeInTheDocument();
      await showCompleted();
      expect(await screen.findByText("No items yet.")).toBeInTheDocument();
    });

    it.each([
      [2, 'No active matches. 2 completed items match: turn on "Show completed".'],
      [1, 'No active matches. 1 completed item matches: turn on "Show completed".'],
      [0, "No matches."],
    ])("counts %i hidden matches", async (count, text) => {
      answer([], Array.from({ length: count }, (_, i) => summary({ id: `01${i}`, closedAt })));
      render(<InboxView />);
      await screen.findByText("No active items.");
      await type("x");
      expect(await screen.findByText(text)).toBeInTheDocument();
    });

    it("says less when the hidden matches cannot be counted", async () => {
      answer([], new Error("offline"));
      render(<InboxView />);
      await screen.findByText("No active items.");
      await type("x");
      await waitFor(() => expect(drafts).toHaveBeenLastCalledWith({ search: "x", includeCompleted: true }));
      expect(screen.getByText("No active matches.")).toBeInTheDocument();
    });

    it("asks for no count when rows were found or completed items are shown", async () => {
      answer([summary()], []);
      render(<InboxView />);
      await screen.findByText("Rework the scorer");
      await type("x");
      await waitFor(() => expect(drafts).toHaveBeenLastCalledWith({ search: "x", includeCompleted: false }));
      expect(drafts.mock.calls.some(([q]) => q.includeCompleted)).toBe(false);
      drafts.mockClear();
      await showCompleted();
      expect(await screen.findByText("No matches.")).toBeInTheDocument();
      expect(drafts).toHaveBeenCalledTimes(1);
    });
  });

  // TS-15
  it("ignores replies to an older search", async () => {
    const replies = new Map<string, (rows: unknown[]) => void>();
    drafts.mockImplementation(
      (q: { search?: string; includeCompleted?: boolean }) =>
        new Promise((resolve) =>
          replies.set(`${q.search ?? ""}|${q.includeCompleted}`, (rows) => resolve({ drafts: rows })),
        ),
    );
    const reply = (key: string, rows: unknown[]) => act(async () => replies.get(key)!(rows));
    render(<InboxView />);
    await waitFor(() => expect(replies.has("|false")).toBe(true));
    await type("a");
    await waitFor(() => expect(replies.has("a|false")).toBe(true));
    await reply("a|false", []);
    await waitFor(() => expect(replies.has("a|true")).toBe(true));
    await type("b");
    await waitFor(() => expect(replies.has("ab|false")).toBe(true));
    await reply("ab|false", [summary({ title: "Newest" })]);
    await reply("a|true", [summary({ id: "01Z", closedAt })]);
    await reply("|false", [summary({ id: "01Y", title: "Oldest" })]);
    expect(screen.getByText("Newest")).toBeInTheDocument();
    expect(screen.queryByText("Oldest")).toBeNull();
    expect(screen.queryByText(/completed item/)).toBeNull();
  });

  // TS-20
  describe("after a save refused as closed", () => {
    const refuse = async () => {
      const { ApiResponseError } = await import("./api-contract/client");
      save.mockRejectedValue(new ApiResponseError("This solution is closed.", 409, "solution_closed"));
    };
    const reopenElsewhere = async (now = full()) => {
      draft.mockResolvedValue(now);
      act(() => void comeBack.visibilitychange());
      await waitFor(() => expect(closedNote()).toBeNull());
    };

    it("saves the typed text once the item is reopened", async () => {
      draft.mockResolvedValue(full());
      await refuse();
      await userEvent.setup().type(await openItem(), " more");
      await waitFor(() => expect(closedNote()).toBeInTheDocument(), wait);
      save.mockReset().mockResolvedValue(full({ body: "## notes more", bodyHash: "h2" }));
      await reopenElsewhere();
      await waitFor(() => expect(save).toHaveBeenCalledWith(ID, "h1", "## notes more"));
      expect(save).toHaveBeenCalledTimes(1);
      expect(screen.getByLabelText("Draft body")).toBeEnabled();
    });

    it("asks which version to keep if the body changed meanwhile", async () => {
      const { ApiResponseError } = await import("./api-contract/client");
      draft.mockResolvedValue(full());
      await refuse();
      await userEvent.setup().type(await openItem(), " more");
      await waitFor(() => expect(closedNote()).toBeInTheDocument(), wait);
      save.mockReset().mockRejectedValue(new ApiResponseError("stale", 409, undefined));
      await reopenElsewhere(full({ body: "theirs", bodyHash: "h9" }));
      expect(await screen.findByText(/changed on disk while you were editing/)).toBeInTheDocument();
      expect(screen.getByLabelText("Draft body")).toHaveValue("## notes more");
      expect(save).toHaveBeenCalledTimes(1);
      expect(save).toHaveBeenCalledWith(ID, "h1", "## notes more");
    });

    async function acceptHelp(user: ReturnType<typeof userEvent.setup>) {
      draftHelp.mockResolvedValue({ jobId: "J1" });
      await user.click(screen.getByRole("button", { name: "Draft help" }));
      await user.click(await screen.findByRole("button", { name: "Ask agent" }));
      await waitFor(() => expect(draftHelp).toHaveBeenCalled());
      act(() => stream!.onJob(job()));
      await user.click(await screen.findByRole("button", { name: "Accept" }));
    }

    it("keeps a draft-help proposal to accept again", async () => {
      const user = userEvent.setup();
      draft.mockResolvedValue(full());
      await refuse();
      await openItem();
      await acceptHelp(user);
      await waitFor(() => expect(closedNote()).toBeInTheDocument());
      save.mockReset().mockResolvedValue(full({ body: "proposed body", bodyHash: "h2" }));
      await reopenElsewhere();
      expect(save).not.toHaveBeenCalled();
      await user.click(screen.getByRole("button", { name: "Accept" }));
      await waitFor(() => expect(save).toHaveBeenCalledWith(ID, "h1", "proposed body"));
    });

    it("keeps a merge to save again, without overwriting it", async () => {
      const user = userEvent.setup();
      draft.mockResolvedValue(full());
      await refuse();
      await user.type(await openItem(), "!");
      // Typing not yet saved turns the accepted proposal into a merge.
      await acceptHelp(user);
      const merge = await screen.findByRole("region", { name: "Resolve conflict" });
      await user.clear(within(merge).getByLabelText("Merged body"));
      await user.type(within(merge).getByLabelText("Merged body"), "both");
      await user.click(within(merge).getByRole("button", { name: "Save merged" }));
      await waitFor(() => expect(closedNote()).toBeInTheDocument());
      save.mockReset().mockResolvedValue(full({ body: "both", bodyHash: "h2" }));
      await reopenElsewhere();
      expect(save).not.toHaveBeenCalled();
      expect(within(merge).getByLabelText("Merged body")).toHaveValue("both");
      await user.click(within(merge).getByRole("button", { name: "Save merged" }));
      await waitFor(() => expect(save).toHaveBeenCalledWith(ID, "h1", "both"));
    });
  });

  // A note's own save can be the one that finds the item closed.
  it("goes read-only when draft help for one note is refused", async () => {
    const { ApiResponseError } = await import("./api-contract/client");
    const user = userEvent.setup();
    const note = (id: string, title: string) => ({ id, type: "general", title, body: title, hash: `h-${id}` });
    draft.mockResolvedValue(full({ notes: [note("n1", "Note"), note("n2", "Second")], listHash: "lh" }));
    draftHelp.mockResolvedValue({ jobId: "J1" });
    updateNote.mockRejectedValue(new ApiResponseError("This solution is closed.", 409, "solution_closed"));
    render(<InboxView />);
    await user.click(await screen.findByText("Rework the scorer"));
    const second = await screen.findByRole("region", { name: "Note: Second" });
    await user.click(within(second).getByRole("button", { name: "Improve with agent" }));
    await user.click(await screen.findByRole("button", { name: "Ask agent" }));
    await waitFor(() => expect(draftHelp).toHaveBeenCalled());
    act(() => stream!.onJob(job()));
    await user.click(await screen.findByRole("button", { name: "Accept" }));
    await waitFor(() => expect(closedNote()).toBeInTheDocument());
  });
});
