import { describe, expect, it } from "vitest";
import { age, lockText } from "./lockText";
import { othersLock, remote } from "./remoteTestSpace";

const NOW = Date.parse("2026-12-29T12:00:00Z");

describe("lock age", () => {
  it.each([
    ["2026-12-29T11:59:30Z", "under a minute ago"],
    ["2026-12-29T11:15:00Z", "45 min ago"],
    ["2026-12-28T10:30:00Z", "25 h 30 min ago"],
    ["2026-12-20T12:00:00Z", "9 days ago"],
    ["2026-12-29T13:00:00Z", "started in the future by this clock"],
    ["nonsense", "age unknown"],
    [undefined, "age unknown"],
  ])("of %s is %s", (started, text) => expect(age(started, NOW)).toBe(text));
});

describe("lock text", () => {
  it("is empty for an unlocked diagram", () => expect(lockText(remote())).toBeNull());

  it("strips misleading characters from the holder", () => {
    expect(lockText(remote({ ...othersLock(), lockHolder: "Tha\u202endi\u200b" }))).toContain("Locked by Thandi since");
  });

  it("still names a lock without holder or start", () => {
    const text = lockText(remote({ lockState: "locked", lockId: "x" }));
    expect(text).toBe("Locked by someone unknown since an unknown time (age unknown)");
  });
});
