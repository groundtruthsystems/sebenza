import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ReactFlowProvider } from "@xyflow/react";
import GraphCanvas from "./GraphCanvas";
import { emptyGraph, KIND_SPECS, type GraphDoc, type GraphKind } from "./model";

function open(kind: GraphKind, start: GraphDoc = emptyGraph(kind)) {
  const latest = { doc: start };
  function Host() {
    const [doc, setDoc] = useState(start);
    latest.doc = doc;
    return <GraphCanvas doc={doc} onChange={setDoc} />;
  }
  render(
    <ReactFlowProvider>
      <Host />
    </ReactFlowProvider>,
  );
  return { user: userEvent.setup(), latest };
}

describe("UML on the canvas", () => {
  it.each(["activity", "deployment"] as const)("offers and draws every %s element", async (kind) => {
    const { user, latest } = open(kind);
    for (const s of KIND_SPECS[kind].shapes) await user.click(screen.getByRole("button", { name: `+ ${s.label}` }));
    expect(new Set(latest.doc.nodes.map((n) => n.shape))).toEqual(new Set(KIND_SPECS[kind].shapes.map((s) => s.value)));
    expect(document.querySelectorAll(".react-flow__node")).toHaveLength(KIND_SPECS[kind].shapes.length);
  });

  // Both handles of a side sit on the same spot and a drag starts on the
  // upper (later) one. From a target handle, React Flow swaps the two ends.
  it("puts the source handle above the target handle on every side", async () => {
    const { user } = open("activity");
    await user.click(screen.getByRole("button", { name: "+ Action" }));
    const node = document.querySelector(".react-flow__node")!;
    for (const side of ["top", "right", "bottom", "left"]) {
      const stack = [...node.querySelectorAll(`.react-flow__handle-${side}`)];
      expect(stack).toHaveLength(2);
      expect(stack[1]).toHaveClass("source");
    }
  });

  it("adds an element to the selected lane, and the next lane beside it", async () => {
    const { user, latest } = open("activity");
    await user.click(screen.getByRole("button", { name: "+ Swimlane" }));
    await user.click(screen.getByRole("button", { name: "+ Swimlane" }));
    const [a, b] = latest.doc.nodes;
    expect(b.parent).toBeUndefined();
    expect(b.pos!.x).toBe(a.pos!.x + a.size!.w);
    await user.click(screen.getByRole("button", { name: "+ Action" }));
    expect(latest.doc.nodes[2].parent).toBe(b.id);
    await user.selectOptions(screen.getByLabelText("Inside"), a.id);
    expect(latest.doc.nodes[2].parent).toBe(a.id);
  });

  it("offers a lane no container to go in", async () => {
    const { user } = open("activity");
    await user.click(screen.getByRole("button", { name: "+ Swimlane" }));
    await user.click(screen.getByRole("button", { name: "+ Swimlane" }));
    expect(screen.queryByLabelText("Inside")).toBeNull();
  });

  it("edits stereotype and properties, and refuses what cannot be kept", async () => {
    const { user, latest } = open("deployment");
    await user.click(screen.getByRole("button", { name: "+ Artifact" }));
    await user.type(screen.getByLabelText("Stereotype"), "jar,");
    expect(latest.doc.nodes[0].stereotype).toBe("jar");
    expect(screen.getByRole("alert")).toHaveTextContent("cannot contain");

    await user.click(screen.getByRole("button", { name: "+ Property" }));
    await user.type(screen.getByLabelText("Property 1 name"), "site");
    await user.type(screen.getByLabelText("Property 1 value"), "Demo");
    expect(latest.doc.nodes[0].properties).toEqual(["site: Demo"]);
    await user.type(screen.getByLabelText("Property 1 name"), "s".repeat(37));
    expect(latest.doc.nodes[0].properties).toEqual([`site${"s".repeat(36)}: Demo`]);
    expect(within(screen.getByRole("group", { name: "Properties" })).getByRole("alert")).toHaveTextContent("at most 40");
    await user.click(screen.getByRole("button", { name: "Remove property 1" }));
    expect(latest.doc.nodes[0].properties).toBeUndefined();

    await user.clear(screen.getByLabelText("Name"));
    await user.paste("n".repeat(121));
    expect(latest.doc.nodes[0].label).toBe("");
    expect(screen.getByRole("alert")).toHaveTextContent("at most 120");
  });

  it("asks fixed symbols for no stereotype, and decisions for a name", async () => {
    const { user } = open("activity");
    await user.click(screen.getByRole("button", { name: "+ Fork" }));
    expect(screen.queryByLabelText("Stereotype")).toBeNull();
    expect(screen.queryByLabelText("Type")).toBeNull();
    await user.click(screen.getByRole("button", { name: "+ Decision" }));
    expect(screen.getByLabelText("Name")).toBeInTheDocument();
  });

  it("turns lanes with the flow and offers only two directions", async () => {
    const lane = { id: "a1", shape: "swimlane", label: "L", attributes: [], methods: [], pos: { x: 0, y: 0 }, size: { w: 240, h: 420 } };
    const { user, latest } = open("activity", { ...emptyGraph("activity"), nodes: [lane, { ...lane, id: "a2", pos: { x: 240, y: 0 } }] });
    const direction = screen.getByLabelText("Direction");
    expect(within(direction).getAllByRole("option")).toHaveLength(2);
    await user.selectOptions(direction, "LR");
    const [a, b] = latest.doc.nodes;
    expect(b.pos!.x).toBe(a.pos!.x);
    expect(b.pos!.y).toBe(a.pos!.y + a.size!.h);
  });
});

describe("a read-only canvas", () => {
  const doc: GraphDoc = {
    ...emptyGraph("deployment"),
    nodes: [{ id: "d1", shape: "artifact", label: "app.jar", stereotype: "jar", properties: ["site: Demo"], attributes: [], methods: [], pos: { x: 0, y: 0 } }],
  };

  it("has no tools, and shows an element's properties when it is selected", async () => {
    const error = vi.spyOn(console, "error");
    const user = userEvent.setup();
    render(
      <ReactFlowProvider>
        <GraphCanvas doc={doc} />
      </ReactFlowProvider>,
    );
    expect(screen.queryByRole("toolbar")).toBeNull();
    expect(screen.queryByLabelText("Inspector")).toBeNull();
    // A bare click: happy-dom's mouse-down has no window for d3 to drag with.
    fireEvent.click(screen.getByText("app.jar"));
    await waitFor(() => expect(screen.getByLabelText("Details")).toHaveTextContent("site: Demo"));
    await user.keyboard("{Delete}{Backspace}");
    fireEvent.doubleClick(screen.getAllByText("app.jar")[0]);
    expect(screen.queryByLabelText("Node label")).toBeNull();
    expect(screen.getAllByText("app.jar").length).toBeGreaterThan(0);
    expect(error).not.toHaveBeenCalled();
  });
});
