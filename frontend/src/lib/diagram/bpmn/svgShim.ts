/**
 * Test-only SVG shims so the real bpmn-js runs under happy-dom (test-plan
 * Open Question 1). happy-dom lays nothing out, so geometry comes from the
 * element's own attributes; these shims exist to let bpmn-js call through,
 * never to fake a result a test then asserts on.
 */

type Matrix = SVGMatrix;

interface TransformLike {
  matrix: Matrix;
}

interface TransformListLike {
  numberOfItems: number;
  getItem(i: number): TransformLike;
  clear(): void;
  appendItem(t: TransformLike): TransformLike;
}

function consolidate(this: TransformListLike): TransformLike | null {
  if (this.numberOfItems === 0) return null;
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg") as SVGSVGElement;
  let m = svg.createSVGMatrix();
  for (let i = 0; i < this.numberOfItems; i++) {
    m = m.multiply(this.getItem(i).matrix);
  }
  const t = svg.createSVGTransformFromMatrix(m) as unknown as TransformLike;
  this.clear();
  this.appendItem(t);
  return t;
}

function ownMatrix(svg: SVGSVGElement, el: Element): SVGMatrix {
  let m = svg.createSVGMatrix();
  const list = (el as SVGGraphicsElement).transform?.baseVal as unknown as
    | TransformListLike
    | undefined;
  for (let i = 0; list && i < list.numberOfItems; i++) {
    m = m.multiply(list.getItem(i).matrix);
  }
  return m;
}

/** The element's transforms composed with its ancestors' up to its `<svg>`,
 *  as an SVGMatrix: happy-dom returns a DOMMatrix, which bpmn-js's
 *  SVGMatrix arithmetic rejects. */
function getCTM(this: SVGGraphicsElement): SVGMatrix {
  const svg = (this.ownerSVGElement ?? this) as SVGSVGElement;
  let m = svg.createSVGMatrix();
  const chain: Element[] = [];
  for (let el: Element | null = this; el && el !== svg; el = el.parentElement) chain.unshift(el);
  for (const el of chain) m = m.multiply(ownMatrix(svg, el));
  return m;
}

/** Install the shims once per test environment. Idempotent. */
export function installSvgShims(): void {
  const probe = document.createElementNS("http://www.w3.org/2000/svg", "g") as SVGGElement;
  const list = Object.getPrototypeOf(probe.transform.baseVal) as Record<string, unknown>;
  if (typeof list.consolidate !== "function") {
    Object.defineProperty(list, "consolidate", { value: consolidate, configurable: true });
  }
  const graphics = (globalThis as unknown as { SVGGraphicsElement: { prototype: object } })
    .SVGGraphicsElement.prototype;
  for (const name of ["getCTM", "getScreenCTM"]) {
    Object.defineProperty(graphics, name, { value: getCTM, configurable: true });
  }
}
