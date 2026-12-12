// The test DOM can drive the real bpmn-js Modeler through its palette and
// context pad (test-plan Open Question 1), and the bpmn.io watermark stays
// present and unaltered (TS-45).
import { expect, test } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { clickElement, mountModeler, mouse, ONE_START, paletteCreate } from "./testHarness";

const shapes = (xml: string) => (xml.match(/<bpmndi:BPMNShape /g) ?? []).length;

test("a context-pad click appends an end event with its DI", async () => {
  const { container, modeler } = await mountModeler(ONE_START);
  clickElement(container, "S1", 118, 118);
  const entry = container.querySelector('.djs-context-pad [data-action="append.end-event"]');
  expect(entry).not.toBeNull();
  mouse("click", entry!);
  const { xml } = await modeler.saveXML();
  expect(xml).toMatch(/<bpmn:endEvent id="[^"]+"/);
  expect(xml).toMatch(/<bpmn:sequenceFlow id="[^"]+" sourceRef="S1"/);
  expect(xml).toMatch(/<bpmndi:BPMNEdge /);
  expect(shapes(xml!)).toBe(2);
  modeler.destroy();
});

test("a palette click, move and click creates a task with its DI", async () => {
  const { container, modeler } = await mountModeler(ONE_START);
  paletteCreate(container, "create.task", 420, 310);
  const { xml } = await modeler.saveXML();
  expect(xml).toMatch(/<bpmn:task id="[^"]+"/);
  expect(shapes(xml!)).toBe(2);
  modeler.destroy();
});

// TS-45: the watermark is rendered by the editor and nothing hides it.
test("the editor shows the bpmn.io watermark, unaltered", async () => {
  const { container, modeler } = await mountModeler(ONE_START);
  const mark = container.querySelector<HTMLAnchorElement>("a.bjs-powered-by");
  expect(mark).not.toBeNull();
  expect(mark!.getAttribute("href")).toMatch(/^https?:\/\/bpmn\.io$/);
  expect(mark!.querySelector("svg")).not.toBeNull();
  const style = mark!.getAttribute("style") ?? "";
  expect(style).not.toMatch(/display:\s*none|visibility:\s*hidden|opacity:\s*0(\.0*)?(;|$)/);
  modeler.destroy();
});

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? sources(path) : [path];
  });
}

// TS-44/TS-45 static half: no shipped stylesheet or component targets the
// watermark.
test("no source file restyles or hides the watermark", () => {
  const offenders = sources(join(__dirname, "..", "..", ".."))
    .filter((p) => /\.(css|tsx?)$/.test(p) && !/\.test\.tsx?$/.test(p))
    .filter((p) => !p.endsWith("testHarness.ts"))
    .filter((p) => readFileSync(p, "utf8").includes("bjs-powered-by"));
  expect(offenders).toEqual([]);
});
