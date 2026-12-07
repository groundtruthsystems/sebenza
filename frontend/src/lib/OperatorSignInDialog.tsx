import { useState } from "react";
import BaseDialog from "./BaseDialog";
import Btn from "./Btn";
import { clearOperatorToken, operatorToken } from "./operator";

const SESSION_REFUSED =
  "This page could not get an operator session. Open the dashboard on the daemon, or run `sebenza-cli login` and confirm the code in the bar at the top of the dashboard.";

/** Shown when a solution-problem response is refused for lack of an operator
 *  session. Sign in mints the dashboard session and the caller resubmits. */
export default function OperatorSignInDialog({
  onsignedin,
  onclose,
}: {
  /** Runs after a session token is cached. Throw to keep the dialog open. */
  onsignedin: () => Promise<void>;
  onclose: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function signIn(): Promise<void> {
    setBusy(true);
    setError("");
    clearOperatorToken();
    let token: string | null = null;
    try {
      token = await operatorToken();
    } catch {
      token = null;
    }
    if (!token) {
      setError(SESSION_REFUSED);
      setBusy(false);
      return;
    }
    try {
      await onsignedin();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      setBusy(false);
    }
  }

  return (
    <BaseDialog onclose={onclose}>
      <h2 className="text-base mb-2">Sign in as the operator</h2>
      <p className="text-xs text-muted mb-4">
        This response needs the operator. Sign in here and it will be sent again.
      </p>
      {error && (
        <p className="text-[12px] text-danger mb-4 whitespace-pre-wrap" role="alert">
          {error}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Btn type="button" onClick={onclose} disabled={busy}>
          Cancel
        </Btn>
        <Btn type="button" variant="cta" onClick={() => void signIn()} disabled={busy}>
          {busy ? "Signing in…" : "Sign in"}
        </Btn>
      </div>
    </BaseDialog>
  );
}
