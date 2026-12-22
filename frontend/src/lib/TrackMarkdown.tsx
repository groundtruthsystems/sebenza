import { useEffect, useState } from "react";
import { renderDraftMarkdown } from "./inboxMarkdown";
import type { TrackFileFetcher } from "./types";
import { errorMessage } from "./utils";

export default function TrackMarkdown({
  fetchFile,
  path,
  version = 0,
}: {
  fetchFile: TrackFileFetcher;
  path: string;
  /** Bump to re-read the file, e.g. after a save. */
  version?: number;
}) {
  const [html, setHtml] = useState("");
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError("");

    void (async () => {
      try {
        const res = await fetchFile(path);
        // Track files are written by worktree agents and shown in solution
        // workspaces, so they get the inbox's sanitiser and strict mermaid.
        const out = await renderDraftMarkdown(res.content);
        if (!cancelled) setHtml(out);
      } catch (err: unknown) {
        if (!cancelled) setError(errorMessage(err));
      } finally {
        if (!cancelled) setLoading(false);
      }
    })();

    return () => {
      cancelled = true;
    };
  }, [fetchFile, path, version]);

  if (loading) return <div className="text-sm text-muted py-8 text-center">Loading…</div>;
  if (error) return <div className="text-sm text-danger py-8 text-center">{error}</div>;
  return <div className="md-body" dangerouslySetInnerHTML={{ __html: html }} />;
}
