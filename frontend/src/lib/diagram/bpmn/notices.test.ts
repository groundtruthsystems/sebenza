// TS-63: THIRD_PARTY_NOTICES carries the bpmn-js licence (with its
// watermark clause) and the MIT notices, verbatim from the installed
// packages, at the pinned versions.
import { expect, test } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const FRONTEND = resolve(__dirname, "..", "..", "..", "..");
const NOTICES = readFileSync(resolve(FRONTEND, "..", "THIRD_PARTY_NOTICES"), "utf8");
const installed = (pkg: string, file: string) =>
  readFileSync(resolve(FRONTEND, "node_modules", pkg, file), "utf8");
const version = (pkg: string) => (JSON.parse(installed(pkg, "package.json")) as { version: string }).version;

test("holds the full bpmn-js licence, watermark clause included", () => {
  const licence = installed("bpmn-js", "LICENSE").trimEnd();
  expect(licence).toMatch(/watermark[\s\S]*MUST NOT be\s+removed or changed/);
  expect(NOTICES).toContain(licence);
  expect(NOTICES).toContain(`bpmn-js ${version("bpmn-js")}`);
});

test("holds the diagram-js MIT licence", () => {
  expect(NOTICES).toContain(installed("diagram-js", "LICENSE").trimEnd());
  expect(NOTICES).toContain(`diagram-js ${version("diagram-js")}`);
});

test("records bpmn-auto-layout as MIT with the MIT terms", () => {
  expect(JSON.parse(installed("bpmn-auto-layout", "package.json")).license).toBe("MIT");
  const section = NOTICES.slice(NOTICES.indexOf(`bpmn-auto-layout ${version("bpmn-auto-layout")}`));
  expect(section).toMatch(/License: MIT/);
  expect(section).toContain("Permission is hereby granted, free of charge");
  expect(section).toContain('THE SOFTWARE IS PROVIDED "AS IS"');
});
