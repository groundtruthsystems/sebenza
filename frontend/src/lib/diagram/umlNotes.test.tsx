// UML notes in the dashboard: picked, drawn, saved, refused and shown.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { InboxNote } from "../api";
import CoordinatorTab from "../CoordinatorTab";
import MarkdownEditor from "../MarkdownEditor";
import NotesPanel from "../NotesPanel";
import RequestFullscreen from "../RequestFullscreen";
import DeletedNotes from "./bpmn/DeletedNotes";
import { installSvgShims } from "./bpmn/svgShim";
import { fakeDaemon, resetFakeDaemon, type Answer, type Call } from "./bpmn/testHarness";

beforeAll(() => installSvgShims());
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetFakeDaemon();
});

const ACTIVITY = [
  "flowchart TB",
  "  %% sebenza:kind activity",
  "  %% sebenza:format 1",
  '  subgraph l1 ["«swimlane» Sangoma"]',
  '    a1("«action» Throw the bones")',
  "  end",
  '  d1{"Serious?"}',
  "  a1 --> d1",
  '  %% sebenza:layout {"l1":[0,0,240,400],"a1":[40,60],"d1":[300,100]}',
  '  %% sebenza:element a1 {"properties":["site: Demo"]}',
].join("\n");

const TEXT: InboxNote = { id: "n1", type: "general", title: "Problem", body: "words", hash: "h1" };
const uml = (body = ACTIVITY): InboxNote => ({ id: "u1", type: "uml", title: "Visit", body, hash: "hu" });

function panel(notes: InboxNote[] = [TEXT, uml()]) {
  const onchange = vi.fn();
  render(<NotesPanel draftId="01D" notes={notes} listHash="lh" onchange={onchange} onstale={vi.fn()} />);
  return { onchange, user: userEvent.setup() };
}
const stored = (call: Call): Answer => ({
  status: call.method === "POST" ? 201 : 200,
  body: { notes: [TEXT, { ...uml(String(call.body?.body)), title: String(call.body?.title), hash: "h2" }], listHash: "lh2" },
});
const writes = (calls: Call[]) => calls.filter((c) => c.method !== "GET");
const editor = () => screen.findByRole("dialog", { name: "Diagram editor" }, { timeout: 5000 });
const figure = () => screen.findByRole("figure", { name: /^Diagram: Visit/ }, { timeout: 5000 });

async function pick(user: ReturnType<typeof userEvent.setup>, kind: RegExp) {
  await user.click(screen.getByRole("button", { name: "New diagram" }));
  await user.click(within(await editor()).getByRole("button", { name: kind }));
}

