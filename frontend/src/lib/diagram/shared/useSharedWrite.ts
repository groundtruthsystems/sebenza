import { useState } from "react";
import { SharedDiagramRefused, type SharedDiagramRefusal } from "../../api";
import { describeFailure, type Failure } from "../bpmn/refusals";

type Write<T> = (confirmSensitive: boolean) => Promise<T>;

/** `refusal` naming every place with a hit, not only the first. */
function withEveryLocation(refusal: SharedDiagramRefusal): SharedDiagramRefusal {
  const all = (key: "category" | "location") => [...new Set((refusal.findings ?? []).map((f) => f[key]))].join(", ");
  return { ...refusal, category: all("category") || refusal.category, location: all("location") || refusal.location };
}

/**
 * Send shared-diagram writes, holding a sensitive-content refusal for the
 * operator to confirm or cancel. `send` and `confirm` resolve to the result, or
 * to null when the write was refused, failed, or waits for confirmation.
 */
export function useSharedWrite<T>() {
  const [pending, setPending] = useState<{ write: Write<T>; refusal: SharedDiagramRefusal } | null>(null);
  const [refusal, setRefusal] = useState<SharedDiagramRefusal | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [busy, setBusy] = useState(false);

  const clear = () => {
    setPending(null);
    setRefusal(null);
    setFailure(null);
  };

  const refused = (err: unknown, write: Write<T>, confirmed: boolean) => {
    const why = err instanceof SharedDiagramRefused ? err.refusal : null;
    if (why?.code === "sensitive_content" && !confirmed) {
      setPending({ write, refusal: withEveryLocation(why) });
      return;
    }
    // A failed sign-in keeps the question open, so it can be tried again.
    if (why) setPending(null);
    setRefusal(why);
    setFailure(describeFailure(err));
  };

  const run = async (write: Write<T>, confirmed: boolean): Promise<{ value: T } | null> => {
    setBusy(true);
    setRefusal(null);
    setFailure(null);
    try {
      const value = await write(confirmed);
      setPending(null);
      return { value };
    } catch (err) {
      refused(err, write, confirmed);
      return null;
    } finally {
      setBusy(false);
    }
  };

  return {
    pending,
    /** The daemon's last refusal, with the diagram a stale one names. */
    refusal,
    failure,
    busy,
    send: (write: Write<T>) => {
      setPending(null);
      return run(write, false);
    },
    confirm: () => (pending ? run(pending.write, true) : Promise.resolve(null)),
    clear,
  };
}

export type SharedWrite<T> = ReturnType<typeof useSharedWrite<T>>;
