import { useCallback, useEffect, useRef, useState } from "react";
import {
  fetchRemoteDiagram,
  fetchRemoteDiagrams,
  fetchRemoteDiagramStatus,
  fetchSharedDiagram,
  fetchSharedDiagrams,
  type SharedDiagram,
  type SharedDiagrams,
} from "../../api";
import {
  RemoteDiagramSchema,
  RemoteDiagramsSchema,
  RemoteDiagramStatusSchema,
  SharedDiagramSchema,
  SharedDiagramsSchema,
} from "../../api-contract";
import { describeFailure, type Failure } from "../bpmn/refusals";

/** Something read from the daemon: not yet, or what it was, or why not. */
export interface Read<T> {
  value: T | null;
  failure: Failure | null;
}

const NOTHING = { value: null, failure: null };

/** Run `read` now, whenever `key` changes and on `reload`; null reads nothing.
 *  Only the newest answer counts, and a value stays up while it is re-read. */
function useRead<T>(key: string | null, read: (key: string) => Promise<T>): Read<T> & { reload: () => void } {
  const [state, setState] = useState<Read<T> & { key: string | null }>({ ...NOTHING, key });
  const latest = useRef(0);

  const reload = useCallback(() => {
    const mine = ++latest.current;
    if (key === null) return;
    read(key)
      .then((value) => ({ value, failure: null }))
      .catch((err: unknown) => ({ value: null, failure: describeFailure(err) }))
      .then((next) => {
        if (mine === latest.current) setState({ ...next, key });
      });
  }, [key, read]);

  useEffect(() => {
    reload();
    return () => {
      latest.current++;
    };
  }, [reload]);

  const { value, failure } = state.key === key ? state : NOTHING;
  return { value, failure, reload };
}

// Parsed, since an older daemon answers any path with the dashboard's HTML.
const readList = async (): Promise<SharedDiagrams> => SharedDiagramsSchema.parse(await fetchSharedDiagrams());
export const readSharedDiagram = async (id: string): Promise<SharedDiagram> => SharedDiagramSchema.parse(await fetchSharedDiagram(id));

/** Every shared diagram, without bodies. */
export const useSharedDiagrams = () => useRead("all", readList);

/** The chosen diagram, whole. */
export const useSharedDiagram = (id: string | null) => useRead(id, readSharedDiagram);

const readStatus = async () => RemoteDiagramStatusSchema.parse(await fetchRemoteDiagramStatus());
const readRemoteList = async () => RemoteDiagramsSchema.parse(await fetchRemoteDiagrams());
const readRemote = async (id: string) => RemoteDiagramSchema.parse(await fetchRemoteDiagram(id));

/** Whether remote diagrams can be used, checked now. */
export const useRemoteStatus = () => useRead("status", readStatus);

/** Every remote diagram, without bodies; nothing unless `enabled`. */
export const useRemoteDiagrams = (enabled: boolean) => useRead(enabled ? "remote" : null, readRemoteList);

/** The chosen remote diagram, whole. */
export const useRemoteDiagram = (id: string | null) => useRead(id, readRemote);
