// The daemon reads UML diagrams with its own reader and must accept exactly
// what the canvas accepts (TS-10). Both run every file in this folder; for an
// accepted one, `<name>.json` holds what both must read from it. To rewrite
// those after a deliberate change, set UPDATE_FIXTURES=1 for this file alone.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { parseDiagram } from ".";
import type { GraphDoc, GraphNode } from "../model";
import { isUml } from "../uml";

const ROOT = resolve(__dirname, "../../../../../crates/common/tests/fixtures/mermaid");
const sources = (folder: string) =>
  readdirSync(resolve(ROOT, folder))
    .filter((f) => f.endsWith(".mmd"))
    .map((f) => resolve(ROOT, folder, f));

function readUml(file: string): GraphDoc | null {
  const { kind, doc } = parseDiagram(readFileSync(file, "utf8"));
  return kind && kind !== "sequence" && isUml(kind) ? (doc as GraphDoc | null) : null;
}

const positionOf = ({ pos, size }: GraphNode) => pos && [pos.x, pos.y, ...(size ? [size.w, size.h] : [])];

/** The document in the form the daemon's reader has it. */
function plain({ kind, direction, nodes, edges }: GraphDoc): unknown {
  const elements = nodes.map((n) => ({
    id: n.id,
    shape: n.shape,
    label: n.label,
    stereotype: n.stereotype,
    parent: n.parent,
    properties: n.properties?.length ? n.properties : undefined,
    component: n.component,
    position: positionOf(n),
  }));
  const connections = edges.map(({ source, target, rel, label }) => ({ source, target, rel, label }));
  return JSON.parse(JSON.stringify({ kind, direction, elements, connections }));
}

describe("TS-10: UML diagrams the canvas and the daemon both read", () => {
  it.each(sources("accept"))("accepts %s", (file) => {
    const doc = readUml(file);
    expect(doc).not.toBeNull();
    const expected = file.replace(/\.mmd$/, ".json");
    if (process.env.UPDATE_FIXTURES) writeFileSync(expected, `${JSON.stringify(plain(doc!), null, 2)}\n`);
    expect(existsSync(expected), "every accepted file needs its .json").toBe(true);
    expect(plain(doc!)).toEqual(JSON.parse(readFileSync(expected, "utf8")));
  });

  it.each(sources("reject"))("rejects %s", (file) => {
    expect(readUml(file)).toBeNull();
  });
});
