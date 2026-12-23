// TS-64: React Flow, dagre and Mermaid are large and only needed once a
// diagram is on screen, so nothing the entry imports statically reaches them.
import { describe, expect, it } from "vitest";
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const SRC = resolve(__dirname, "..", "..");
const HEAVY = /^(@xyflow\/|@dagrejs\/|mermaid(\/|$))/;

function specifiers(code: string): string[] {
  return [...code.matchAll(/^\s*(?:import|export)\s+(?!type\s)(?:[^'"]*?\sfrom\s+)?["']([^"']+)["']/gm)].map((m) => m[1]);
}
function local(from: string, spec: string): string | undefined {
  const base = resolve(dirname(from), spec);
  return [base, `${base}.ts`, `${base}.tsx`, join(base, "index.ts"), join(base, "index.tsx")].find((c) => existsSync(c) && statSync(c).isFile());
}
function reachable(entry: string): { files: Set<string>; packages: Set<string> } {
  const files = new Set<string>();
  const packages = new Set<string>();
  const queue = [entry];
  while (queue.length) {
    const file = queue.pop()!;
    if (files.has(file)) continue;
    files.add(file);
    for (const spec of specifiers(readFileSync(file, "utf8"))) {
      if (!spec.startsWith(".")) packages.add(spec);
      else if (local(file, spec)) queue.push(local(file, spec)!);
    }
  }
  return { files, packages };
}

describe("core bundle (TS-64)", () => {
  const core = reachable(join(SRC, "main.tsx"));

  it("has no static path to React Flow, dagre or Mermaid", () => {
    expect(core.files.has(join(SRC, "lib", "NotesPanel.tsx"))).toBe(true);
    expect([...core.packages].filter((p) => HEAVY.test(p))).toEqual([]);
  });

  it("would notice one: the canvas itself reaches them", () => {
    const canvas = reachable(join(SRC, "lib", "diagram", "GraphCanvas.tsx"));
    expect([...canvas.packages].filter((p) => HEAVY.test(p)).length).toBeGreaterThan(1);
  });
});
