import { describe, expect, it } from "vitest";
import { copyTitle, detailsOf, matching, tagsOf } from "./details";
import { shared } from "./testSpace";

describe("shared diagram details", () => {
  it("TS-13 cuts a duplicate's title to 120 characters, counted as the daemon does", () => {
    expect(copyTitle("Dispatch")).toBe("Dispatch (copy)");
    for (const long of ["x".repeat(120), "🚚".repeat(120)]) {
      const copy = copyTitle(long);
      expect([...copy]).toHaveLength(120);
      expect(copy.endsWith(" (copy)")).toBe(true);
      expect(copy.isWellFormed?.() ?? true).toBe(true);
    }
  });

  it("splits typed tags, and leaves untouched ones as stored", () => {
    const stored = shared({ tags: ["a, b", "c"] });
    expect(tagsOf(detailsOf(stored), stored)).toEqual(["a, b", "c"]);
    expect(tagsOf({ description: "", tags: " x, ,y " }, stored)).toEqual(["x", "y"]);
  });

  it("TS-07 finds by title, description or tag, and by type", () => {
    const all = [
      shared({ title: "Returns", type: "diagram", tags: ["Clinic"], description: "" }),
      shared({ title: "Dispatch", description: "Van routes", tags: [] }),
    ];
    const titles = (search: string, type: "all" | "uml" | "diagram" = "all") => matching(all, search, type).map((d) => d.title);
    expect(titles("")).toEqual(["Dispatch", "Returns"]);
    expect(titles("clinic")).toEqual(["Returns"]);
    expect(titles("routes van")).toEqual(["Dispatch"]);
    expect(titles("", "diagram")).toEqual(["Returns"]);
    expect(titles("van", "diagram")).toEqual([]);
  });
});
