import { useState } from "react";
import { LibraryRefused, type LibraryRefusal } from "../api";
import { describeFailure, type Failure } from "./bpmn/refusals";
import { reloadDiagramLibrary } from "./useDiagramLibrary";

type Write<T> = (confirmSensitive: boolean) => Promise<T>;

/**
 * Send library writes, holding a sensitive-content refusal for the operator to
 * confirm or cancel. `send` and `confirm` resolve to the result, or to null
 * when the write was refused, failed, or waits for confirmation. The shared
 * list is read again after a write, and after a refusal that shows it is old.
 */
export function useLibraryWrite<T>() {
  const [pending, setPending] = useState<{ write: Write<T>; refusal: LibraryRefusal } | null>(null);
  const [refusal, setRefusal] = useState<LibraryRefusal | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [busy, setBusy] = useState(false);

  const clear = () => {
    setPending(null);
    setRefusal(null);
    setFailure(null);
  };

  const refused = (err: unknown, write: Write<T>, confirmed: boolean) => {
    const why = err instanceof LibraryRefused ? err.refusal : null;
    if (why?.code === "sensitive_content" && !confirmed) {
      setPending({ write, refusal: why });
      return;
    }
    setPending(null);
    setRefusal(why);
    setFailure(describeFailure(err));
    if (why?.code === "stale_revision" || why?.code === "component_not_found" || why?.code === "name_taken") void reloadDiagramLibrary();
  };

  const run = async (write: Write<T>, confirmed: boolean): Promise<{ value: T } | null> => {
    setBusy(true);
    setRefusal(null);
    setFailure(null);
    try {
      const value = await write(confirmed);
      setPending(null);
      await reloadDiagramLibrary();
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
    /** The daemon's last refusal, with the entry it names. */
    refusal,
    failure,
    busy,
    send: (write: Write<T>) => run(write, false),
    confirm: () => (pending ? run(pending.write, true) : Promise.resolve(null)),
    clear,
  };
}

export type LibraryWrite<T> = ReturnType<typeof useLibraryWrite<T>>;
