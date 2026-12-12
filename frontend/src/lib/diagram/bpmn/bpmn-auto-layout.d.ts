// bpmn-auto-layout 1.3.0 ships no type declarations.
declare module "bpmn-auto-layout" {
  /** The XML with fresh DI for its first process. */
  export function layoutProcess(xml: string): Promise<string>;
}
