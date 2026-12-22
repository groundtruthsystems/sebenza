import { afterEach, describe, expect, it, vi } from "vitest";
import { act, renderHook } from "@testing-library/react";
import { useDraftEditor, useInboxAgentJobs } from "./useInboxItem";
import { connectInboxAgentStream, fetchInboxDraft, saveInboxDraftBody } from "./api";

vi.mock("./api", () => ({
  saveInboxDraftBody: vi.fn(),
  fetchInboxDraft: vi.fn(),
  connectInboxAgentStream: vi.fn(() => () => {}),
}));

afterEach(() => vi.clearAllMocks());

describe("useDraftEditor", () => {
  it("saves against the loaded hash, then reports a conflict on 409", async () => {
    const setStatus = vi.fn();
    const onSaved = vi.fn();
    vi.mocked(saveInboxDraftBody)
      .mockResolvedValueOnce({ body: "b2", bodyHash: "h2" } as never)
      .mockRejectedValueOnce(new Error("HTTP 409"));
    vi.mocked(fetchInboxDraft).mockResolvedValue({ body: "disk", bodyHash: "h9" } as never);
    const { result } = renderHook(() => useDraftEditor({ id: "I", setStatus, onSaved }));
    act(() => result.current.load({ body: "b1", bodyHash: "h1" }));

    await act(() => result.current.persist("b2"));
    expect(saveInboxDraftBody).toHaveBeenLastCalledWith("I", "h1", "b2");
    expect(onSaved).toHaveBeenCalledTimes(1);

    await act(() => result.current.persist("b3"));
    expect(saveInboxDraftBody).toHaveBeenLastCalledWith("I", "h2", "b3");
    expect(result.current.conflict).toEqual({ theirs: "disk", theirHash: "h9" });
    act(() => result.current.takeTheirs());
    expect(result.current.body).toBe("disk");
    expect(result.current.conflict).toBeNull();
  });
});

describe("useInboxAgentJobs", () => {
  it("follows one item's stream and notes a drop", () => {
    const onError = vi.fn();
    const { result, rerender } = renderHook(({ id }) => useInboxAgentJobs(id, onError), {
      initialProps: { id: null as string | null },
    });
    expect(connectInboxAgentStream).not.toHaveBeenCalled();
    rerender({ id: "I" });
    const cb = vi.mocked(connectInboxAgentStream).mock.calls[0][1];
    act(() => cb.onJob({ jobId: "J", status: "succeeded" } as never));
    expect(result.current.lastJob?.jobId).toBe("J");
    expect(result.current.finishedJobs.current.has("J")).toBe(true);
    act(() => cb.onError("down"));
    expect(onError).toHaveBeenCalledWith("down");
    expect(result.current.streamDown).toBe(true);
  });
});
