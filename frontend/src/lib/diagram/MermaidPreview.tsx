import { useEffect, useRef, useState } from "react";
import { renderMermaidSvg } from "../inboxMarkdown";
import { mayLoadRemote, refersOutside } from "./remoteContent";

type Drawn = { svg: string } | { problem: string } | null;

const REMOTE = "This diagram is shown as text because it could load content from another site.";

async function draw(source: string): Promise<Drawn> {
  if (mayLoadRemote(source)) return { problem: REMOTE };
  try {
    const svg = await renderMermaidSvg(source);
    if (refersOutside(svg)) return { problem: REMOTE };
    return svg.trim() ? { svg } : { problem: "This diagram could not be drawn here." };
  } catch (err) {
    return { problem: `This diagram could not be drawn: ${err instanceof Error ? err.message : String(err)}` };
  }
}

/**
 * A diagram drawn by Mermaid itself, strict and sanitized. The text is only
 * ever a diagram, never Markdown, so nothing in it can add other content.
 */
export default function MermaidPreview({
  source,
  className = "",
  ondrawn,
}: {
  source: string;
  className?: string;
  /** Told whether `source` could be drawn. */
  ondrawn?: (source: string, isDrawn: boolean) => void;
}) {
  const told = useRef(ondrawn);
  told.current = ondrawn;
  const [drawn, setDrawn] = useState<Drawn>(null);
  useEffect(() => {
    let cancelled = false;
    void draw(source).then((d) => {
      if (cancelled) return;
      setDrawn(d);
      told.current?.(source, d !== null && "svg" in d);
    });
    return () => {
      cancelled = true;
    };
  }, [source]);
  const frame = `overflow-auto inbox-preview md-body ${className}`;
  if (drawn && "svg" in drawn) return <div className={frame} dangerouslySetInnerHTML={{ __html: drawn.svg }} />;
  return (
    <div className={frame}>
      {drawn && (
        <>
          <p className="text-xs text-warning">{drawn.problem}</p>
          <pre className="text-xs whitespace-pre-wrap">{source}</pre>
        </>
      )}
    </div>
  );
}
