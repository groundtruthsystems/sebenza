// Deleted notes (UC-03a, TS-71): the list needs the operator token, and
// without an operator session the panel says why instead of asking.
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import DeletedNotes from "./DeletedNotes";
import { fakeDaemon, resetFakeDaemon } from "./testHarness";
import { OPERATOR_REQUIRED_MESSAGE } from "../../operator";

afterEach(() => {
  cleanup();
  resetFakeDaemon();
});

const DELETED = [{ note_id: "dg1", generation: 0, title: "Flow", deleted_at: "2026-12-11T10:00:00Z" }];

describe("DeletedNotes (TS-71)", () => {
  it("lists the deleted notes with the operator token", async () => {
    const calls = fakeDaemon(() => ({ status: 200, body: DELETED }));
    render(<DeletedNotes draftId="01D" onclose={() => {}} />);
    expect(await screen.findByText(/Flow/)).toBeInTheDocument();
    expect(calls.map((c) => [c.url, c.headers.authorization])).toEqual([
      ["/api/inbox/01D/deleted-notes", "Bearer op-token"],
    ]);
  });

  it("explains that the list needs the operator, without asking the daemon", async () => {
    const calls = fakeDaemon(() => ({ status: 200, body: DELETED }), { operator: false });
    render(<DeletedNotes draftId="01D" onclose={() => {}} />);
    expect(await screen.findByText(OPERATOR_REQUIRED_MESSAGE)).toBeInTheDocument();
    expect(calls).toEqual([]);
  });
});
