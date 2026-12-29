/**
 * Keeping a diagram from making the browser load something from elsewhere.
 *
 * A `uml` note can come from an agent, and viewing it must not send anything
 * out: a remote image address can carry what the agent read. Mermaid can load
 * one through an image node or its style settings, partly while it draws, so
 * the text is checked before drawing and the drawing again before it is shown.
 */

/** Settings, style addresses, escapes inside a style, sequence icons and HTML images. */
const LOADS =
  /%%\s*\{|url\(|@import|image-set|\b(?:style|classDef|linkStyle|rect|box)\b[^\n]*\\|\bproperties\s+[^:\n]+:\s*\{|<\s*im(?:g|age)\b/i;
/** Node settings that name an image, or could spell one with an escape. */
const NODE_SETTINGS = /@\s*\{/;
const IMAGE_SETTING = /\bim(?:g|age)\b|\\(?:[xu]|\s*$)/im;

export function mayLoadRemote(source: string): boolean {
  if (/^\s*---/.test(source) || LOADS.test(source)) return true;
  return NODE_SETTINGS.test(source) && IMAGE_SETTING.test(source);
}

/** Whether BPMN text gives an element a colour that is an address. bpmn-js
 *  passes such colours on to the drawing as they are. */
export function bpmnLoadsRemote(xml: string): boolean {
  const doc = new DOMParser().parseFromString(xml, "application/xml");
  return [...doc.querySelectorAll("*")].some((el) =>
    [...el.attributes].some(({ localName, value }) => /fill|stroke|color/i.test(localName) && STYLE_LOADS.test(value)),
  );
}

const STYLE_LOADS = /url\(\s*["']?\s*(?!["'\s#])|@import|image-set|\\/i;

/** Whether a drawn SVG loads anything from outside itself. Links are not followed until clicked. */
export function refersOutside(svg: string): boolean {
  const styles = svg.match(/<style[^>]*>[\s\S]*?<\/style/gi) ?? [];
  if (styles.some((css) => STYLE_LOADS.test(css))) return true;
  // An inert document: parsing it loads nothing.
  const { body } = document.implementation.createHTMLDocument("");
  body.innerHTML = svg;
  return [...body.querySelectorAll("*")].some((el) => {
    return [...el.attributes].some(({ name, value }) => {
      if (/href$|^src/i.test(name)) return el.localName !== "a" && !/^\s*(#|$|data:image\/)/i.test(value);
      return STYLE_LOADS.test(value);
    });
  });
}
