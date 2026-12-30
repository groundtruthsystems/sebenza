// The remote locks this tab holds. Session storage keeps them over a reload
// and ends with the tab; the token goes nowhere else but a request header.
import type { AcquiredRemoteLock, RemoteDiagramSummary } from "../../api";

const key = (id: string) => `sebenza.remoteLock.${id}`;

/** Keep `lock` for diagram `id`; throws when the browser refuses. */
export function keepLock(id: string, { lockId, token }: AcquiredRemoteLock): void {
  sessionStorage.setItem(key(id), JSON.stringify({ lockId, token }));
}

export function forgetLock(id: string): void {
  sessionStorage.removeItem(key(id));
}

/** The token for `diagram`, if this tab holds the lock it has now. */
export function heldToken(diagram: Pick<RemoteDiagramSummary, "id" | "lockId">): string | null {
  try {
    const kept = JSON.parse(sessionStorage.getItem(key(diagram.id)) ?? "null") as Partial<AcquiredRemoteLock> | null;
    return kept?.token && kept.lockId === diagram.lockId ? kept.token : null;
  } catch {
    return null;
  }
}
