// TS-37, TS-38: stored text reaches no raw-HTML sink of the shared diagram
// views, previews use only the guarded viewers, and the canvases stay in
// chunks of their own.
import { describe, expect, it } from "vitest";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SRC = resolve(__dirname, "..", "..", "..");
const read = (file: string) => readFileSync(file, "utf8");
const ours = readdirSync(__dirname).filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f) && f !== "testSpace.ts");
const HEAVY = /^(@xyflow\/|@dagrejs\/|mermaid(\/|$)|bpmn-|diagram-js)/;

const STATIC = /^\s*(?:import|export)\s+(?!type\s)(?:[^'"]*?\sfrom\s+)?["']([^"']+)["']/gm;

function local(from: string, spec: string): string | undefined {
  const base = resolve(dirname(from), spec);
  return [base, `${base}.ts`, `${base}.tsx`, join(base, "index.ts")].find((c) => existsSync(c) && statSync(c).isFile());
}

/** The packages reachable from `entry` by static imports. */
function packages(entry: string): string[] {
  const found = new Set<string>();
  const seen = new Set<string>();
  const queue = [entry];
  while (queue.length) {
    const file = queue.pop()!;
    if (seen.has(file)) continue;
    seen.add(file);
    for (const [, spec] of read(file).matchAll(STATIC)) {
      if (!spec.startsWith(".")) found.add(spec);
      else if (local(file, spec)) queue.push(local(file, spec)!);
    }
  }
  return [...found];
}

describe("shared diagram views", () => {
  it("TS-37 have no raw-HTML sink", () => {
    expect(ours).toEqual(expect.arrayContaining(["SharedDiagramsPage.tsx", "SharedUmlEditor.tsx", "SharedBpmnEditor.tsx"]));
    const sink = /dangerouslySetInnerHTML|\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML|document\.write/;
    expect(ours.filter((f) => sink.test(read(join(__dirname, f))))).toEqual([]);
  });

  it("TS-37 draw stored text only with the guarded viewers", () => {
    const viewers = /\b(MermaidPreview|LazyBpmnViewer|BpmnViewer|UmlViewer|LazyUmlViewer|GraphCanvas|renderMermaidSvg)\b/g;
    const used = ours.filter((f) => read(join(__dirname, f)).match(viewers) && f !== "LazySharedEditors.tsx");
    expect(ours).toEqual(expect.arrayContaining(["ImportPicker.tsx", "SaveToShared.tsx"]));
    expect(used).toEqual(["SharedPreview.tsx"]);
    expect(new Set(read(join(__dirname, "SharedPreview.tsx")).match(viewers))).toEqual(new Set(["LazyBpmnViewer", "MermaidPreview"]));
  });

  it("TS-38 leave the canvases, Mermaid and BPMN libraries out of the core bundle", () => {
    for (const entry of [join(SRC, "main.tsx"), join(__dirname, "SharedDiagramsPage.tsx"), join(SRC, "lib", "NotesPanel.tsx")]) {
      expect(packages(entry).filter((p) => HEAVY.test(p)), entry).toEqual([]);
    }
    // It would notice: the editors themselves reach them.
    expect(packages(join(__dirname, "SharedUmlEditor.tsx")).some((p) => HEAVY.test(p))).toBe(true);
    expect(packages(join(__dirname, "SharedBpmnEditor.tsx")).some((p) => HEAVY.test(p))).toBe(true);
  });
});
