// The viewer reaches item views as a lazy chunk (TS-47): it loads on
// demand, and a chunk that fails to load is a visible error in place of
// the diagram, not a broken view.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import LazyBpmnViewer, { lazyViewer } from "./LazyBpmnViewer";
import { installSvgShims } from "./svgShim";
import { SAVED_PROCESS } from "./testHarness";

beforeAll(() => installSvgShims());
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("LazyBpmnViewer", () => {
  it("loads the real viewer on demand and shows the diagram", async () => {
    render(<LazyBpmnViewer xml={SAVED_PROCESS} label="Flow" />);
    const fig = await screen.findByRole("figure", { name: "Diagram: Flow" });
    await vi.waitFor(() => expect(fig.querySelector('[data-element-id="Task_1"]')).not.toBeNull());
  });

  it("shows a loading state until the chunk arrives", async () => {
    let arrive: (m: { default: () => React.JSX.Element }) => void = () => {};
    const Viewer = lazyViewer(() => new Promise((resolve) => (arrive = resolve)));
    render(<Viewer xml={SAVED_PROCESS} label="Flow" />);
    expect(screen.getByRole("status")).toHaveTextContent(/loading diagram/i);
    arrive({ default: () => <p>drawn</p> });
    expect(await screen.findByText("drawn")).toBeInTheDocument();
  });

  // TS-47: `import()` forced to fail.
  it("shows a visible error when the chunk fails to load, and keeps the view", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const Viewer = lazyViewer(() =>
      Promise.reject(new TypeError("Failed to fetch dynamically imported module: /assets/BpmnViewer.js")),
    );
    render(
      <section aria-label="Item">
        <h2>Process</h2>
        <Viewer xml={SAVED_PROCESS} label="Flow" />
      </section>,
    );
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent(/diagram viewer failed to load/i);
    expect(alert).toHaveTextContent(/reload/i);
    expect(screen.getByRole("heading", { name: "Process" })).toBeInTheDocument();
  });

  // TS-47 on the shipped component: its own `import("./BpmnViewer")` fails.
  it("shows the error when the shipped viewer's chunk fails", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    vi.resetModules();
    vi.doMock("./BpmnViewer", () => {
      throw new Error("chunk load failed");
    });
    try {
      const { default: Shipped } = await import("./LazyBpmnViewer");
      render(<Shipped xml={SAVED_PROCESS} label="Flow" />);
      expect(await screen.findByRole("alert")).toHaveTextContent(/diagram viewer failed to load/i);
    } finally {
      vi.doUnmock("./BpmnViewer");
    }
  });
});
