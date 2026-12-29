// Where the editors save remote diagrams.
import {
  createRemoteDiagram,
  RemoteDiagramRefused,
  updateRemoteDiagram,
} from "../../api";
import type { DiagramStore } from "./sharedSaving";

/** Saves new diagrams in `space`, the one the user was shown. */
export function newRemoteStore(space: string): DiagramStore {
  return {
    create: (input) => createRemoteDiagram(input, space),
    // Without a lock there is nothing it could replace.
    update: (_id, input) => createRemoteDiagram(input, space),
  };
}

/**
 * Saves over a diagram locked with `token`. When someone deleted it, the
 * edits become a new diagram in the space it was locked in, and
 * `onreplaced` is told.
 */
export function lockedRemoteStore(token: string, onreplaced: () => void): DiagramStore {
  const { create } = newRemoteStore(token.split(".")[0]);
  return {
    create,
    update: async (id, input, against) => {
      try {
        return await updateRemoteDiagram(id, input, against, token);
      } catch (err) {
        if (!isGone(err)) throw err;
      }
      const saved = await create(input).catch((err: unknown) => {
        throw notPushed(id, err);
      });
      onreplaced();
      return saved;
    },
  };
}

export function isGone(err: unknown): boolean {
  return err instanceof RemoteDiagramRefused && err.refusal.code === "diagram_not_found";
}

/** `err`, saying first what became of diagram `id`. */
function notPushed(id: string, err: unknown): unknown {
  if (!(err instanceof RemoteDiagramRefused)) return err;
  const error = `Diagram ${id} was deleted, and your edits are not saved as a new one yet: ${err.refusal.error}`;
  return new RemoteDiagramRefused(err.status, { ...err.refusal, error });
}

