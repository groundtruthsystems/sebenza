// Static guards over every view that renders diagram notes (TS-46, TS-61):
// the diagram directory, NotesPanel, InboxView, RequestFullscreen and
// CoordinatorTab.
//
// RequestFullscreen and CoordinatorTab also render ordinary markdown, so a
// blanket "no dangerouslySetInnerHTML" rule cannot hold for them. Instead:
// - each view that shows a diagram reaches it through LazyBpmnViewer, the
//   read-only viewer;
// - raw-HTML sinks are an inventory: none in the diagram directory,
//   NotesPanel or InboxView, and in the two markdown views exactly the known
//   ones, each fed only by a DOMPurify markdown renderer. A new sink on any
//   of these paths fails here until it is reviewed;
// - that those two sinks never receive diagram text is proven at runtime by
//   RequestFullscreen.test.tsx and CoordinatorTab.test.tsx, which record
//   every innerHTML write while a hostile diagram is on screen.
import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";

const LIB = resolve(__dirname, "..", "..");
const BPMN_DIR = __dirname;

const read = (file: string) => readFileSync(file, "utf8");
const rel = (file: string) => file.replace(`${LIB}/`, "lib/");

// testHarness.ts and svgShim.ts are test-only helpers, never shipped.
const diagramSources = readdirSync(BPMN_DIR)
  .filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f))
  .filter((f) => f !== "testHarness.ts" && f !== "svgShim.ts")
  .map((f) => join(BPMN_DIR, f));

const VIEWS = ["NotesPanel.tsx", "InboxView.tsx", "RequestFullscreen.tsx", "CoordinatorTab.tsx"].map((f) =>
  join(LIB, f),
);

const SINK = /dangerouslySetInnerHTML|\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML|document\.write/g;

/** The lines of `file` that hold a raw-HTML sink. */
function sinkLines(file: string): string[] {
  return read(file)
    .split("\n")
    .filter((line) => !/^\s*(\/\/|\/?\*)/.test(line))
    .filter((line) => line.match(SINK));
}

/** The sinks the two markdown views may keep: markdown, sanitised first. */
const ALLOWED: Record<string, RegExp[]> = {
  "lib/RequestFullscreen.tsx": [/dangerouslySetInnerHTML=\{\{ __html: html \}\}/],
  "lib/CoordinatorTab.tsx": [/dangerouslySetInnerHTML=\{\{ __html: renderCommentMarkdown\(e\.text \?\? e\.error \?\? ""\) \}\}/],
};

describe("diagram-note views (TS-61)", () => {
  it("scans every view that renders a diagram note", () => {
    expect(diagramSources.map(rel)).toEqual(expect.arrayContaining(["lib/diagram/bpmn/BpmnViewer.tsx"]));
    expect(VIEWS.map(rel)).toHaveLength(4);
  });

  it("has no raw-HTML sink in the diagram directory, NotesPanel or InboxView", () => {
    const strict = [...diagramSources, ...VIEWS.filter((f) => !(rel(f) in ALLOWED))];
    expect(strict.filter((f) => sinkLines(f).length > 0).map(rel)).toEqual([]);
  });

  it("keeps only the known markdown sinks in RequestFullscreen and CoordinatorTab", () => {
    for (const [file, allowed] of Object.entries(ALLOWED)) {
      const lines = sinkLines(join(LIB, file.replace(/^lib\//, "")));
      expect(lines, file).toHaveLength(allowed.length);
      lines.forEach((line, i) => expect(line, file).toMatch(allowed[i]));
    }
  });

  it("feeds the full-screen sink only from the sanitising markdown renderer", () => {
    const code = read(join(LIB, "RequestFullscreen.tsx"));
    expect(code).toMatch(/renderDraftMarkdown\(source\)\.then\(\(x\) => live && setHtml\(x\)\)/);
    expect(code.match(/setHtml\(/g)).toHaveLength(1);
  });
});

describe("diagram-note views (TS-46)", () => {
  it("draws diagrams in RequestFullscreen and CoordinatorTab with the lazy read-only viewer", () => {
    for (const file of ["RequestFullscreen.tsx", "CoordinatorTab.tsx", "NotesPanel.tsx"]) {
      const code = read(join(LIB, file));
      expect(code, file).toMatch(/import LazyBpmnViewer from "\.\/diagram\/bpmn\/LazyBpmnViewer";/);
      expect(code, file).toMatch(/DIAGRAM_NOTE_TYPE/);
      expect(code, file).not.toMatch(/from "bpmn-js/);
    }
  });
});
