// Static guards for the BPMN editor:
// - The Modeler, auto-layout and staging reach item views only through an
//   `import()` boundary, so they stay out of the core bundle (lazy chunk).
// - No raw-HTML sink renders diagram or note text in the editor, the
//   versions list or the save helpers (T-004).
// - The editor chunk pulls in no workflow engine or simulator (AC-13).
import { describe, expect, it } from "vitest";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SRC = resolve(__dirname, "..", "..", "..");
const BPMN_DIR = __dirname;

const read = (file: string) => readFileSync(file, "utf8");

function staticSpecifiers(code: string): string[] {
  const re = /^\s*(import|export)\s+(?!type\s)(?:[^'"]*?\sfrom\s+)?["']([^"']+)["']/gm;
  return [...code.matchAll(re)].map((m) => m[2]);
}

function dynamicSpecifiers(code: string): string[] {
  return [...code.matchAll(/\bimport\(\s*["']([^"']+)["']\s*\)/g)].map((m) => m[1]);
}

function resolveLocal(from: string, spec: string): string | null {
  if (!spec.startsWith(".")) return null;
  const base = resolve(dirname(from), spec.replace(/\?raw$/, ""));
  const candidates = [base, `${base}.ts`, `${base}.tsx`, join(base, "index.ts"), join(base, "index.tsx")];
  return candidates.find((c) => existsSync(c) && statSync(c).isFile()) ?? null;
}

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

const rel = (f: string) => f.replace(`${SRC}/`, "");
const EDITING = /^bpmn-js\/lib\/(Modeler|BaseModeler)$|^bpmn-auto-layout$/;

describe("editor bundle", () => {
  const panel = staticGraph(join(SRC, "lib", "NotesPanel.tsx"));

  it("keeps the Modeler and auto-layout out of the notes panel's static graph", () => {
    expect([...panel.packages].filter((p) => EDITING.test(p) || /^bpmn-js|^diagram-js/.test(p))).toEqual([]);
  });

  it("reaches the editor chunk from the notes panel only through import()", () => {
    const lazyTargets = [...panel.files].flatMap((file) =>
      dynamicSpecifiers(read(file))
        .map((spec) => resolveLocal(file, spec))
        .filter((t): t is string => t !== null),
    );
    const editorChunks = lazyTargets.filter((t) => [...staticGraph(t).packages].some((p) => EDITING.test(p)));
    expect(editorChunks.map(rel)).toEqual(["lib/diagram/bpmn/BpmnEditor.tsx"]);
    const chunk = staticGraph(join(BPMN_DIR, "BpmnEditor.tsx")).packages;
    expect(chunk.has("bpmn-js/lib/Modeler")).toBe(true);
    expect(chunk.has("bpmn-auto-layout")).toBe(true);
  });

  it("pulls in no workflow engine, simulator or token-flow package", () => {
    const chunk = staticGraph(join(BPMN_DIR, "BpmnEditor.tsx")).packages;
    expect([...chunk].filter((p) => /engine|simulat|token|camunda|zeebe|flowable|activiti/i.test(p))).toEqual([]);
  });
});

describe("inert text in the editor (T-004)", () => {
  it("has no raw-HTML sink in the editor chunk, the versions list or the notes panel", () => {
    const files = new Set([
      ...staticGraph(join(BPMN_DIR, "BpmnEditor.tsx")).files,
      ...staticGraph(join(SRC, "lib", "NotesPanel.tsx")).files,
    ]);
    const ours = [...files].filter((f) => f.startsWith(BPMN_DIR) || f.endsWith("NotesPanel.tsx"));
    expect(ours.map(rel)).toEqual(
      expect.arrayContaining(["lib/diagram/bpmn/BpmnEditor.tsx", "lib/diagram/bpmn/NoteVersions.tsx"]),
    );
    const sinks = /dangerouslySetInnerHTML|\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML|document\.write/;
    expect(ours.filter((f) => sinks.test(read(f))).map(rel)).toEqual([]);
  });
});
