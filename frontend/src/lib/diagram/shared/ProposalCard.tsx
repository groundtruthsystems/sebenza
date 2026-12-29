import { useEffect, useState, type ReactNode } from "react";
import Btn from "../../Btn";
import { applyDiagramProposal, DiagramChatRefused, ignoreDiagramProposal, type ApplyInput, type DiagramProposal } from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import { TYPE_LABELS } from "./details";
import SharedPreview from "./SharedPreview";
import { useChatCall } from "./useDiagramChat";

type Part = DiagramProposal["parts"][number];

const STATES: Record<Exclude<DiagramProposal["state"], "pending">, string> = {
  applying: "Being saved",
  applied: "Applied",
  ignored: "Ignored",
  refused: "Refused",
  stale: "Out of date",
};
const ACTIONS: Record<Part["action"], string> = { added: "Adds", changed: "Changes", removed: "Removes" };

const isShown = (type: string): type is keyof typeof TYPE_LABELS => type in TYPE_LABELS;

export interface ProposalCardProps {
  proposal: DiagramProposal;
  /** The open editor has unsaved changes to this diagram. */
  isUnsaved: boolean;
  onapplied: (diagramId: string) => void;
  /** It is not as shown any more. */
  onchanged: () => void;
  onopen: (diagramId: string) => void;
}

/** One proposal: what it would change, how it would look, and the decision. */
export default function ProposalCard(props: ProposalCardProps) {
  const { proposal, onopen } = props;
  const name = proposal.title || "A diagram";
  const applied = proposal.state === "applied" ? proposal.diagramId : null;
  return (
    <article aria-label={`Proposal: ${name}`} className="flex flex-col gap-2 rounded border border-edge p-2 text-xs">
      <div className="flex flex-wrap items-center gap-2">
        {isShown(proposal.type) && <span className="px-1 rounded border border-edge text-muted">{TYPE_LABELS[proposal.type]}</span>}
        <h3 className="m-0 flex-1 min-w-24 text-xs font-semibold break-words">
          {proposal.isNew ? "New diagram" : "Change to"}: {name}
        </h3>
        {proposal.state !== "pending" && <span className="text-muted">{STATES[proposal.state]}</span>}
        {applied && (
          <Btn small onClick={() => onopen(applied)}>
            Show
          </Btn>
        )}
      </div>
      {proposal.reason && <p className="m-0 whitespace-pre-wrap break-words text-warning">{proposal.reason}</p>}
      {proposal.state === "pending" && proposal.body !== null && isShown(proposal.type) && (
        <Decision key={proposal.bodyHash} {...props} body={proposal.body} type={proposal.type} />
      )}
    </article>
  );
}

interface Ready {
  body: string;
  positions?: ApplyInput["positions"];
}

/** The body to preview, with the layout the page makes for one without. */
function useLaidOut(body: string, needsLayout: boolean): { ready: Ready | null; problem: string | null } {
  const [made, setMade] = useState<Ready | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    if (!needsLayout) return;
    let live = true;
    // Loaded when it is needed: it brings the whole BPMN library along.
    import("../bpmn/staging")
      .then(async ({ layout, positionsOf }) => {
        const drawn = await layout(body);
        const positions = await positionsOf(drawn);
        if (live) setMade({ body: drawn, positions });
      })
      .catch((err: unknown) => {
        if (live) setProblem(err instanceof Error ? err.message : String(err));
      });
    return () => {
      live = false;
    };
  }, [body, needsLayout]);
  return { ready: needsLayout ? made : { body }, problem };
}

