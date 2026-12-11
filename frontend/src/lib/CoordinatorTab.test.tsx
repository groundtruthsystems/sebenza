import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import CoordinatorTab from "./CoordinatorTab";
import { renderCommentMarkdown } from "./inboxMarkdown";
import { ApiRefusal, type TranscriptEntry } from "./solutionApi";
import { fakeApi } from "./solutionTestApi";
import { installSvgShims } from "./diagram/bpmn/svgShim";
import {
  HOSTILE_DOC,
  HOSTILE_NAME,
  HOSTILE_PROCESS,
  preloadViewerChunk,
  recordInnerHtml,
  SAVED_IDS,
  SAVED_PROCESS,
} from "./diagram/bpmn/testHarness";

const modelerBuilt = vi.hoisted(() => vi.fn());
vi.mock("bpmn-js/lib/Modeler", () => ({ default: modelerBuilt }));

vi.mock("./inboxMarkdown", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./inboxMarkdown")>();
  return { ...actual, renderCommentMarkdown: vi.fn(actual.renderCommentMarkdown) };
});

vi.mock("./api", () => ({
  addInboxNote: vi.fn(),
  deleteInboxNote: vi.fn(),
  reorderInboxNotes: vi.fn(),
  updateInboxNote: vi.fn(),
}));

afterEach(cleanup);

const notes = [
  { id: "n1", type: "general", title: "Brief", body: "Invoices", hash: "nh1" },
  { id: "n2", type: "constraints", title: "Constraints", body: "- EUR", hash: "nh2" },
];

function setup(api = fakeApi()) {
  const onStale = vi.fn();
  render(
    <CoordinatorTab
      draftId="01ID"
      notes={notes}
      listHash="lh"
      coordinatorNotes={{ n2: "nh2", n1: "stale-hash" }}
      onNotesChanged={vi.fn()}
      onStale={onStale}
      api={api}
      pollMs={60_000}
    />,
  );
  return { api, onStale };
}

