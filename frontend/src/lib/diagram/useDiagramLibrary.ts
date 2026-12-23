import { useEffect, useSyncExternalStore } from "react";
import { fetchDiagramLibrary, type DiagramLibrary } from "../api";
import { DiagramLibrarySchema } from "../api-contract";

/** The library as last read, shared by every diagram on the page. */
interface LibraryState {
  /** Null until it loads, and again when a reload fails: old answers mark nothing. */
  library: DiagramLibrary | null;
  failed: boolean;
}

const EMPTY: LibraryState = { library: null, failed: false };
let state = EMPTY;
/** Only the newest request may answer; an older one can predate a write. */
let latest = 0;
let loading: Promise<void> | null = null;
const listeners = new Set<() => void>();

function publish(next: LibraryState): void {
  state = next;
  listeners.forEach((l) => l());
}

async function load(): Promise<void> {
  const mine = ++latest;
  let next: LibraryState;
  try {
    next = { library: DiagramLibrarySchema.parse(await fetchDiagramLibrary()), failed: false };
  } catch {
    next = { library: null, failed: true };
  }
  if (mine !== latest) return;
  loading = null;
  publish(next);
}

/** Read the library again, after a write or on request. */
export function reloadDiagramLibrary(): Promise<void> {
  loading = load();
  return loading;
}

/** Forget it (tests). */
export function resetDiagramLibrary(): void {
  latest++;
  loading = null;
  publish(EMPTY);
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The shared library, read when a diagram that uses it opens. */
export function useDiagramLibrary(active: boolean): LibraryState {
  const now = useSyncExternalStore(subscribe, () => state);
  useEffect(() => {
    // Diagrams opening together share one request.
    if (active && !loading) void reloadDiagramLibrary();
  }, [active]);
  return active ? now : EMPTY;
}
