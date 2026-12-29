import Btn from "../../Btn";
import { allowDiagramChatItem, type WithheldItem } from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import { useChatCall } from "./useDiagramChat";

/** Items that look sensitive, each with its own permission to be sent. */
export default function WithheldItems({
  items,
  onallowed,
}: {
  items: WithheldItem[];
  onallowed: (item: WithheldItem) => void;
}) {
  const call = useChatCall();
  if (items.length === 0) return null;
  const allow = async (item: WithheldItem) => {
    if (await call.run(() => allowDiagramChatItem(item))) onallowed(item);
  };
  return (
    <section aria-label="Not sent" className="flex flex-col gap-1 rounded border border-warning bg-warning/10 px-2 py-1 text-xs">
      <p className="m-0">These look sensitive, so they were not sent to {items[0].provider}.</p>
      <ul className="m-0 p-0 list-none flex flex-col gap-1">
        {items.map((item) => (
          <li key={`${item.kind} ${item.id} ${item.revision}`} className="flex items-center gap-2">
            <span className="flex-1 min-w-0 break-words">
              {item.kind === "message" ? "Your message" : `${item.kind === "diagram" ? "Diagram" : "Component"}: ${item.title}`}
            </span>
            <Btn small type="button" variant="danger-outline" disabled={call.busy} onClick={() => void allow(item)}>
              Allow sending
            </Btn>
          </li>
        ))}
      </ul>
      <p className="m-0 text-[11px] text-muted">
        You allow each item as it is now, for this provider. A change to it ends the permission.
      </p>
      <FailureNotice failure={call.failure} />
    </section>
  );
}
