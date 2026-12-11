// SVG export goes through DOMPurify's SVG profile (UC-05, TS-60): whatever
// bpmn-js or a hostile file puts in the markup, the download carries no
// script, foreignObject, event handler or javascript: link.
import { describe, expect, it } from "vitest";
import { fileName, sanitizeSvg } from "./exportDiagram";

// The script comes last: happy-dom's HTML parser drops every sibling after
// an SVG <script> (browsers parse it as an SVG element), which would hide
// the "keeps the drawing" half of this test.
const HOSTILE_SVG = `<?xml version="1.0" encoding="utf-8"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" onload="alert(1)" width="10" height="10">
  <g class="djs-element" data-element-id="Task_1" onclick="alert(3)">
    <rect width="5" height="5" onmouseover="alert(4)"/>
    <text>&lt;img src=x onerror=alert(5)&gt;</text>
    <foreignObject width="5" height="5"><div xmlns="http://www.w3.org/1999/xhtml"><img src="x" onerror="alert(6)"/></div></foreignObject>
    <a xlink:href="javascript:alert(7)"><text>link</text></a>
    <set attributeName="onmouseover" to="alert(8)"/>
  </g>
  <script>alert(2)</script>
</svg>`;

function parsed(svg: string): Document {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
  expect(doc.querySelector("parsererror")).toBeNull();
  return doc;
}

describe("sanitizeSvg (TS-60)", () => {
  it("drops scripts, foreignObject, event handlers and javascript: links", () => {
    const clean = sanitizeSvg(HOSTILE_SVG);
    const doc = parsed(clean);
    expect(doc.querySelectorAll("script, foreignObject, set")).toHaveLength(0);
    const handlers = [...doc.querySelectorAll("*")].flatMap((el) =>
      [...el.attributes].filter((a) => /^on/i.test(a.name)).map((a) => `${el.localName}@${a.name}`),
    );
    expect(handlers).toEqual([]);
    expect(clean).not.toMatch(/javascript:/i);
    expect(clean).not.toMatch(/<!DOCTYPE/i);
  });

  it("keeps the drawing, its element ids and label text", () => {
    const doc = parsed(sanitizeSvg(HOSTILE_SVG));
    expect(doc.documentElement.localName).toBe("svg");
    expect(doc.querySelector('[data-element-id="Task_1"] rect')).not.toBeNull();
    expect(doc.querySelector('[data-element-id="Task_1"] text')?.textContent).toBe("<img src=x onerror=alert(5)>");
  });

  it("starts with an XML declaration so the file opens as SVG", () => {
    expect(sanitizeSvg(HOSTILE_SVG)).toMatch(/^<\?xml version="1.0" encoding="utf-8"\?>\n<svg /);
  });
});

describe("fileName", () => {
  it.each([
    ["Flow", "bpmn", "Flow.bpmn"],
    ["FR-02 flow", "svg", "FR-02_flow.svg"],
    ["../../etc/passwd", "bpmn", "etc_passwd.bpmn"],
    ["   ", "svg", "diagram.svg"],
  ])("names %j as %s", (title, ext, name) => {
    expect(fileName(title, ext)).toBe(name);
  });
});
