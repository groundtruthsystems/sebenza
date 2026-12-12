// Static guards for the BPMN viewer.
// - TS-47: bpmn-js stays out of the core bundle. Following only static
//   imports from the entry never reaches it; item views reach the viewer
//   through an `import()` boundary, which Vite splits into its own chunk.
// - TS-46: the viewer bundle is the read-only Viewer, never the Modeler.
// - TS-61: no raw-HTML sink renders diagram text.
import { describe, expect, it } from "vitest";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SRC = resolve(__dirname, "..", "..", "..");
const BPMN_DIR = __dirname;
const ENTRY = join(SRC, "main.tsx");
const BPMN_PACKAGES = /^(bpmn-js|diagram-js|bpmn-auto-layout|bpmn-moddle)(\/|$)/;

const read = (file: string) => readFileSync(file, "utf8");

/** Specifiers of static `import`/`export … from` statements (type-only ones
 *  are erased by the compiler and do not count). */
function staticSpecifiers(code: string): string[] {
  const out: string[] = [];
  const re = /^\s*(import|export)\s+(?!type\s)(?:[^'"]*?\sfrom\s+)?["']([^"']+)["']/gm;
  for (const m of code.matchAll(re)) out.push(m[2]);
  return out;
}

/** Specifiers of dynamic `import("…")` calls. */
function dynamicSpecifiers(code: string): string[] {
  return [...code.matchAll(/\bimport\(\s*["']([^"']+)["']\s*\)/g)].map((m) => m[1]);
}

function resolveLocal(from: string, spec: string): string | null {
  if (!spec.startsWith(".")) return null;
  const base = resolve(dirname(from), spec);
  const candidates = [base, `${base}.ts`, `${base}.tsx`, join(base, "index.ts"), join(base, "index.tsx")];
  return candidates.find((c) => existsSync(c) && statSync(c).isFile()) ?? null;
}

/** Every local file and bare package reachable from `entry` through static
 *  imports only. */
function staticGraph(entry: string): { files: Set<string>; packages: Set<string> } {
  const files = new Set<string>();
  const packages = new Set<string>();
  const queue = [entry];
  while (queue.length) {
    const file = queue.pop() as string;
    if (files.has(file)) continue;
    files.add(file);
    for (const spec of staticSpecifiers(read(file))) {
      const local = resolveLocal(file, spec);
      if (local) queue.push(local);
      else if (!spec.startsWith(".")) packages.add(spec);
    }
  }
  return { files, packages };
}

const nonTestSources = (files: Iterable<string>) =>
  [...files].filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f));

describe("viewer bundle (TS-47)", () => {
  const core = staticGraph(ENTRY);

  it("keeps bpmn-js out of everything the entry imports statically", () => {
    expect([...core.packages].filter((p) => BPMN_PACKAGES.test(p))).toEqual([]);
    expect([...core.files].filter((f) => f.endsWith("testHarness.ts") || f.endsWith("svgShim.ts"))).toEqual([]);
  });

  it("reaches the bpmn-js Viewer from the notes panel only through import()", () => {
    const panel = join(SRC, "lib", "NotesPanel.tsx");
    expect(core.files.has(panel)).toBe(true);
    const lazyEdges = [...staticGraph(panel).files].flatMap((file) =>
      dynamicSpecifiers(read(file))
        .map((spec) => resolveLocal(file, spec))
        .filter((target): target is string => target !== null),
    );
    const viewerChunks = lazyEdges.filter((target) =>
      staticGraph(target).packages.has("bpmn-js/lib/Viewer"),
    );
    expect(viewerChunks.map((f) => f.replace(`${SRC}/`, ""))).toEqual(["lib/diagram/bpmn/BpmnViewer.tsx"]);
  });
});

describe("read-only viewer (TS-46)", () => {
  it("builds on the bpmn-js Viewer and never pulls in the Modeler", () => {
    const chunk = staticGraph(join(BPMN_DIR, "BpmnViewer.tsx"));
    expect(chunk.packages.has("bpmn-js/lib/Viewer")).toBe(true);
    const editing = [...chunk.packages].filter((p) =>
      /^bpmn-js\/lib\/(Modeler|BaseModeler|NavigatedViewer)|^bpmn-js\/lib\/features\/modeling|^bpmn-auto-layout/.test(p),
    );
    expect(editing).toEqual([]);
  });
});

describe("inert diagram text (TS-61)", () => {
  it("has no raw-HTML sink in the viewer or the notes panel", () => {
    const viewerFiles = staticGraph(join(BPMN_DIR, "LazyBpmnViewer.tsx")).files;
    const files = [
      ...nonTestSources(viewerFiles),
      join(BPMN_DIR, "BpmnViewer.tsx"),
      join(SRC, "lib", "NotesPanel.tsx"),
    ];
    const sinks = /dangerouslySetInnerHTML|\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML|document\.write/;
    expect(files.filter((f) => sinks.test(read(f))).map((f) => f.replace(`${SRC}/`, ""))).toEqual([]);
  });
});
