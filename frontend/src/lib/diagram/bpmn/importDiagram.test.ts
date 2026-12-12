// The import pipeline's rules, step by step, with the bpmn-js steps faked
// (UC-04): the client pre-check (TS-55), how a source dry-run is read
// (TS-56, TS-75), the step order (TS-54), and layout failures (TS-57).
import { describe, expect, it } from "vitest";
import type { DiagramCheck } from "../../api";
import {
  classifySource,
  importDiagram,
  type ImportSteps,
  MAX_DIAGRAM_BYTES,
  precheck,
} from "./importDiagram";

const bytes = (text: string) => new TextEncoder().encode(text);
const XML = `<?xml version="1.0" encoding="UTF-8"?>\n<bpmn:definitions/>`;
const ok: DiagramCheck = { kind: "ok" };
const refused = (code: string, reasons?: string[]): DiagramCheck => ({
  kind: "refused",
  refusal: { error: `refused: ${code}`, code, ...(reasons ? { reasons } : {}) },
});

describe("precheck (TS-55)", () => {
  it("passes a small UTF-8 file and returns its text", () => {
    expect(precheck(bytes(XML))).toEqual({ ok: true, xml: XML });
  });

  it("counts UTF-8 bytes, not characters, against the cap", () => {
    const fits = "é".repeat(MAX_DIAGRAM_BYTES / 2);
    expect(precheck(bytes(fits)).ok).toBe(true);
    const over = precheck(bytes(`${fits}x`));
    expect(over.ok).toBe(false);
    if (!over.ok) expect(over.failure.code).toBe("too_large");
  });

  it.each([
    ["a DOCTYPE", `<!DOCTYPE d>\n<d/>`],
    ["a DOCTYPE behind a BOM", `﻿<!DOCTYPE d>\n<d/>`],
    ["a DOCTYPE after the declaration and a comment", `${XML.split("\n")[0]}\n<!-- x -->\n<!DOCTYPE d>\n<d/>`],
    ["an ENTITY after whitespace", ` \t\r\n<!ENTITY e "x">\n<d/>`],
    ["an ENTITY inside the document", `<d>\n<!ENTITY e "x">\n</d>`],
    ["a lower-case doctype", `<!doctype d>\n<d/>`],
  ])("refuses %s as dtd_forbidden", (_what, text) => {
    const out = precheck(bytes(text));
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.failure.code).toBe("dtd_forbidden");
  });

  it("refuses bytes that are not UTF-8 as not_xml", () => {
    const out = precheck(new Uint8Array([0x3c, 0x64, 0xff, 0x2f, 0x3e]));
    expect(out.ok).toBe(false);
    if (!out.ok) expect(out.failure.code).toBe("not_xml");
  });

  it("strips a leading BOM from the text it returns", () => {
    expect(precheck(bytes(`﻿${XML}`))).toEqual({ ok: true, xml: XML });
  });
});

describe("classifySource (TS-56, TS-75)", () => {
  it.each([
    [ok, "pass"],
    [refused("too_large"), "refuse"],
    [refused("dtd_forbidden"), "refuse"],
    [refused("not_xml"), "refuse"],
    [refused("sensitive_content"), "refuse"],
    [refused("schema_invalid", ["line 3 model: bad"]), "refuse"],
    [refused("schema_invalid", ["line 9 BPMNDI: no Bounds", "line 3 model: bad"]), "refuse"],
    [refused("schema_invalid", ["line 9 BPMNDI: no Bounds", "line 12 BPMNDI: one waypoint"]), "layout"],
    [refused("schema_invalid", []), "refuse"],
    [refused("di_missing"), "layout"],
    [refused("di_dangling"), "layout"],
    [refused("di_wrong_type"), "layout"],
    [refused("di_unsupported_plane"), "layout"],
    [refused("item_budget_exceeded"), "defer"],
    [refused("internal"), "refuse"],
  ] as const)("reads %j as %s", (check, verdict) => {
    expect(classifySource(check)).toBe(verdict);
  });
});

