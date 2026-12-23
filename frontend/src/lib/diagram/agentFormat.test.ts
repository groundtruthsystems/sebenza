// The solution roles are told how to write UML the canvas can open. Their
// instructions are checked against the canvas's own parser and rules.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { listFences } from "./fences";
import { parseDiagram, serializeDiagram } from "./mermaid";
import { estimateSize, placeMissing } from "./layout";
import { KIND_SPECS, type GraphDoc } from "./model";

const agent = (name: string) => readFileSync(resolve(__dirname, "../../../../skills/agents", `${name}.md`), "utf8");
const HEADING = "## UML diagrams";
/** The shared section, up to the next heading of its level. */
const section = (text: string) => text.slice(text.indexOf(HEADING)).split(/\n## /)[0].split("\nIn `body`")[0].trim();

const FILES = ["solution-coordinator", "solutions-architect"];
const KINDS = ["activity", "deployment"] as const;

describe.each(FILES)("UML format told to %s", (name) => {
  const text = section(agent(name));
  const examples = [...text.matchAll(/```mermaid\n([\s\S]*?)\n```/g)].map((m) => m[1]);

  it("is there, with an example of each kind", () => {
    expect(agent(name)).toContain(HEADING);
    expect(examples.map((e) => parseDiagram(e).doc?.kind)).toEqual(["activity", "deployment"]);
  });

  it("has examples the canvas opens and saves without loss", () => {
    for (const source of examples) {
      const doc = parseDiagram(source).doc as GraphDoc;
      const again = parseDiagram(serializeDiagram(doc)).doc as GraphDoc;
      const plain = (d: GraphDoc) => ({ nodes: d.nodes.map(({ id, shape, label, stereotype, parent, properties }) => ({ id, shape, label, stereotype, parent, properties })), edges: d.edges.map(({ source: s, target, rel, label }) => ({ s, target, rel, label })) });
      expect(plain(again)).toEqual(plain(doc));
    }
  });

  it.each(KINDS)("names every element type of %s", (kind) => {
    for (const { value } of KIND_SPECS[kind].shapes) expect(text, value).toContain(`\`${value}\``);
  });

  it("shows each written form as the canvas reads it", () => {
    // Each row of the element table: `type` | `example`.
    const rows = [...text.matchAll(/^\| `([a-z-]+)` \| (activity|deployment|both) \| `(.+)` \|$/gm)];
    expect(rows.length).toBeGreaterThan(15);
    for (const [, type, on, form] of rows) {
      for (const kind of on === "both" ? KINDS : [on]) {
        const body = form.startsWith("subgraph") ? `  ${form}\n  end` : `  ${form}`;
        const { doc } = parseDiagram(`flowchart TB\n  %% sebenza:kind ${kind}\n  %% sebenza:format 1\n${body}`);
        expect((doc as GraphDoc | null)?.nodes[0]?.shape, `${type} on ${kind}`).toBe(type);
      }
    }
  });
});

it("tells both roles the same format", () => {
  const [a, b] = FILES.map((f) => section(agent(f)));
  expect(a).toBe(b);
  expect(listFences(a)).toHaveLength(2);
});

it("arranges an edited diagram whose layout line was left out, as the roles are told", () => {
  const { doc } = parseDiagram(
    [
      "flowchart TB",
      "  %% sebenza:kind deployment",
      "  %% sebenza:format 1",
      '  subgraph d1 ["«node» Server"]',
      '    subgraph e1 ["«environment» Docker"]',
      '      d2["«component» Stock service"]',
      '      b1[("«database» Stock")]',
      "    end",
      "  end",
      '  d2 -.->|"«use»"| b1',
    ].join("\n"),
  );
  const placed = placeMissing(doc as GraphDoc);
  const box = (id: string) => {
    const n = placed.nodes.find((m) => m.id === id)!;
    const { width, height } = estimateSize(placed, n);
    return { x: n.pos!.x, y: n.pos!.y, r: n.pos!.x + width, b: n.pos!.y + height, width, height };
  };
  const [outer, inner, a, b] = ["d1", "e1", "d2", "b1"].map(box);
  expect(inner.r <= outer.width && inner.b <= outer.height).toBe(true);
  for (const kid of [a, b]) expect(kid.r <= inner.width && kid.b <= inner.height).toBe(true);
  expect(a.r <= b.x || b.r <= a.x || a.b <= b.y || b.b <= a.y).toBe(true);
});

it.each(["agents/technical-architect.md", "shared/diagrams.md"])("opens the deployment diagram %s shows", (file) => {
  const text = readFileSync(resolve(__dirname, "../../../../skills", file), "utf8");
  const drawn = [...text.matchAll(/```mermaid\n([\s\S]*?)```/g)].map((m) => m[1]).filter((s) => s.includes("sebenza:kind"));
  expect(drawn.length).toBeGreaterThan(0);
  for (const source of drawn) expect(parseDiagram(source).doc?.kind).toBe("deployment");
});
