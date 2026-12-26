// TS-13: the positions the page sends for a diagram without layout. The
// payloads are committed, so the daemon's tests save exactly what these prove
// auto-layout makes. `UPDATE_LAYOUTS=1` writes them again.
import { describe, expect, it } from "vitest";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { layout, positionsOf, type Positions } from "./staging";

const FIXTURES = join(__dirname, "../../../../../crates/common/tests/fixtures/bpmn/layout");
const read = (name: string) => readFileSync(join(FIXTURES, name), "utf8");

type Shape = Positions["shapes"][number];
const holds = (outer: Shape, inner: Shape) =>
  inner.x >= outer.x &&
  inner.y >= outer.y &&
  inner.x + inner.width <= outer.x + outer.width &&
  inner.y + inner.height <= outer.y + outer.height;

describe("positions for a diagram without layout (TS-13)", () => {
  it.each(["flat", "subprocess", "nested"])("%s: every element is placed, as committed", async (name) => {
    const xml = read(`${name}.bpmn`);
    const made = await positionsOf(await layout(xml));
    if (process.env.UPDATE_LAYOUTS) writeFileSync(join(FIXTURES, `${name}.json`), `${JSON.stringify(made, null, 2)}\n`);
    expect(made).toEqual(JSON.parse(read(`${name}.json`)));

    const ids = [...xml.matchAll(/ id="([^"]+)" (?:name|sourceRef)/g)].map((m) => m[1]);
    const placed = [...made.shapes, ...made.edges].map((e) => e.elementId);
    expect(placed.sort()).toEqual(ids.sort());
    expect(made.edges.every((e) => e.points.length >= 2)).toBe(true);
  });

  it("draws the contents of a sub-process inside it", async () => {
    const { shapes } = await positionsOf(await layout(read("nested.bpmn")));
    const at = (id: string) => shapes.find((s) => s.elementId === id)!;
    for (const id of ["Sub_Start", "Sub_2", "Sub_End"]) expect(holds(at("Sub_1"), at(id)), id).toBe(true);
    for (const id of ["Deep_Start", "Deep_Task"]) expect(holds(at("Sub_2"), at(id)), id).toBe(true);
    expect(holds(at("Sub_1"), at("End_1"))).toBe(false);
    expect([at("Sub_1").expanded, at("Sub_2").expanded, at("End_1").expanded]).toEqual([true, true, undefined]);
  });
});
