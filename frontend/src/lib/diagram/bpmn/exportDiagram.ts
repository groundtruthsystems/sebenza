// Export (UC-05): `.bpmn` is the Modeler's own formatted XML; SVG goes
// through DOMPurify's SVG profile first, because labels are untrusted text
// and the file may be opened by anything that runs scripts (T-NEW-3). Both
// leave as downloads only; nothing here is put into the page.
import DOMPurify from "dompurify";

const FORBIDDEN = ["foreignObject", "script", "a", "set", "animate", "animateMotion", "animateTransform"];
const SVG_PURIFY = { USE_PROFILES: { svg: true, svgFilters: true }, FORBID_TAGS: FORBIDDEN };
const MAX_PASSES = 4;

const purify = (svg: string) => DOMPurify.sanitize(svg, SVG_PURIFY) as unknown as string;

const unsafeAttribute = (a: Attr) => /^on/i.test(a.name) || /^\s*javascript:/i.test(a.value);

/** Throw unless `svg` parses and holds nothing executable. */
function assertInert(svg: string): void {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
  const all = [...doc.querySelectorAll("*")];
  const unsafe =
    doc.querySelector("parsererror") !== null ||
    all.some((el) => FORBIDDEN.includes(el.localName) || [...el.attributes].some(unsafeAttribute));
  if (unsafe) throw new Error("the SVG still held unsafe markup after sanitising; nothing was exported");
}

/** `svg` with every script, foreignObject, link, animation and event
 *  handler removed, as a standalone SVG file. Sanitised until stable, then
 *  checked: a DOM that skips nodes while DOMPurify removes others (happy-dom
 *  does) must not let anything through. */
export function sanitizeSvg(svg: string): string {
  let clean = purify(svg);
  for (let pass = 1; pass < MAX_PASSES; pass++) {
    const next = purify(clean);
    if (next === clean) break;
    clean = next;
  }
  assertInert(clean);
  return `<?xml version="1.0" encoding="utf-8"?>\n${clean}`;
}

/** A download name from a note title: word characters, dots and dashes. */
export function fileName(title: string, extension: string): string {
  const base = title
    .trim()
    .replace(/[^\w.-]+/g, "_")
    .replace(/^[._-]+|[._-]+$/g, "");
  return `${base || "diagram"}.${extension}`;
}

/** Offer `text` as a file download. */
export function download(name: string, text: string, type: string): void {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 0);
}
