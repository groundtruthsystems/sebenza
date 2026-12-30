import FailureNotice from "../bpmn/FailureNotice";
import SensitiveConfirm from "../bpmn/SensitiveConfirm";
import type { SharedWrite } from "./useSharedWrite";

const CONSEQUENCE =
  "Saving keeps it with the shared diagrams, where it can be imported into any item. Only the operator can confirm.";

/** A shared write waiting for the operator's confirmation, or its failure. */
export default function WriteNotices<T>({
  writer,
  onconfirm,
  consequence = CONSEQUENCE,
}: {
  writer: SharedWrite<T>;
  onconfirm: () => void;
  consequence?: string;
}) {
  if (!writer.pending) return <FailureNotice failure={writer.failure} />;
  return (
    <SensitiveConfirm
      pending={writer.pending}
      failure={writer.failure}
      busy={writer.busy}
      onconfirm={onconfirm}
      oncancel={writer.clear}
      consequence={consequence}
    />
  );
}
