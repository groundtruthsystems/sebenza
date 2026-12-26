// TS-11: a diagram with pools and lanes that passes the daemon's layout rules
// draws every one of its elements in the page.
import { afterEach, beforeAll, expect, it } from "vitest";
import { cleanup, render, waitFor } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import BpmnViewer from "./BpmnViewer";
import { installSvgShims } from "./svgShim";

const FIXTURE = join(__dirname, "../../../../../crates/common/tests/fixtures/bpmn/fr02_complete.bpmn");

beforeAll(() => installSvgShims());
afterEach(cleanup);

it("draws every element of an accepted pool and lane diagram", async () => {
  const xml = readFileSync(FIXTURE, "utf8");
  const ids = [...xml.matchAll(/bpmnElement="([^"]+)"/g)].map((m) => m[1]).filter((id) => !id.startsWith("Collab"));
  expect(ids.length).toBeGreaterThan(20);
  const { container } = render(<BpmnViewer xml={xml} label="Lanes" />);
  await waitFor(() => expect(container.querySelector(`[data-element-id="${ids[0]}"]`)).not.toBeNull());
  const missing = ids.filter((id) => !container.querySelector(`[data-element-id="${id}"]`));
  expect(missing).toEqual([]);
});
