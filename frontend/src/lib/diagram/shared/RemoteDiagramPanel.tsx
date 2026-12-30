import { useState } from "react";
import Btn from "../../Btn";
import {
  deleteRemoteDiagram,
  fetchRemoteDiagram,
  forceUnlockRemoteDiagram,
  lockRemoteDiagram,
  releaseRemoteDiagram,
  type RemoteDiagram,
  type ShownRemoteLock,
} from "../../api";
import FailureNotice from "../bpmn/FailureNotice";
import { TYPE_LABELS } from "./details";
import { Ask, DiagramDetails } from "./DiagramsFrame";
import { lockText } from "./lockText";
import { plainDiagram } from "./plainText";
import { forgetLock, heldToken, keepLock } from "./remoteLocks";
import { isGone } from "./remoteStore";
import SharedPreview from "./SharedPreview";
import { useSharedWrite } from "./useSharedWrite";

const GONE = "The diagram no longer exists.";

/** One remote diagram, read-only, with what its lock allows. */
export default function RemoteDiagramPanel({
  diagram,
  onedit,
  onchanged,
  ongone,
}: {
  diagram: RemoteDiagram;
  /** Edit the diagram as it is now, under the lock of `token`. */
  onedit: (diagram: RemoteDiagram, token: string) => void;
  /** It or its lock is not as shown any more. */
  onchanged: () => void;
  ongone: (message: string) => void;
}) {
  const writer = useSharedWrite<void>();
  const [asking, setAsking] = useState<"delete" | ShownRemoteLock | null>(null);
  const { id } = diagram;
  const shown = plainDiagram(diagram);
  const token = heldToken(diagram);
  const lock = lockText(diagram);

  /** Do `work`, then show how things are; a diagram that is gone is said to be. */
  const act = async (work: () => Promise<unknown>) => {
    setAsking(null);
    const gone = { now: false };
    const done = await writer.send(async () => {
      try {
        await work();
      } catch (err) {
        gone.now = isGone(err);
        if (!gone.now) throw err;
      }
    });
    if (gone.now) {
      forgetLock(id);
      ongone(GONE);
    } else onchanged();
    return done !== null && !gone.now;
  };

  /** Read the diagram again before editing: the lock keeps it that way. */
  const edit = async (held: string) => onedit(await fetchRemoteDiagram(id), held);
  const lockAndEdit = () =>
    act(async () => {
      const acquired = await lockRemoteDiagram(id);
      await keepOrRelease(id, acquired);
      await edit(acquired.token);
    });
  const release = (held: string) =>
    act(async () => {
      await releaseRemoteDiagram(id, held);
      forgetLock(id);
    });
  const remove = (held: string) => {
    setAsking(null);
    void writer
      .send(async () => {
        const result = await deleteRemoteDiagram(id, diagram.revision, held).catch((err: unknown) => {
          if (isGone(err)) return "gone" as const;
          throw err;
        });
        forgetLock(id);
        // `gone` does not say who deleted it.
        ongone(result === "deleted" ? "The diagram was deleted." : GONE);
      })
      .then((done) => done ?? onchanged());
  };

  return (
    <>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <span className="px-1 rounded border border-edge text-muted">{TYPE_LABELS[diagram.type]}</span>
        <h2 className="m-0 flex-1 min-w-32 text-sm font-semibold break-words">{shown.title}</h2>
        {diagram.lockState === "unlocked" && (
          <Btn small disabled={writer.busy} onClick={() => void lockAndEdit()}>
            Lock and edit
          </Btn>
        )}
        {token && asking === null && (
          <>
            <Btn small disabled={writer.busy} onClick={() => void act(() => edit(token))}>
              Edit
            </Btn>
            <Btn small disabled={writer.busy} onClick={() => void release(token)}>
              Release lock
            </Btn>
            <Btn small variant="danger-outline" disabled={writer.busy} onClick={() => setAsking("delete")}>
              Delete
            </Btn>
          </>
        )}
        {token && asking === "delete" && (
          <Ask
            question="Delete it for everyone? Imported copies stay."
            confirm="Confirm delete"
            busy={writer.busy}
            danger
            onconfirm={() => remove(token)}
            oncancel={() => setAsking(null)}
          />
        )}
      </div>
      {lock && (
        <div className="flex flex-wrap items-center gap-2 text-xs">
          <span className="text-warning break-words">{lock}</span>
          {!token &&
            (asking !== null && asking !== "delete" ? (
              <Ask
                question="Remove this lock? Its holder can then no longer save their edits."
                confirm="Confirm force unlock"
                busy={writer.busy}
                danger
                onconfirm={() => void act(() => forceUnlockRemoteDiagram(id, asking))}
                oncancel={() => setAsking(null)}
              />
            ) : (
              <Btn small variant="danger-outline" disabled={writer.busy} onClick={() => setAsking(shownLock(diagram))}>
                Force unlock
              </Btn>
            ))}
        </div>
      )}
      <FailureNotice failure={writer.failure} />
      <DiagramDetails diagram={shown} />
      <SharedPreview diagram={shown} expandable />
    </>
  );
}

/** The lock on the screen, which is the only one a confirmation removes. */
function shownLock(diagram: RemoteDiagram): ShownRemoteLock {
  return diagram.lockId ? { lockId: diagram.lockId } : { lockVersion: diagram.lockVersion };
}

/** Keep the token, or give the lock back: without it nobody could save. */
async function keepOrRelease(id: string, lock: { lockId: string; token: string }): Promise<void> {
  try {
    keepLock(id, lock);
  } catch {
    await releaseRemoteDiagram(id, lock.token);
    throw new Error("This browser could not keep the lock, so it was released again.");
  }
}
