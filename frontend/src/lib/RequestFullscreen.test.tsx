// A diagram note full screen (UC-06) is drawn by the lazy read-only viewer,
// never rendered as markdown:
// - TS-46: the saved element ids are drawn; no palette, edit or save
//   control, and no Modeler is built.
// - TS-61: hostile labels and documentation stay inert text, and no diagram
//   text reaches markdown or any innerHTML write.
// - TS-44: the bpmn.io watermark is shown, unaltered, full screen too.
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import RequestFullscreen from "./RequestFullscreen";
import { fetchInboxDraft, type InboxNote } from "./api";
import { renderDraftMarkdown } from "./inboxMarkdown";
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

vi.mock("./api", async (importOriginal) => ({
  ...(await importOriginal<typeof import("./api")>()),
  fetchInboxDraft: vi.fn(),
}));

vi.mock("./inboxMarkdown", async (importOriginal) => {
  const actual = await importOriginal<typeof import("./inboxMarkdown")>();
  return { ...actual, renderDraftMarkdown: vi.fn(actual.renderDraftMarkdown) };
});

declare global {
  interface Window {
    __pwned?: number;
  }
}

const TEXT: InboxNote = { id: "n1", type: "general", title: "Problem", body: "A **bold** claim", hash: "ha" };
const diagram = (body: string): InboxNote => ({ id: "dg1", type: "diagram", title: "Flow", body, hash: "hd" });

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
  cleanup();
  html.stop();
  delete window.__pwned;
});

function open(notes: InboxNote[], doc: string | null = "dg1") {
  vi.mocked(fetchInboxDraft).mockResolvedValue({ id: "01D", title: "Request", body: "", raw: null, notes } as never);
  render(<RequestFullscreen item="01D" doc={doc} onClose={vi.fn()} />);
}

