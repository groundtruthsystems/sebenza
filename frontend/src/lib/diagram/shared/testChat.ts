/** Test-only: the diagram chat routes, over a conversation held in memory. */
import type { DiagramChat, DiagramProposal } from "../../api";
import type { Answer, Call } from "../bpmn/testHarness";
import { UML_BODY } from "./testSpace";

const ROOT = "/api/diagram-chat";
export const PROVIDER = "claude at api.anthropic.com:443";
const AT = "2026-12-25T00:00:00.000Z";

type Message = DiagramChat["messages"][number];
export type Part = DiagramProposal["parts"][number];

export function message(id: string, text: string, fields: Partial<Message> = {}): Message {
  return {
    id,
    author: "helper",
    text,
    createdAt: AT,
    provider: PROVIDER,
    grantsUsed: [],
    selectedId: null,
    targetIds: [],
    componentIds: [],
    allowChanges: null,
    ...fields,
  };
}

export function part(id: string, fields: Partial<Part> = {}): Part {
  return { id, action: "changed", kind: "line", name: `line ${id}`, before: "old", after: "new", needsApproval: true, ...fields };
}

export function proposal(fields: Partial<DiagramProposal> = {}): DiagramProposal {
  return {
    id: "p1",
    messageId: "m1",
    diagramId: "d1",
    isNew: false,
    title: "Dispatch",
    type: "uml",
    state: "pending",
    reason: null,
    createdAt: AT,
    body: UML_BODY.replace("Van", "Truck"),
    bodyHash: "h1",
    parts: [part("a")],
    isUnrequested: false,
    needsLayout: false,
    sensitive: [],
    ...fields,
  };
}

/** Answers the chat routes from `state.chat`, which a test may change. */
export function fakeChat(start: Partial<DiagramChat> = {}) {
  const state = {
    chat: {
      messages: [],
      proposals: [],
      turn: null,
      provider: PROVIDER,
      providerProblem: null,
      withheld: [],
      grants: [],
      ...start,
    } as DiagramChat,
  };
  const decide = (id: string, decided: DiagramProposal["state"]) => {
    const { proposals } = state.chat;
    const next = proposals.map((p) => (p.id === id ? { ...p, state: decided, body: null, parts: [] } : p));
    state.chat = { ...state.chat, proposals: next };
    return next.find((p) => p.id === id)!;
  };
  const answer = (call: Call): Answer | undefined => {
    if (!call.url.startsWith(ROOT)) return undefined;
    const [, area, id, action] = call.url.slice(ROOT.length).split("/");
    if (call.method === "GET") return { status: 200, body: state.chat };
    if (call.method === "DELETE") {
      if (!area) state.chat = { ...state.chat, messages: [], proposals: [], grants: [], withheld: [] };
      return { status: 204, body: null };
    }
    if (area === "messages") return { status: 202, body: { messageId: "m9" } };
    if (area === "grants") {
      const grant = { itemId: null, ...call.body, id: "g1", createdAt: AT, endedAt: null, endedWhy: null };
      return { status: 201, body: grant };
    }
    const decided = decide(id, action === "apply" ? "applied" : "ignored");
    return { status: 200, body: action === "apply" ? { diagramId: decided.diagramId, revision: "r2" } : decided };
  };
  return { state, answer };
}