function Decision({
  proposal,
  body,
  type,
  isUnsaved,
  onapplied,
  onchanged,
}: ProposalCardProps & { body: string; type: keyof typeof TYPE_LABELS }) {
  const { ready, problem } = useLaidOut(body, proposal.needsLayout);
  const [drawn, setDrawn] = useState<{ body: string; isDrawn: boolean } | null>(null);
  const [ticked, setTicked] = useState<string[]>([]);
  const [unrequestedOk, setUnrequestedOk] = useState(false);
  const [sensitiveOk, setSensitiveOk] = useState(false);
  const [sensitiveKinds, setSensitiveKinds] = useState(proposal.sensitive);
  const call = useChatCall();

  const preview = drawn && drawn.body === ready?.body ? drawn.isDrawn : null;
  const unticked = proposal.parts.filter((p) => p.needsApproval && !ticked.includes(p.id)).length;

  const reasons = [
    isUnsaved && "Save or discard your changes to this diagram first.",
    problem && `This diagram could not be laid out: ${problem}`,
    preview === false && "The preview could not be drawn, so you cannot see what would be saved.",
    !problem && preview === null && "The preview is not ready yet.",
    unticked > 0 && `${unticked} ${unticked === 1 ? "change is" : "changes are"} not ticked.`,
    proposal.isUnrequested && !unrequestedOk && "Confirm that this diagram may be changed.",
    sensitiveKinds.length > 0 && !sensitiveOk && "Confirm that the sensitive text may be saved.",
  ];
  const reason = reasons.find((r) => typeof r === "string") ?? null;

  const refused = (err: unknown) => {
    if (!(err instanceof DiagramChatRefused)) return;
    const { code, findings } = err.refusal;
    if (code === "sensitive_content") setSensitiveKinds([...new Set((findings ?? []).map((f) => f.kind))]);
    else onchanged();
  };
  const apply = async () => {
    const done = await call.run(
      () =>
        applyDiagramProposal(proposal.id, {
          bodyHash: proposal.bodyHash,
          approvedChangeIds: ticked,
          confirmSensitive: sensitiveOk,
          confirmUnrequested: unrequestedOk,
          positions: ready?.positions,
        }),
      refused,
    );
    if (done) onapplied(done.value.diagramId);
  };
  const ignore = async () => {
    await call.run(() => ignoreDiagramProposal(proposal.id));
    onchanged();
  };

  return (
    <>
      {ready && (
        <SharedPreview
          diagram={{ type, title: `${proposal.title} (proposed)`, body: ready.body }}
          expandable
          ondrawn={(shown, isDrawn) => setDrawn({ body: shown, isDrawn })}
        />
      )}
      <Parts
        parts={proposal.parts}
        ticked={ticked}
        ontick={(id) => setTicked((all) => (all.includes(id) ? all.filter((t) => t !== id) : [...all, id]))}
      />
      {proposal.isUnrequested && (
        <Consent checked={unrequestedOk} onchange={setUnrequestedOk}>
          You did not pick this diagram. Change {proposal.title} anyway
        </Consent>
      )}
      {sensitiveKinds.length > 0 && (
        <Consent checked={sensitiveOk} onchange={setSensitiveOk}>
          This looks like it holds sensitive text ({sensitiveKinds.join(", ")}). Save it anyway
        </Consent>
      )}
      <FailureNotice failure={call.failure} />
      <div className="flex items-center gap-2">
        <span role="status" className="flex-1 text-[11px] text-muted">
          {reason}
        </span>
        <Btn small disabled={call.busy} onClick={() => void ignore()}>
          Ignore
        </Btn>
        <Btn small variant="cta" disabled={call.busy || reason !== null} onClick={() => void apply()}>
          Apply
        </Btn>
      </div>
    </>
  );
}

function Consent({
  checked,
  onchange,
  children,
}: {
  checked: boolean;
  onchange: (checked: boolean) => void;
  children: ReactNode;
}) {
  return (
    <label className="flex items-start gap-2 text-warning break-words">
      <input type="checkbox" checked={checked} onChange={(e) => onchange(e.currentTarget.checked)} />
      <span className="min-w-0">{children}</span>
    </label>
  );
}

function Parts({ parts, ticked, ontick }: { parts: Part[]; ticked: string[]; ontick: (id: string) => void }) {
  if (parts.length === 0) return null;
  return (
    <ul aria-label="What it changes" className="m-0 p-0 list-none flex flex-col gap-1">
      {parts.map((part) => {
        const text = `${ACTIONS[part.action]} ${part.name}`;
        return (
          <li key={part.id} className="break-words">
            {part.needsApproval ? (
              <label className="flex items-start gap-2">
                <input type="checkbox" checked={ticked.includes(part.id)} onChange={() => ontick(part.id)} />
                <span className="min-w-0">{text}</span>
              </label>
            ) : (
              <span>{text}</span>
            )}
            <PartText label="Before" text={part.before} />
            <PartText label="After" text={part.after} />
          </li>
        );
      })}
    </ul>
  );
}

function PartText({ label, text }: { label: string; text: string | undefined }) {
  if (text === undefined) return null;
  return (
    <div className="ml-5 flex gap-1 text-[11px]">
      <span className="shrink-0 text-muted">{label}:</span>
      <pre className="m-0 min-w-0 max-h-24 overflow-auto whitespace-pre-wrap break-all">{text}</pre>
    </div>
  );
}
