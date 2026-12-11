// A note's versions (UC-03, TS-53): the list shows each committed version's
// metadata; one version opens read-only with the operator token, and
// without an operator session the panel says why it cannot.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import NoteVersions from "./NoteVersions";
import { installSvgShims } from "./svgShim";
import {
  type Answer,
  type Call,
  fakeDaemon,
  preloadViewerChunk,
  resetFakeDaemon,
  SAVED_IDS,
  SAVED_PROCESS,
} from "./testHarness";
import { OPERATOR_REQUIRED_MESSAGE } from "../../operator";

const modelerBuilt = vi.hoisted(() => vi.fn());
vi.mock("bpmn-js/lib/Modeler", () => ({ default: modelerBuilt }));

beforeAll(async () => {
  installSvgShims();
  await preloadViewerChunk();
});
afterEach(() => {
  cleanup();
  resetFakeDaemon();
});

const row = (version: number, over: Record<string, unknown> = {}) => ({
  version,
  generation: 0,
  note_hash: `sha1-${version}`,
  sha256: `sha256-${version}`,
  at: `2026-12-1${version}T10:00:00Z`,
  author: "operator",
  caller: "dashboard",
  bytes: 800 + version,
  kind: "replaced",
  duplicate: false,
  withheld: false,
  ...over,
});

const DIAGRAM = { id: "dg1", type: "diagram", title: "Flow" };
const TEXT = { id: "n1", type: "general", title: "Problem" };

function serve(rows: unknown[], bodies: Record<number, Answer> = {}) {
  return (call: Call): Answer => {
    const m = call.url.match(/\/versions\/(\d+)/);
    if (m) return bodies[Number(m[1])] ?? { status: 404, body: { error: "unknown version" } };
    return { status: 200, body: rows };
  };
}

const body = (version: number, text: string | null, over: Record<string, unknown> = {}): Answer => ({
  status: 200,
  body: { ...row(version, over), note_id: "dg1", note_type: "diagram", title: "Flow", body: text },
});

function show(note = DIAGRAM, generation?: number) {
  const onclose = vi.fn();
  render(<NoteVersions draftId="01D" note={note} generation={generation} onclose={onclose} />);
  return { onclose, panel: () => screen.getByRole("region", { name: `Versions: ${note.title}` }) };
}

describe("NoteVersions (TS-53)", () => {
  it("lists each version's metadata", async () => {
    const calls = fakeDaemon(serve([row(1), row(2, { kind: "deleted", caller: null, author: "system_agent" })]));
    const { panel } = show();
    const rows = await within(await screen.findByRole("table")).findAllByRole("row");
    expect(rows).toHaveLength(3);
    expect(rows[1]).toHaveTextContent("1");
    expect(rows[1]).toHaveTextContent("replaced");
    expect(rows[1]).toHaveTextContent("801");
    expect(rows[1]).toHaveTextContent("dashboard");
    expect(rows[2]).toHaveTextContent("deleted");
    expect(rows[2]).toHaveTextContent("system_agent");
    expect(panel()).toBeInTheDocument();
    expect(calls.map((c) => [c.method, c.url])).toEqual([["GET", "/api/inbox/01D/notes/dg1/versions"]]);
  });

  it("asks for one ended generation of a deleted note", async () => {
    const calls = fakeDaemon(serve([row(1, { generation: 2 })]));
    show(DIAGRAM, 2);
    await screen.findByRole("table");
    expect(calls[0].url).toBe("/api/inbox/01D/notes/dg1/versions?generation=2");
  });

  it("says when a note has no earlier versions", async () => {
    fakeDaemon(serve([]));
    show();
    expect(await screen.findByText(/no earlier versions/i)).toBeInTheDocument();
  });

  it("opens a diagram version read-only with the operator token", async () => {
    const calls = fakeDaemon(serve([row(1)], { 1: body(1, SAVED_PROCESS) }));
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Open version 1" }));
    const fig = await screen.findByRole("figure", { name: "Diagram: Flow (version 1)" });
    await waitFor(() => expect(fig.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    for (const id of SAVED_IDS) expect(fig.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    expect(fig.querySelector(".djs-palette")).toBeNull();
    expect(screen.queryByRole("button", { name: /save/i })).toBeNull();
    expect(modelerBuilt).not.toHaveBeenCalled();
    const fetchBody = calls.find((c) => c.url.endsWith("/versions/1"));
    expect(fetchBody?.headers.authorization).toBe("Bearer op-token");
  });

  it("opens a text version as plain text, never as markup", async () => {
    const text = "<img src=x onerror=\"window.__pwned=1\"> old body";
    const answer: Answer = {
      status: 200,
      body: { ...row(1), note_id: "n1", note_type: "general", title: "Problem", body: text },
    };
    fakeDaemon(serve([row(1)], { 1: answer }));
    show(TEXT);
    await userEvent.click(await screen.findByRole("button", { name: "Open version 1" }));
    const shown = await screen.findByLabelText("Problem (version 1)");
    expect(shown).toHaveTextContent(text);
    expect(shown.querySelector("img")).toBeNull();
  });

  it("explains that opening a version needs the operator, without asking the daemon", async () => {
    const calls = fakeDaemon(serve([row(1)], { 1: body(1, SAVED_PROCESS) }), { operator: false });
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Open version 1" }));
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
    expect(calls.some((c) => c.url.endsWith("/versions/1"))).toBe(false);
    expect(screen.queryByRole("figure")).toBeNull();
  });

  it("explains a 403 operator_required from the daemon", async () => {
    fakeDaemon(
      serve([row(1)], { 1: { status: 403, body: { error: OPERATOR_REQUIRED_MESSAGE, code: "operator_required" } } }),
    );
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Open version 1" }));
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
  });

  it("says a withheld version kept only its hashes", async () => {
    fakeDaemon(serve([row(1, { withheld: true })], { 1: body(1, null, { withheld: true }) }));
    show();
    const table = await screen.findByRole("table");
    expect(within(table).getByText(/withheld/i)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Open version 1" }));
    expect(await screen.findByText(/sensitive-content scan/i)).toBeInTheDocument();
    expect(screen.queryByRole("figure")).toBeNull();
  });

  it("closes", async () => {
    fakeDaemon(serve([]));
    const { onclose, panel } = show();
    await screen.findByText(/no earlier versions/i);
    await userEvent.click(within(panel()).getByRole("button", { name: "Close versions" }));
    expect(onclose).toHaveBeenCalled();
  });
});
