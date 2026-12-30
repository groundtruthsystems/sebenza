import { useState } from "react";
import Btn from "../../Btn";
import { copyDiagramToRemote, type RemoteDiagram } from "../../api";
import { Ask } from "./DiagramsFrame";
import { REMOTE_CONSEQUENCE } from "./RemoteDiagrams";
import { useSharedWrite } from "./useSharedWrite";
import WriteNotices from "./WriteNotices";

/** The bucket a copy goes to, as the user is shown it. */
export interface RemoteDestination {
  bucket: string;
  space: string;
}

/** Copies a local diagram to the bucket it names. */
export default function CopyToRemote({ id, bucket, space }: RemoteDestination & { id: string }) {
  const [asking, setAsking] = useState(false);
  const [copy, setCopy] = useState<RemoteDiagram | null>(null);
  const writer = useSharedWrite<RemoteDiagram>();

  const settle = (out: { value: RemoteDiagram } | null) => out && setCopy(out.value);
  const send = async () => {
    setAsking(false);
    settle(await writer.send((confirmSensitive) => copyDiagramToRemote(id, space, confirmSensitive)));
  };

  return (
    <>
      <div className="flex flex-wrap items-center gap-2 text-xs">
        {asking ? (
          <Ask
            question={`Copy it to the bucket ${bucket}, for everyone with access?`}
            confirm="Confirm copy"
            busy={writer.busy}
            onconfirm={() => void send()}
            oncancel={() => setAsking(false)}
          />
        ) : (
          <Btn
            small
            disabled={writer.busy}
            onClick={() => {
              setCopy(null);
              writer.clear();
              setAsking(true);
            }}
          >
            Copy to remote
          </Btn>
        )}
        {copy && (
          <span role="status">
            Copied to {bucket} as {copy.id}. This one stays as it is.
          </span>
        )}
      </div>
      <WriteNotices
        writer={writer}
        consequence={REMOTE_CONSEQUENCE}
        onconfirm={() => void writer.confirm().then(settle)}
      />
    </>
  );
}
