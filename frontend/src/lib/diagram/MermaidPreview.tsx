import { useEffect, useState } from "react";
import { renderDraftMarkdown } from "../inboxMarkdown";
import { fenceText } from "./fences";

/** A diagram drawn by Mermaid itself, through the renderer drafts use: strict and sanitized. */
export default function MermaidPreview({ source, className = "" }: { source: string; className?: string }) {
  const [html, setHtml] = useState("");
  useEffect(() => {
    let cancelled = false;
    void renderDraftMarkdown(fenceText(source)).then((h) => {
      if (!cancelled) setHtml(h);
    });
    return () => {
      cancelled = true;
    };
  }, [source]);
  return <div className={`overflow-auto inbox-preview md-body ${className}`} dangerouslySetInnerHTML={{ __html: html }} />;
}
