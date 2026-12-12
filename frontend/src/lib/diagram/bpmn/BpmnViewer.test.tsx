// The read-only BPMN viewer (UC-06) against the real bpmn-js: it shows the
// saved diagram, never an editor (TS-46), keeps the bpmn.io watermark
// (TS-44), renders hostile labels as inert text (TS-61), and reports a body
// it cannot render instead of crashing the view.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import BpmnViewer from "./BpmnViewer";
import { installSvgShims } from "./svgShim";
import {
  HOSTILE_DOC,
  HOSTILE_NAME,
  HOSTILE_PROCESS,
  mouse,
  ONE_START,
  SAVED_IDS,
  SAVED_PROCESS,
} from "./testHarness";

const modelerBuilt = vi.hoisted(() => vi.fn());
vi.mock("bpmn-js/lib/Modeler", () => ({ default: modelerBuilt }));

declare global {
  interface Window {
    __pwned?: number;
  }
}

beforeAll(() => installSvgShims());
afterEach(() => {
  cleanup();
  delete window.__pwned;
});

const figure = (label = "Flow") => screen.getByRole("figure", { name: `Diagram: ${label}` });

async function shown(xml: string, label = "Flow", expandable = false) {
  const view = render(<BpmnViewer xml={xml} label={label} expandable={expandable} />);
  await waitFor(() =>
    expect(figure(label).querySelector('[data-element-id="Start_1"], [data-element-id="S1"]')).not.toBeNull(),
  );
  return view;
}

describe("BpmnViewer", () => {
  // TS-46: the saved element ids are drawn, and nothing offers to edit them.
  it("shows the saved elements read-only", async () => {
    await shown(SAVED_PROCESS);
    const fig = figure();
    for (const id of SAVED_IDS) {
      expect(fig.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    }
    expect(fig.querySelector(".djs-palette")).toBeNull();
    const task = fig.querySelector('[data-element-id="Task_1"]');
    if (!task) throw new Error("no task");
    mouse("mousedown", task, 240, 118);
    mouse("mouseup", task, 240, 118);
    mouse("click", task, 240, 118);
    mouse("dblclick", task, 240, 118);
    expect(fig.querySelector(".djs-context-pad")).toBeNull();
    expect(fig.querySelector(".djs-direct-editing-parent[contenteditable]")).toBeNull();
    expect(fig.querySelector("[contenteditable='true']")).toBeNull();
    expect(screen.queryByRole("button", { name: /save|edit/i })).toBeNull();
    expect(modelerBuilt).not.toHaveBeenCalled();
  });

  // TS-44: bpmn-js's own watermark is rendered inside the viewer, unaltered.
  it("shows the bpmn.io watermark, unaltered", async () => {
    await shown(SAVED_PROCESS);
    const mark = figure().querySelector<HTMLAnchorElement>("a.bjs-powered-by");
    expect(mark).not.toBeNull();
    expect(mark!.getAttribute("href")).toMatch(/^https?:\/\/bpmn\.io$/);
    expect(mark!.getAttribute("title")).toBe("Powered by bpmn.io");
    expect(mark!.querySelector("svg path")).not.toBeNull();
    const style = mark!.getAttribute("style") ?? "";
    expect(style).not.toMatch(/display:\s*none|visibility:\s*hidden|opacity:\s*0(\.0*)?(;|$)/);
    expect(style).toMatch(/position:\s*absolute/);
    expect(mark!.hidden).toBe(false);
  });

  // TS-61: markup in labels and documentation stays text.
  it("renders hostile labels and documentation as inert text", async () => {
    await shown(HOSTILE_PROCESS);
    const fig = figure();
    const label = fig.querySelector('[data-element-id="Task_1"] text');
    expect(label?.textContent).toBe(HOSTILE_NAME);
    expect(document.querySelector("script")).toBeNull();
    expect(fig.querySelector("img")).toBeNull();
    expect(fig.querySelector("[onerror]")).toBeNull();
    expect(fig.innerHTML).not.toContain(HOSTILE_DOC);
    expect(window.__pwned).toBeUndefined();
  });

  it("says when a body cannot be rendered, and draws nothing", async () => {
    render(<BpmnViewer xml="<definitions" label="Broken" />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(/could not be displayed/i);
    expect(figure("Broken").querySelector("[data-element-id]")).toBeNull();
  });

  // TS-61: a body bpmn-js cannot import is shown as its raw XML, as text.
  it("shows a body it cannot render as raw XML text, never as markup", async () => {
    const broken = `<definitions>${HOSTILE_NAME}${HOSTILE_DOC}`;
    render(<BpmnViewer xml={broken} label="Broken" />);
    await screen.findByRole("alert");
    const source = screen.getByLabelText("Diagram source: Broken");
    expect(source.tagName).toBe("PRE");
    expect(source.textContent).toBe(broken);
    expect(source.children).toHaveLength(0);
    expect(document.querySelector("script, img, [onerror]")).toBeNull();
    expect(window.__pwned).toBeUndefined();
  });

  it("re-renders when the saved body changes", async () => {
    const view = await shown(ONE_START);
    view.rerender(<BpmnViewer xml={SAVED_PROCESS} label="Flow" />);
    await waitFor(() => expect(figure().querySelector('[data-element-id="Task_1"]')).not.toBeNull());
    expect(figure().querySelector('[data-element-id="S1"]')).toBeNull();
  });

  it("tears the viewer down on unmount", async () => {
    const view = await shown(SAVED_PROCESS);
    const fig = figure();
    view.unmount();
    expect(fig.querySelector(".bjs-container")).toBeNull();
  });
});

describe("BpmnViewer full screen", () => {
  it("offers no full-screen control unless asked to", async () => {
    await shown(SAVED_PROCESS);
    expect(within(figure()).queryByRole("button")).toBeNull();
  });

  it("shows the canvas full screen, and Esc or the button returns it", async () => {
    await shown(SAVED_PROCESS, "Flow", true);
    const fig = figure();
    await userEvent.click(within(fig).getByRole("button", { name: "Full screen" }));
    expect(fig).toHaveAttribute("data-fullscreen", "true");
    expect(fig.className).toMatch(/\bfixed\b/);
    for (const id of SAVED_IDS) expect(fig.querySelector(`[data-element-id="${id}"]`)).not.toBeNull();
    expect(fig.querySelector(".djs-palette")).toBeNull();
    await userEvent.keyboard("{Escape}");
    expect(fig).toHaveAttribute("data-fullscreen", "false");
    await userEvent.click(within(fig).getByRole("button", { name: "Full screen" }));
    await userEvent.click(within(fig).getByRole("button", { name: "Exit full screen" }));
    expect(fig).toHaveAttribute("data-fullscreen", "false");
  });
});
