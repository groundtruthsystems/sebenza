// TS-22: a component the daemon placed for the diagram helper is one the
// editor knows. The daemon's `ts22_…` test writes this same file.
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";
import type { LibraryComponent } from "../api";
import { componentStatus, replacedValues } from "./library";
import { parseDiagram } from "./mermaid";
import type { GraphDoc } from "./model";

const FILE = resolve(__dirname, "../../../../crates/common/tests/fixtures/mermaid/accept/placed-component.mmd");

it("shows it as current, with nothing to replace", () => {
  const doc = parseDiagram(readFileSync(FILE, "utf8")).doc as GraphDoc;
  const placed = doc.nodes.find((n) => n.id === "a2")!;
  const entry: LibraryComponent = {
    id: "01JFAKE0000000000000000C01",
    umlType: "action",
    name: 'Page "the" nurse',
    stereotype: "",
    description: "",
    tags: [],
    properties: { os: "linux «1»" },
    createdAt: "",
    updatedAt: "",
    revision: "r",
    valuesRevision: "a".repeat(40),
  };
  const library = { entries: [entry], unreadable: [] };
  expect(componentStatus(placed, library)).toBe("current");
  expect(replacedValues(placed, entry)).toEqual([]);
  expect(componentStatus(doc.nodes.find((n) => n.id === "a3")!, library)).toBe("unlinked");
});