/** Fake steps that log their order; dry-runs answer from `answers`. */
function steps(answers: DiagramCheck[], over: Partial<ImportSteps> = {}) {
  const log: string[] = [];
  const queue = [...answers];
  const s: ImportSteps = {
    dryRun: async (xml) => {
      log.push(`dryRun:${xml}`);
      return queue.shift() ?? ok;
    },
    hasLayout: async (xml) => {
      log.push(`hasLayout:${xml}`);
      return !xml.includes("noDI");
    },
    layout: async (xml) => {
      log.push(`layout:${xml}`);
      return `laid(${xml})`;
    },
    stage: async (xml) => {
      log.push(`stage:${xml}`);
      return `staged(${xml})`;
    },
    ...over,
  };
  return { s, log };
}

describe("importDiagram (TS-54, TS-57)", () => {
  it("stages a passing file as it is, dry-runs the staged XML, then swaps", async () => {
    const { s, log } = steps([ok, ok]);
    expect(await importDiagram(bytes("<a/>"), s)).toEqual({ kind: "swap", xml: "staged(<a/>)" });
    expect(log).toEqual(["dryRun:<a/>", "stage:<a/>", "dryRun:staged(<a/>)"]);
  });

  it("lays out a file without DI before staging and the second dry-run", async () => {
    const { s, log } = steps([refused("di_missing"), ok]);
    const out = await importDiagram(bytes("<noDI/>"), s);
    expect(out).toEqual({ kind: "swap", xml: "staged(laid(<noDI/>))" });
    expect(log).toEqual([
      "dryRun:<noDI/>",
      "layout:<noDI/>",
      "stage:laid(<noDI/>)",
      "dryRun:staged(laid(<noDI/>))",
    ]);
  });

  it("lays out a source the daemon only deferred on budget when it has no DI", async () => {
    const { s, log } = steps([refused("item_budget_exceeded"), ok]);
    expect(await importDiagram(bytes("<noDI/>"), s)).toEqual({ kind: "swap", xml: "staged(laid(<noDI/>))" });
    expect(log[1]).toBe("hasLayout:<noDI/>");
  });

  it("stops at the pre-check without running any step", async () => {
    const { s, log } = steps([]);
    const out = await importDiagram(bytes("<!DOCTYPE d><d/>"), s);
    expect(out.kind).toBe("refused");
    if (out.kind === "refused") expect(out.failure.code).toBe("dtd_forbidden");
    expect(log).toEqual([]);
  });

  it("stops at a refused source dry-run with the daemon's refusal", async () => {
    const { s, log } = steps([refused("schema_invalid", ["line 2 model: bad"])]);
    const out = await importDiagram(bytes("<a/>"), s);
    expect(out.kind === "refused" && out.failure.refusal?.reasons).toEqual(["line 2 model: bad"]);
    expect(log).toEqual(["dryRun:<a/>"]);
  });

  it("calls a layout that throws layout_unsupported (TS-57)", async () => {
    const { s, log } = steps([refused("di_missing")], {
      layout: async () => {
        throw new Error("Grid is occupied");
      },
    });
    const out = await importDiagram(bytes("<noDI/>"), s);
    expect(out.kind === "refused" && out.failure.code).toBe("layout_unsupported");
    expect(log).toEqual(["dryRun:<noDI/>"]);
  });

  it("calls a layout whose result still fails on DI layout_unsupported (TS-57)", async () => {
    const { s } = steps([refused("di_missing"), refused("di_missing")]);
    const out = await importDiagram(bytes("<noDI/>"), s);
    expect(out.kind === "refused" && out.failure.code).toBe("layout_unsupported");
  });

  it("reports a staged refusal that is not about DI as the daemon sent it", async () => {
    const { s } = steps([refused("di_missing"), refused("item_budget_exceeded")]);
    const out = await importDiagram(bytes("<noDI/>"), s);
    expect(out.kind === "refused" && out.failure.code).toBe("item_budget_exceeded");
  });

  it("reports a file bpmn-js cannot load", async () => {
    const { s } = steps([ok], {
      stage: async () => {
        throw new Error("unparsable content <foo> detected");
      },
    });
    const out = await importDiagram(bytes("<a/>"), s);
    expect(out.kind).toBe("refused");
    if (out.kind === "refused") {
      expect(out.failure.code).toBe("import_failed");
      expect(out.failure.message).toContain("unparsable content");
    }
  });
});
