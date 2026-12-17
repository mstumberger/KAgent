// The name of a fork, asked before it is made (fork.md section 1): one field filled with a proposal and selected, Enter
// accepts, Escape or a click outside cancels and nothing is made.
import { useEffect, useRef, useState } from "react";
import Dialog from "../../settings/dialog";
import "./fork.css";

interface Props {
  title: string;
  initial: string;
  confirm: string;
  /** Makes the fork; a refusal is thrown and shown in the dialog, which stays open. */
  onAccept: (name: string) => Promise<void>;
  onCancel: () => void;
}

export default function NameDialog({ title, initial, confirm, onAccept, onCancel }: Props) {
  const [name, setName] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    field.current?.select();
  }, []);
  const line = name.split(/\s+/).filter(Boolean).join(" ");
  const submit = async () => {
    if (!line || busy) return;
    setBusy(true);
    setError("");
    try {
      await onAccept(line);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={title}
      onClose={() => {
        if (!busy) onCancel();
      }}
      footer={
        <>
          <button type="button" onClick={onCancel} disabled={busy}>
            Cancel
          </button>
          <button type="submit" form="fork-name-form" className="primary" disabled={!line || busy} data-testid="fork-confirm">
            {confirm}
          </button>
        </>
      }
    >
      <form
        id="fork-name-form"
        className="fork-name"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <label htmlFor="fork-name-field">Name of the new conversation</label>
        <input id="fork-name-field" ref={field} data-testid="fork-name" maxLength={120} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
        {error && (
          <div className="fork-error" role="alert">
            {error}
          </div>
        )}
      </form>
    </Dialog>
  );
}
