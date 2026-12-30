// How a remote diagram's lock is put into words.
import type { RemoteDiagramSummary } from "../../api";
import { plain } from "./plainText";
import { heldToken } from "./remoteLocks";

const MINUTE = 60_000;

/** How long ago `started` was. */
export function age(started: string | undefined, now = Date.now()): string {
  const minutes = Math.floor((now - Date.parse(started ?? "")) / MINUTE);
  if (Number.isNaN(minutes)) return "age unknown";
  if (minutes < 0) return "started in the future by this clock";
  if (minutes < 1) return "under a minute ago";
  if (minutes < 60) return `${minutes} min ago`;
  if (minutes < 48 * 60) return `${Math.floor(minutes / 60)} h ${minutes % 60} min ago`;
  return `${Math.floor(minutes / (24 * 60))} days ago`;
}

/** Who holds a diagram's lock and since when; null when it is unlocked. */
export function lockText(d: RemoteDiagramSummary): string | null {
  if (d.lockState === "unlocked") return null;
  if (d.lockState === "malformed") return "Lock damaged; holder and age unknown";
  if (heldToken(d)) return "You hold the lock in this tab";
  const since = d.lockStartedAt ? new Date(d.lockStartedAt).toLocaleString() : "an unknown time";
  return `Locked by ${plain(d.lockHolder ?? "someone unknown")} since ${since} (${age(d.lockStartedAt)})`;
}