describe("CoordinatorTab", () => {
  // TS-04 (UI half): the persisted transcript shows after a reload.
  it("shows the persisted transcript on open", async () => {
    const api = fakeApi({
      transcript: vi.fn().mockResolvedValue({
        entries: [
          { turnId: "T1", kind: "operator", text: "We need invoices." },
          { turnId: "T1", kind: "coordinator", agent: "codex", text: "Noted, **three** notes." },
        ],
        job: { running: false },
      }),
    });
    setup(api);
    expect(await screen.findByText("We need invoices.")).toBeInTheDocument();
    expect(screen.getByText("three").tagName).toBe("STRONG");
    expect(screen.getByText("Coordinator (codex)")).toBeInTheDocument();
  });

  // TS-05 (UI): the badge shows only while the coordinator's write stands.
  it("badges notes the coordinator wrote and has not been edited since", async () => {
    setup();
    const constraints = await screen.findByRole("region", { name: "Note: Constraints" });
    expect(within(constraints).getByText("coordinator")).toBeInTheDocument();
    const brief = screen.getByRole("region", { name: "Note: Brief" });
    expect(within(brief).queryByText("coordinator")).toBeNull();
  });

  it("applies a proposed note once", async () => {
    const api = fakeApi({
      transcript: vi
        .fn()
        .mockResolvedValueOnce({
          entries: [
            {
              turnId: "T1",
              kind: "coordinator",
              text: "One note.",
              noteProposals: [{ note_id: null, type: "acceptance_criteria", title: "AC", body: "1. x" }],
            },
          ],
          job: { running: false },
        })
        .mockResolvedValue({
          entries: [
            { turnId: "T1", kind: "coordinator", text: "One note.", noteProposals: [{ note_id: null, type: "acceptance_criteria", title: "AC", body: "1. x" }] },
            { turnId: "T1", kind: "applied", index: 0 },
          ],
          job: { running: false },
        }),
    });
    const { onStale } = setup(api);
    await userEvent.click(await screen.findByRole("button", { name: "Apply" }));
    expect(api.apply).toHaveBeenCalledWith("01ID", "T1", 0);
    expect(onStale).toHaveBeenCalled();
    expect(await screen.findByRole("button", { name: "Applied" })).toBeDisabled();
  });

  // TS-45 (UI): a secret-looking message warns, and sends only on confirm.
  it("warns before sending a secret-looking message", async () => {
    const say = vi
      .fn()
      .mockRejectedValueOnce(new ApiRefusal(422, "scan_warning", "the message looks like it contains AWS access key; confirm to send it anyway"))
      .mockResolvedValue({ turnId: "T9" });
    const api = fakeApi({ say });
    setup(api);
    await userEvent.type(screen.getByLabelText("Message the coordinator"), "key AKIAABCDEFGHIJKLMNOP");
    await userEvent.click(screen.getByRole("button", { name: "Send" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("AWS access key");
    expect(say).toHaveBeenLastCalledWith("01ID", "key AKIAABCDEFGHIJKLMNOP", false);
    await userEvent.click(screen.getByRole("button", { name: "Send anyway" }));
    await waitFor(() => expect(say).toHaveBeenLastCalledWith("01ID", "key AKIAABCDEFGHIJKLMNOP", true));
  });

  // TS-49 (chat): agent text cannot run script.
  it("renders agent text without executing markup", async () => {
    const api = fakeApi({
      transcript: vi.fn().mockResolvedValue({
        entries: [{ turnId: "T1", kind: "coordinator", text: '<img src=x onerror="window.__pwned=1"><script>window.__pwned=2</script>ok' }],
        job: { running: false },
      }),
    });
    setup(api);
    const msg = await screen.findByRole("listitem", { name: "coordinator message" });
    expect(msg.querySelector("script")).toBeNull();
    expect(msg.querySelector("[onerror]")).toBeNull();
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });
});

// A proposal whose `type` is `diagram` carries BPMN XML in its body: it is
// drawn by the lazy read-only viewer (UC-06), never shown as text or markdown.
// - TS-46: the proposed element ids are drawn; no palette, edit or save
//   control, and no Modeler is built.
// - TS-61: hostile labels and documentation stay inert, and no proposal body
//   reaches markdown or any innerHTML write.
describe("CoordinatorTab diagram proposals", () => {
  let html: ReturnType<typeof recordInnerHtml>;

  beforeAll(async () => {
    installSvgShims();
    await preloadViewerChunk();
  });
  beforeEach(() => {
    vi.clearAllMocks();
    html = recordInnerHtml();
  });
  afterEach(() => {
    html.stop();
    delete (window as unknown as { __pwned?: number }).__pwned;
  });

  function propose(body: string) {
    const entry: TranscriptEntry = {
      turnId: "T1",
      kind: "coordinator",
      text: "A **diagram** for you.",
      noteProposals: [{ note_id: null, type: "diagram", title: "Flow", body }],
    };
    setup(fakeApi({ transcript: vi.fn().mockResolvedValue({ entries: [entry], job: { running: false } }) }));
  }

  async function drawn() {
    const proposal = await screen.findByLabelText("Proposed note: Flow");
    const fig = await within(proposal).findByRole("figure", { name: "Diagram: Flow" });
    await waitFor(() => expect(fig.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    return { proposal, fig };
  }

  function expectNoDiagramInSinks(xml: string) {
    const fragments = ["bpmn:definitions", "Task_1", "Triage", "onerror", "<script"];
    for (const w of html.writes) for (const f of fragments) expect(w).not.toContain(f);
    for (const [source] of vi.mocked(renderCommentMarkdown).mock.calls) expect(source).not.toBe(xml);
  }

  it("draws a diagram proposal read-only (TS-46)", async () => {
    propose(SAVED_PROCESS);
    const { proposal, fig } = await drawn();
    for (const id of SAVED_IDS) expect(fig.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    expect(proposal.querySelector(".djs-palette, .djs-context-pad, pre")).toBeNull();
    expect(proposal.querySelector("[contenteditable='true']")).toBeNull();
    expect(within(proposal).queryByRole("button", { name: /save|edit/i })).toBeNull();
    expect(within(proposal).getByRole("button", { name: "Apply" })).toBeInTheDocument();
    expect(screen.queryByText(/bpmn:definitions/)).toBeNull();
    expect(modelerBuilt).not.toHaveBeenCalled();
  });

  it("keeps hostile proposal text inert and out of markdown (TS-61)", async () => {
    propose(HOSTILE_PROCESS);
    const { fig } = await drawn();
    expect(fig.querySelector('[data-element-id="Task_1"] text')?.textContent).toBe(HOSTILE_NAME);
    expect(document.querySelector("script")).toBeNull();
    expect(fig.querySelector("img, [onerror]")).toBeNull();
    expect(fig.innerHTML).not.toContain(HOSTILE_DOC);
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
    // The recorder sees the message's markdown, so silence about the body counts.
    expect(html.writes.some((w) => w.includes("<strong>diagram</strong>"))).toBe(true);
    expectNoDiagramInSinks(HOSTILE_PROCESS);
  });

  it("shows a proposal the viewer cannot import as its raw XML text", async () => {
    const broken = `<definitions>${HOSTILE_NAME}`;
    propose(broken);
    const proposal = await screen.findByLabelText("Proposed note: Flow");
    expect(await within(proposal).findByRole("alert")).toHaveTextContent(/could not be displayed/i);
    expect(within(proposal).getByLabelText("Diagram source: Flow").textContent).toBe(broken);
    expect(proposal.querySelector("img, [onerror]")).toBeNull();
    expectNoDiagramInSinks(broken);
  });

  it("still shows a text proposal as plain text", async () => {
    setup(
      fakeApi({
        transcript: vi.fn().mockResolvedValue({
          entries: [{ turnId: "T1", kind: "coordinator", text: "x", noteProposals: [{ note_id: null, type: "constraints", title: "C", body: HOSTILE_NAME }] }],
          job: { running: false },
        }),
      }),
    );
    const proposal = await screen.findByLabelText("Proposed note: C");
    expect(proposal.querySelector("pre")?.textContent).toBe(HOSTILE_NAME);
    expect(within(proposal).queryByRole("figure")).toBeNull();
    expect(proposal.querySelector("img")).toBeNull();
  });
});
