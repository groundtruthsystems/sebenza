// The contract parses what the diagram chat routes send. The daemon's
// `the_page_reads_what_is_sent` compares its answer with the same fixture.
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  allowDiagramChatItem,
  applyDiagramProposal,
  clearDiagramChat,
  DiagramChatRefused,
  fetchDiagramChat,
  ignoreDiagramProposal,
  revokeDiagramChatGrant,
  sendDiagramChatMessage,
} from "../api";
import { fakeDaemon, resetFakeDaemon, type Answer } from "../diagram/bpmn/testHarness";
import { OperatorRequired } from "../operator";
import { DiagramChatSchema } from "./schemas";
import fixture from "./diagramChat.fixture.json";

const [proposal] = fixture.proposals;
const [grant] = fixture.grants;
const ROOT = "/api/diagram-chat";

afterEach(() => {
  resetFakeDaemon();
  vi.restoreAllMocks();
});

describe("diagram chat contract", () => {
  it("parses the conversation, whole and nothing left out", () => {
    expect(DiagramChatSchema.parse(fixture)).toEqual(fixture);
    const turn = { messageId: "m", startedAt: "2026-12-25T00:00:00.000Z", isWaiting: true };
    expect(DiagramChatSchema.parse({ ...fixture, turn }).turn).toEqual(turn);
  });

  it("sends every call, reads included, as the operator", async () => {
    const calls = fakeDaemon((c): Answer => {
      if (c.method === "DELETE") return { status: 204, body: null };
      if (c.method === "GET") return { status: 200, body: fixture };
      if (c.url.endsWith("/messages")) return { status: 202, body: { messageId: "m" } };
      if (c.url.endsWith("/grants")) return { status: 201, body: grant };
      return { status: 200, body: c.url.endsWith("/apply") ? { diagramId: "d", revision: "r" } : proposal };
    });
    expect(await fetchDiagramChat()).toEqual(fixture);
    expect(await sendDiagramChatMessage({ text: "Hi", selectedId: "d" })).toEqual({ messageId: "m" });
    await allowDiagramChatItem({ kind: "message", id: null, title: "Your message", revision: "r", provider: "p" });
    await revokeDiagramChatGrant("g");
    expect(await applyDiagramProposal("p1", { bodyHash: "h", approvedChangeIds: ["x"] })).toEqual({ diagramId: "d", revision: "r" });
    expect(await ignoreDiagramProposal("p1")).toEqual(proposal);
    await clearDiagramChat();
    expect(calls.map((c) => [c.method, c.url])).toEqual([
      ["GET", ROOT],
      ["POST", `${ROOT}/messages`],
      ["POST", `${ROOT}/grants`],
      ["DELETE", `${ROOT}/grants/g`],
      ["POST", `${ROOT}/proposals/p1/apply`],
      ["POST", `${ROOT}/proposals/p1/ignore`],
      ["DELETE", ROOT],
    ]);
    for (const c of calls) expect(c.headers.authorization).toBe("Bearer op-token");
    expect(calls[2].body).toEqual({ kind: "message", revision: "r", provider: "p" });
  });

  it("throws the refusal with what it names, and asks for the operator when there is none", async () => {
    fakeDaemon(() => ({ status: 409, body: { error: "no", code: "needs_grant", items: fixture.withheld } }));
    const refused = await sendDiagramChatMessage({ text: "Hi" }).catch((e: unknown) => e);
    expect(refused).toBeInstanceOf(DiagramChatRefused);
    expect((refused as DiagramChatRefused).refusal.items).toEqual(fixture.withheld);
    resetFakeDaemon();
    fakeDaemon(() => ({ status: 200, body: fixture }), { operator: false });
    await expect(fetchDiagramChat()).rejects.toBeInstanceOf(OperatorRequired);
  });
});
