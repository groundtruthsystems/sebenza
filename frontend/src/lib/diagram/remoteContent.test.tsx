// Viewing a diagram must not make the browser load anything from elsewhere
// (threat T-063). Real Mermaid output is checked in Chrome; here, the rules.
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import MermaidPreview from "./MermaidPreview";
import { mayLoadRemote, refersOutside } from "./remoteContent";

const drawn = vi.hoisted(() => ({ svg: "", calls: 0 }));
vi.mock("../inboxMarkdown", () => ({
  renderMermaidSvg: async () => {
    drawn.calls++;
    return drawn.svg;
  },
}));
afterEach(() => {
  cleanup();
  drawn.calls = 0;
});

const X = "https://evil.invalid/x";

describe("text that could load something", () => {
  it.each([
    ["an image node", `flowchart LR\n  A@{ img: "${X}" }`],
    ["a quoted image key", `flowchart LR\n  A@{ "img" : "${X}" }`],
    ["a style address", `flowchart LR\n  A\n  classDef a fill:url(${X})`],
    ["an escaped style address", `flowchart LR\n  A\n  style A fill:u\\72l(${X})`],
    ["an escaped image key", `flowchart LR\n  A@{ label: "}", "\\x69mg": "${X}" }`],
    ["a sequence icon", `sequenceDiagram\n  participant A\n  properties A: {"icon": "${X}"}`],
    ["an HTML image", `flowchart LR\n  A["<img src='${X}'>"]`],
    ["a settings block", `%%{init: {"themeCSS": "x"}}%%\nflowchart LR\n  A`],
    ["front matter", `---\nconfig:\n  theme: dark\n---\nflowchart LR\n  A`],
  ])("%s is never given to Mermaid", async (_name, source) => {
    expect(mayLoadRemote(source)).toBe(true);
    render(<MermaidPreview source={source} />);
    expect(await screen.findByText(/could load content from another site/)).toBeInTheDocument();
    expect(drawn.calls).toBe(0);
  });

  it.each([
    "sequenceDiagram\n  Alice->>Bob: See https://example.invalid/x (image attached)",
    'flowchart BT\n  %% sebenza:kind activity\n  a("«action» Upload image #35;1 100#37;")\n  %% sebenza:element a {"properties":["load: 5\\u0025"]}',
    'flowchart LR\n  A["image: nginx\\nurl (internal)"] --> B',
    'flowchart LR\n  A["one\\ntwo"] --> B@{ shape: rect, label: "Store" }',
    "gantt\n  title Plan\n  section S\n  Task :a1, 2026-01-01, 3d",
  ])("an ordinary diagram is drawn", (source) => expect(mayLoadRemote(source)).toBe(false));
});

describe("a drawing that refers outside itself", () => {
  it.each([
    `<svg><image href="${X}"></image></svg>`,
    `<svg><image xlink:href="//evil.invalid/x"></image></svg>`,
    `<svg><style>.a{background:url("${X}")}</style></svg>`,
    `<svg><style>@import "${X}";</style></svg>`,
    `<svg><rect style="fill:u&#114;l(${X})"></rect></svg>`,
    `<svg><rect fill="url( '${X}')"></rect></svg>`,
  ])("%s", async (svg) => {
    expect(refersOutside(svg)).toBe(true);
    drawn.svg = svg;
    const { container } = render(<MermaidPreview source="flowchart LR\n  A" />);
    await screen.findByText(/could load content from another site/);
    expect(container.querySelector("svg, image")).toBeNull();
  });

  it("allows references inside the drawing, and links", () => {
    expect(refersOutside(`<svg><image href="data:image/png;base64,AA=="></image><path marker-end="url(#arrow)"/><use href="#n"/><a href="${X}">x</a><style>.a{fill:url('#g')}</style></svg>`)).toBe(false);
  });
});

it("never reads a diagram as Markdown", async () => {
  drawn.svg = "";
  const { container } = render(<MermaidPreview source={`sequenceDiagram\n\`\`\`\n![x](${X})\n<img src="${X}">`} />);
  await waitFor(() => expect(container.querySelector("pre")).toHaveTextContent(X));
  expect(container.querySelector("img")).toBeNull();
});
