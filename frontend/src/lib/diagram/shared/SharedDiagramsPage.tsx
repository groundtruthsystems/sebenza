import { useEffect, useState } from "react";
import NavRail from "../../NavRail";
import { fetchProjects } from "../../api";
import type { Place } from "./DiagramsFrame";
import LocalDiagrams from "./LocalDiagrams";
import RemoteDiagrams from "./RemoteDiagrams";
import { useRemoteStatus } from "./useSharedDiagrams";

/** `/inbox/diagrams`: the shared diagrams, on this machine or, when a bucket
 *  is set, the team's remote ones. */
export default function SharedDiagramsPage() {
  const status = useRemoteStatus();
  const [place, setPlace] = useState<Place>("local");
  const projectBase = useProjectBase();
  // An older daemon has no such route, so a failure means there is no choice.
  const offered = status.value?.configured || place === "remote";
  const choice = offered ? { place, onplace: setPlace } : null;
  const { enabled, bucket, space } = status.value ?? {};
  const remote = enabled && bucket && space ? { bucket, space } : null;

  return (
    <div className="h-dvh flex bg-surface text-primary">
      <NavRail active="diagrams" projectBase={projectBase} />
      {/* Kept while remote diagrams are shown: its helper holds what was typed and ticked. */}
      <LocalDiagrams shown={place === "local"} choice={choice} remote={remote} />
      {choice?.place === "remote" && <RemoteDiagrams choice={choice} status={status} />}
    </div>
  );
}

/** As in the inbox: Worktrees points at the first registered project. */
function useProjectBase(): string {
  const [base, setBase] = useState("");
  useEffect(() => {
    void fetchProjects()
      .then((all) => setBase(all[0]?.prefix ? `/${all[0].prefix}` : ""))
      .catch(() => setBase(""));
  }, []);
  return base;
}
