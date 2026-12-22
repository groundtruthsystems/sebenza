import { describe, expect, it, vi } from "vitest";
import { render, waitFor } from "@testing-library/react";
import TrackMarkdown from "./TrackMarkdown";

// TS-26: a solution workspace shows track files a worktree agent wrote, so
// they get the inbox's sanitiser: no script, no handler, no javascript: link.
describe("TrackMarkdown", () => {
  it("renders a hostile track file inert", async () => {
    const hostile = [
      "# Plan",
      "",
      '<script>window.__track_pwned = 1</script>',
      '<img src=x onerror="window.__track_pwned = 1">',
      '<a href="javascript:window.__track_pwned=1">go</a>',
      "[md link](javascript:window.__track_pwned=1)",
      "",
      "kept text",
    ].join("\n");
    const fetchFile = vi.fn(async (path: string) => ({ path, content: hostile }));
    const { container } = render(<TrackMarkdown fetchFile={fetchFile} path="./tracks/t/plan.md" />);
    await waitFor(() => expect(container.textContent).toContain("kept text"));
    expect(container.querySelector("script, [onerror], [onclick]")).toBeNull();
    const links = [...container.querySelectorAll("[href], [src]")];
    expect(links.some((el) => /javascript:/i.test(el.getAttribute("href") ?? el.getAttribute("src") ?? ""))).toBe(false);
    expect((window as unknown as { __track_pwned?: number }).__track_pwned).toBeUndefined();
  });
});