describe("a new diagram", () => {
  it("TS-01 saves a drawn activity diagram as a uml note", async () => {
    const calls = fakeDaemon(stored);
    const { onchange, user } = panel();
    await pick(user, /^UML activity/);
    for (const s of ["Swimlane", "Action", "Decision"]) await user.click(screen.getByRole("button", { name: `+ ${s}` }));
    const title = screen.getByLabelText("Diagram title");
    await user.clear(title);
    await user.type(title, "Visit");
    await user.click(screen.getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    const [call] = writes(calls);
    expect(call).toMatchObject({ method: "POST", url: "/api/inbox/01D/notes", body: { type: "uml", title: "Visit", expectedListHash: "lh" } });
    expect(String(call.body?.body)).toMatch(/%% sebenza:kind activity[\s\S]*«swimlane» Lane[\s\S]*«action» Action/);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it.each([
    [/^UML deployment/, "+ Artifact", "sebenza:kind deployment"],
    [/^Class diagram/, "+ Class", "classDiagram"],
    [/^Flowchart/, "+ Process", "flowchart"],
    [/^State machine/, "+ State", "stateDiagram-v2"],
    [/^Entity relationship/, "+ Entity", "erDiagram"],
    [/^Use case/, "+ Actor", "sebenza:kind usecase"],
    [/^Sequence diagram/, "+ Actor", "sequenceDiagram"],
  ])("TS-09 draws %s on the canvas and saves it as uml", async (kind, tool, text) => {
    const calls = fakeDaemon(stored);
    const { onchange, user } = panel();
    await pick(user, kind);
    await user.click(screen.getByRole("button", { name: tool }));
    await user.click(screen.getByRole("button", { name: "Save diagram" }));
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    expect(writes(calls)[0].body?.type).toBe("uml");
    expect(String(writes(calls)[0].body?.body)).toContain(text);
  });

  it("TS-09 opens the BPMN editor for BPMN", async () => {
    fakeDaemon(stored);
    const { user } = panel();
    await pick(user, /^BPMN/);
    const bpmn = await screen.findByRole("region", { name: /^Diagram editor/ }, { timeout: 8000 });
    await waitFor(() => expect(bpmn.querySelector(".djs-palette")).not.toBeNull(), { timeout: 5000 });
    expect(screen.queryByRole("dialog")).toBeNull();
  }, 15000);

  it("closes without saving from the picker", async () => {
    const calls = fakeDaemon(stored);
    const { user } = panel();
    await user.click(screen.getByRole("button", { name: "New diagram" }));
    await user.click(within(await editor()).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(writes(calls)).toHaveLength(0);
  });
});

async function edit(user: ReturnType<typeof userEvent.setup>) {
  await user.click(within(screen.getByRole("region", { name: "Note: Visit" })).getByRole("button", { name: "Edit" }));
  return editor();
}
const addAction = (user: ReturnType<typeof userEvent.setup>) => user.click(screen.getByRole("button", { name: "+ Action" }));
const save = (user: ReturnType<typeof userEvent.setup>) => user.click(screen.getByRole("button", { name: "Save diagram" }));
const drawn = (el: HTMLElement) => el.querySelectorAll(".react-flow__node").length;

describe("editing a saved diagram", () => {
  it("TS-08 reopens every element on the canvas and replaces the same note", async () => {
    const calls = fakeDaemon(stored);
    const { onchange, user } = panel();
    const box = await edit(user);
    expect(drawn(box)).toBe(3);
    await addAction(user);
    await save(user);
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    expect(writes(calls)[0]).toMatchObject({ method: "PUT", url: "/api/inbox/01D/notes/u1", body: { title: "Visit", expectedHash: "hu" } });
    expect(String(writes(calls)[0].body?.body)).toContain('%% sebenza:element a1 {"properties":["site: Demo"]}');
  });

  it("TS-13 keeps the canvas on a conflict, and overwrites only when told to", async () => {
    let first = true;
    const calls = fakeDaemon((call) => {
      if (call.method === "GET") return { status: 200, body: {} };
      if (!first) return stored(call);
      first = false;
      return { status: 409, body: { current: { ...uml("flowchart TB\n  x"), hash: "theirs" }, listHash: "lh9" } };
    });
    const { onchange, user } = panel();
    const box = await edit(user);
    await addAction(user);
    await save(user);
    expect(await within(box).findByRole("alert")).toHaveTextContent("changed since you opened it");
    expect(drawn(box)).toBe(4);
    expect(onchange).not.toHaveBeenCalled();
    await user.click(within(box).getByRole("button", { name: "Keep mine" }));
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    expect(writes(calls)[1].body?.expectedHash).toBe("theirs");
  });

  it("TS-13 loads theirs in place of the canvas", async () => {
    fakeDaemon(() => ({ status: 409, body: { current: { ...uml(ACTIVITY.replace("Sangoma", "Clinic")), title: "Theirs", hash: "t" }, listHash: "lh9" } }));
    const { user } = panel();
    const box = await edit(user);
    await addAction(user);
    await save(user);
    await user.click(await within(box).findByRole("button", { name: "Load theirs" }));
    expect(await within(await editor()).findByText("Clinic")).toBeInTheDocument();
    expect(drawn(await editor())).toBe(3);
    expect(screen.getByLabelText("Diagram title")).toHaveValue("Theirs");
  });

  it("TS-13 says so when the daemon cannot be reached", async () => {
    fakeDaemon(stored);
    const { user } = panel();
    const box = await edit(user);
    await addAction(user);
    vi.stubGlobal("fetch", vi.fn(async () => Promise.reject(new TypeError("Failed to fetch"))));
    await save(user);
    expect(await within(box).findByRole("alert")).toHaveTextContent("Failed to fetch");
    expect(drawn(box)).toBe(4);
  });

  it("TS-14 stores sensitive content only once the operator confirms", async () => {
    const calls = fakeDaemon((call) =>
      call.body?.confirmSensitive ? stored(call) : { status: 422, body: { error: "phi", code: "sensitive_content", category: "likely_phi", location: "body line 5" } },
    );
    const { onchange, user } = panel();
    const box = await edit(user);
    await addAction(user);
    await save(user);
    const ask = await within(box).findByRole("alertdialog");
    expect(ask).toHaveTextContent("likely_phi");
    expect(drawn(box)).toBe(4);
    await user.click(within(ask).getByRole("button", { name: "Save anyway" }));
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    expect(writes(calls).map((c) => c.body?.confirmSensitive)).toEqual([undefined, true]);
  });

  it.each([
    ["TS-15", 413, "too_large", "128 KiB"],
    ["TS-68", 422, "item_budget_exceeded", "context budget"],
  ])("%s explains a refused save and keeps the canvas", async (_ts, status, code, text) => {
    fakeDaemon(() => ({ status, body: { error: "refused", code } }));
    const { user } = panel();
    const box = await edit(user);
    await addAction(user);
    await save(user);
    expect(await within(box).findByRole("alert")).toHaveTextContent(text);
    expect(drawn(box)).toBe(4);
  });

  it("TS-23 opens text the canvas cannot keep as source, unchanged", async () => {
    const odd = `${ACTIVITY}\n  %% a reminder someone typed\n`;
    const calls = fakeDaemon(stored);
    const { onchange, user } = panel([TEXT, uml(odd)]);
    await edit(user);
    expect(screen.getByLabelText("Mermaid source")).toHaveValue(odd);
    await user.type(screen.getByLabelText("Diagram title"), "!");
    await save(user);
    await waitFor(() => expect(onchange).toHaveBeenCalled());
    expect(writes(calls)[0].body?.body).toBe(odd);
  });
});

/** Drawn, and nothing on it can be changed. */
async function expectReadOnlyDrawing() {
  const fig = await figure();
  await waitFor(() => expect(drawn(fig)).toBe(3));
  expect(fig).toHaveTextContent("Sangoma");
  expect(fig.querySelector(".react-flow__node.draggable")).toBeNull();
  expect(fig.querySelector(".react-flow__handle.connectable")).toBeNull();
  expect(within(fig).queryByRole("button", { name: /^\+ |Delete|Auto-layout/ })).toBeNull();
  expect(document.body).not.toHaveTextContent("sebenza:layout");
}

describe("TS-16 a saved diagram is drawn read-only", () => {
  it("in the notes panel", async () => {
    fakeDaemon(() => ({ status: 200, body: {} }));
    panel();
    await expectReadOnlyDrawing();
  });

  it("in a full-screen request", async () => {
    fakeDaemon(() => ({ status: 200, body: { id: "01D", title: "T", body: "", raw: null, notes: [TEXT, uml()], listHash: "lh", bodyHash: "b" } }));
    render(<RequestFullscreen item="01D" doc={null} onClose={vi.fn()} />);
    await expectReadOnlyDrawing();
  });

  it("in a coordinator's proposal", async () => {
    const entry = { kind: "coordinator", turnId: "t", text: "ok", noteProposals: [{ type: "uml", title: "Visit", body: ACTIVITY }] };
    const api = { transcript: vi.fn(async () => ({ entries: [entry], job: null })) };
    render(
      <CoordinatorTab draftId="01D" notes={[TEXT]} listHash="lh" coordinatorNotes={{}} onNotesChanged={vi.fn()} onStale={vi.fn()} api={api as never} />,
    );
    await expectReadOnlyDrawing();
  });

  it("in the versions of a note, live or deleted", async () => {
    const version = { version: 1, generation: 2, note_hash: "s", sha256: "s", at: "2026-12-11T10:00:00Z", author: "operator", caller: "dashboard", bytes: 9, kind: "deleted", duplicate: false, withheld: false };
    fakeDaemon((call) => {
      if (call.url.endsWith("/deleted-notes")) return { status: 200, body: [{ note_id: "u1", generation: 2, title: "Visit", deleted_at: "2026-12-10T09:00:00Z" }] };
      if (/versions\/1/.test(call.url)) return { status: 200, body: { ...version, note_id: "u1", note_type: "uml", title: "Visit", body: ACTIVITY } };
      return { status: 200, body: [version] };
    });
    const user = userEvent.setup();
    render(<DeletedNotes draftId="01D" onclose={vi.fn()} />);
    await user.click(await screen.findByRole("button", { name: "Versions of Visit" }));
    await user.click(await screen.findByRole("button", { name: "Open version 1" }));
    await expectReadOnlyDrawing();
  });
});

describe("TS-17 what the canvas cannot draw", () => {
  it.each([
    ["a sequence diagram", "sequenceDiagram\n  Alice->>Bob: Hi"],
    ["text beyond the canvas", "flowchart LR\n  A --> B\n  classDef hot fill:#f96"],
    ["hostile text", 'flowchart LR\n  A["<img src=x onerror=window.__pwned=1>"]\n  click A "javascript:window.__pwned=1"\n```\n<script>window.__pwned=1</script>'],
  ])("shows %s without a canvas", async (_name, body) => {
    fakeDaemon(() => ({ status: 200, body: {} }));
    panel([TEXT, uml(body)]);
    const fig = await figure();
    await waitFor(() => expect(fig.querySelector(".inbox-preview")?.innerHTML).toBeTruthy());
    expect(fig.querySelector(".react-flow")).toBeNull();
    expect(fig.querySelector("script, [onerror], a[href^='javascript']")).toBeNull();
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
  });
});

describe("TS-70 a diagram inside a Markdown note", () => {
  it("offers deployment but not activity or BPMN, and saves its fence as before", async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<MarkdownEditor value="" onChange={onChange} ariaLabel="Body" />);
    await user.click(screen.getByRole("button", { name: "Insert or edit a diagram" }));
    const box = await editor();
    expect(within(box).queryByRole("button", { name: /activity|BPMN/i })).toBeNull();
    expect(within(box).getByRole("button", { name: /^UML deployment/ })).toBeInTheDocument();
    expect(within(box).getAllByRole("button", { name: /diagram|chart|machine|relationship|case|source/i })).toHaveLength(7);
    await user.click(within(box).getByRole("button", { name: /^Flowchart/ }));
    expect(screen.queryByLabelText("Diagram title")).toBeNull();
    expect(screen.queryByRole("button", { name: /library/i })).toBeNull();
    await user.click(screen.getByRole("button", { name: "+ Process" }));
    await user.click(screen.getByRole("button", { name: "Insert diagram" }));
    expect(onChange.mock.calls[0][0]).toMatch(/^```mermaid\nflowchart TB\n  n1\["Step"\]/);
  });
});
