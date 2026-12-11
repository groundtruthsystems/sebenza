import type { Failure } from "./refusals";

/** A refused write or import: what failed, its code, and the detail. */
export default function FailureNotice({ failure }: { failure: Failure | null }) {
  if (!failure) return null;
  return (
    <div role="alert" className="flex flex-col gap-1 rounded border border-danger bg-danger/10 px-2 py-1 text-xs">
      <p className="m-0">
        {failure.text}
        {failure.code && <code className="ml-1 text-muted">({failure.code})</code>}
      </p>
      {failure.detail && failure.detail !== failure.text && <p className="m-0 text-muted">{failure.detail}</p>}
      {failure.reasons.length > 0 && (
        <ul className="m-0 pl-4">
          {failure.reasons.map((r, i) => (
            <li key={i}>{r}</li>
          ))}
        </ul>
      )}
    </div>
  );
}
