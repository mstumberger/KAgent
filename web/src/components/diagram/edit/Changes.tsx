// The list of changes to confirm after "Done" (diagrams.md section 13.4). All of it is set as text.
import { useEffect, useRef } from "react";
import ChangeList from "../ChangeList";
import type { Change } from "./diff";

interface Props {
  changes: Change[];
  /** What the daemon answered when it refused. */
  failed: string;
  busy: boolean;
  onSend: () => void;
  onKeep: () => void;
  onCancel: () => void;
}

export default function Changes({ changes, failed, busy, onSend, onKeep, onCancel }: Props) {
  const keep = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    keep.current?.focus();
  }, []);
  return (
    <div className="dg-confirm">
      <div className="dg-confirm-box" role="alertdialog" aria-label="Changes to make">
        <h3>Changes to make</h3>
        <ChangeList changes={changes} />
        {failed && (
          <p className="dg-confirm-failed" role="alert">
            {failed}
          </p>
        )}
        <div className="dg-confirm-buttons">
          <button type="button" className="primary" data-edit="send" disabled={busy} onClick={onSend}>
            Make these changes
          </button>
          <button type="button" ref={keep} data-edit="keep" onClick={onKeep}>
            Keep editing
          </button>
          <button type="button" data-edit="discard" onClick={onCancel}>
            Cancel
          </button>
        </div>
      </div>
    </div>
  );
}
