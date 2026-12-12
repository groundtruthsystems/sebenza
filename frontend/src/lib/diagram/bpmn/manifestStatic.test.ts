// TS-41 (AC-13, T-NEW-8) and TS-42 (T-NEW-6): the manifests and lockfiles,
// not just the import graph.
// - The BPMN modelling family is an allow-list: a new bpmn, moddle or
//   diagram-js package in the npm lockfile fails until it is reviewed here.
// - No workflow engine, simulator or token-flow package is in either
//   lockfile.
// - bpmn-js and bpmn-auto-layout are pinned exactly, and the lockfile
//   resolves the pinned versions.
import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const read = (path: string) => readFileSync(resolve(process.cwd(), path), "utf8");

const manifest = JSON.parse(read("package.json")) as {
  dependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
};
const lock = JSON.parse(read("package-lock.json")) as {
  packages: Record<string, { version?: string }>;
};
const npmPackages = [...new Set(Object.keys(lock.packages).filter(Boolean).map((k) => k.split("node_modules/").pop()!))];
const cratePackages = [...read("../Cargo.lock").matchAll(/^name = "([^"]+)"$/gm)].map((m) => m[1]);

const MODELLING = /bpmn|moddle|diagram-js/i;
const MODELLING_ALLOWED = new Set([
  "bpmn-js",
  "bpmn-auto-layout",
  "bpmn-moddle",
  "moddle",
  "moddle-xml",
  "diagram-js",
  "diagram-js-direct-editing",
  "@bpmn-io/diagram-js-ui",
]);
const ENGINE = /camunda|zeebe|flowable|activiti|bpmn-engine|workflow-engine|simulat|token-?flow/i;
const PINNED = ["bpmn-js", "bpmn-auto-layout"];

describe("BPMN dependencies in the manifests (TS-41, TS-42)", () => {
  it("allows only the reviewed BPMN modelling packages in the npm lockfile", () => {
    expect(npmPackages.filter((p) => MODELLING.test(p) && !MODELLING_ALLOWED.has(p))).toEqual([]);
  });

  it("has no workflow engine, simulator or token-flow package in either lockfile", () => {
    expect(npmPackages.filter((p) => ENGINE.test(p))).toEqual([]);
    expect(cratePackages.filter((p) => ENGINE.test(p) || MODELLING.test(p))).toEqual([]);
    expect(cratePackages.length).toBeGreaterThan(0);
  });

  it("pins bpmn-js and bpmn-auto-layout exactly, and the lockfile resolves those pins", () => {
    const declared = { ...manifest.devDependencies, ...manifest.dependencies };
    for (const name of PINNED) {
      expect(declared[name], name).toMatch(/^\d+\.\d+\.\d+$/);
      expect(lock.packages[`node_modules/${name}`]?.version, name).toBe(declared[name]);
    }
  });
});