async function drawn(label = "Flow") {
  const fig = await screen.findByRole("figure", { name: `Diagram: ${label}` });
  await waitFor(() => expect(fig.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
  return fig;
}

/** No markdown render or innerHTML write ever carried the diagram's text. */
function expectNoDiagramInSinks(xml: string) {
  const fragments = ["bpmn:definitions", "Task_1", "Triage", "onerror", "<script"];
  for (const w of html.writes) for (const f of fragments) expect(w).not.toContain(f);
  for (const [source] of vi.mocked(renderDraftMarkdown).mock.calls) expect(source).not.toBe(xml);
}

describe("RequestFullscreen diagram notes (TS-46)", () => {
  it("shows a diagram note read-only, with no palette, edit or save control", async () => {
    open([TEXT, diagram(SAVED_PROCESS)]);
    const fig = await drawn();
    for (const id of SAVED_IDS) expect(fig.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    const view = screen.getByRole("region", { name: "Full-screen request" });
    expect(view.querySelector(".djs-palette, .djs-context-pad")).toBeNull();
    expect(view.querySelector("[contenteditable='true']")).toBeNull();
    expect(within(view).queryByRole("button", { name: /save|edit/i })).toBeNull();
    expect(within(view).getAllByRole("button").map((b) => b.textContent)).toEqual(["Close"]);
    expect(modelerBuilt).not.toHaveBeenCalled();
  });

  it("draws the diagram beside the markdown of a text note", async () => {
    open([TEXT, diagram(SAVED_PROCESS)], null);
    await drawn();
    const text = screen.getByRole("region", { name: "Problem" });
    await waitFor(() => expect(within(text).getByText("bold").tagName).toBe("STRONG"));
    expect(screen.getByRole("region", { name: "Flow" }).querySelector(".md-body")).toBeNull();
    // The recorder sees markdown writes, so silence about the diagram counts.
    expect(html.writes.some((w) => w.includes("<strong>bold</strong>"))).toBe(true);
    expectNoDiagramInSinks(SAVED_PROCESS);
  });
});

describe("RequestFullscreen diagram text (TS-61)", () => {
  it("renders hostile labels and documentation as inert text", async () => {
    open([TEXT, diagram(HOSTILE_PROCESS)], null);
    const fig = await drawn();
    expect(fig.querySelector('[data-element-id="Task_1"] text')?.textContent).toBe(HOSTILE_NAME);
    expect(document.querySelector("script")).toBeNull();
    expect(fig.querySelector("img, [onerror]")).toBeNull();
    expect(fig.innerHTML).not.toContain(HOSTILE_DOC);
    expect(window.__pwned).toBeUndefined();
    expectNoDiagramInSinks(HOSTILE_PROCESS);
  });

  it("shows a body the viewer cannot import as its raw XML text", async () => {
    const broken = `<definitions>${HOSTILE_NAME}`;
    open([diagram(broken)]);
    expect(await screen.findByRole("alert")).toHaveTextContent(/could not be displayed/i);
    const source = screen.getByLabelText("Diagram source: Flow");
    expect(source.textContent).toBe(broken);
    expect(document.querySelector("img, [onerror]")).toBeNull();
    expect(renderDraftMarkdown).not.toHaveBeenCalled();
    for (const w of html.writes) expect(w).not.toContain("onerror");
  });
});

describe("RequestFullscreen watermark (TS-44)", () => {
  it("keeps the bpmn.io watermark visible full screen", async () => {
    open([diagram(SAVED_PROCESS)]);
    const mark = (await drawn()).querySelector<HTMLAnchorElement>("a.bjs-powered-by");
    expect(mark).not.toBeNull();
    expect(mark!.getAttribute("href")).toMatch(/^https?:\/\/bpmn\.io$/);
    expect(mark!.getAttribute("title")).toBe("Powered by bpmn.io");
    expect(mark!.querySelector("svg path")).not.toBeNull();
    const style = mark!.getAttribute("style") ?? "";
    expect(style).not.toMatch(/display:\s*none|visibility:\s*hidden|opacity:\s*0(\.0*)?(;|$)/);
    expect(mark!.hidden).toBe(false);
    expect(mark!.closest("[hidden], [aria-hidden='true']")).toBeNull();
  });
});

// TS-13 (inbox_completed_filter_20261225)
describe("RequestFullscreen of a closed solution", () => {
  const show = async (extra: object, doc: string | null = null) => {
    const request = { id: "01D", title: "Request", body: "Brief text", raw: null, notes: [], ...extra };
    vi.mocked(fetchInboxDraft).mockResolvedValue(request as never);
    render(<RequestFullscreen item="01D" doc={doc} onClose={vi.fn()} />);
    await screen.findByRole("heading", { name: "Brief" });
    return screen.queryByRole("note", { name: "Closed solution" });
  };
  const closedAt = "2026-12-20T10:00:00Z";

  it.each([
    ["the request", {}, null],
    ["one document", {}, "brief"],
    ["an item that does not parse", { raw: { text: "broken", error: "bad yaml" } }, null],
  ])("says so for %s", async (_, extra, doc) => {
    expect(await show({ ...extra, closedAt }, doc)).toHaveTextContent(/closed as complete/i);
  });

  it("says nothing while it is open", async () => {
    expect(await show({})).toBeNull();
  });

  // TS-12
  const comeBack = {
    visibilitychange: () => document.dispatchEvent(new Event("visibilitychange")),
    pageshow: () => window.dispatchEvent(Object.assign(new Event("pageshow"), { persisted: true })),
  };
  const request = (extra: object) =>
    ({ id: "01D", title: "Request", body: "Brief text", raw: null, notes: [], ...extra }) as never;
  const note = () => screen.queryByRole("note", { name: "Closed solution" });

  it.each(["visibilitychange", "pageshow"] as const)("follows a close and a reopen elsewhere on %s", async (event) => {
    await show({});
    vi.mocked(fetchInboxDraft).mockResolvedValue(request({ closedAt }));
    act(() => void comeBack[event]());
    await waitFor(() => expect(note()).toBeInTheDocument());
    vi.mocked(fetchInboxDraft).mockResolvedValue(request({}));
    act(() => void comeBack[event]());
    await waitFor(() => expect(note()).toBeNull());
  });

  it("keeps what it shows when a refresh fails or comes back late", async () => {
    await show({});
    const replies: ((d: never) => void)[] = [];
    vi.mocked(fetchInboxDraft).mockImplementation(() => new Promise((resolve) => replies.push(resolve as never)));
    act(() => void comeBack.visibilitychange());
    act(() => void comeBack.visibilitychange());
    await act(async () => replies[1](request({ closedAt })));
    await act(async () => replies[0](request({})));
    expect(note()).toBeInTheDocument();
    vi.mocked(fetchInboxDraft).mockRejectedValue(new Error("offline"));
    await act(async () => void comeBack.visibilitychange());
    expect(note()).toBeInTheDocument();
  });
});
