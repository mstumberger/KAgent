// A key, a token or a password (ui-settings.md section 27). The typed value lives here only: never in the store, a log,
// an address or an error text, and no part of a stored secret is ever shown. It is emptied only after a save that worked.
import { useState } from "react";
import { useRowNames } from "../rowNames";
import { Confirm } from "../ui";

export default function SecretField({ what, stored, placeholder, ariaLabel, onSave, onRemove, removeBody }: {
  what: "key" | "token" | "password";
  stored: boolean;
  placeholder?: string;
  ariaLabel: string;
  onSave: (v: string) => Promise<boolean>;
  onRemove?: () => Promise<boolean>;
  removeBody?: string;
}) {
  const { hintId } = useRowNames();
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);
  const [asking, setAsking] = useState(false);
  // A password is sent as typed; a pasted key or token loses the blanks around it.
  const typed = what === "password" ? value : value.trim();

  const run = async (action: () => Promise<boolean>, done: () => void) => {
    setBusy(true);
    // The caller says why it failed (the page header). Nothing of the value goes anywhere from here.
    const ok = await action().catch(() => false);
    setBusy(false);
    if (ok) done();
  };
  const save = () => {
    if (typed && !busy) void run(() => onSave(typed), () => setValue(""));
  };

  return (
    <div className="ui-secret">
      <input
        type="password"
        autoComplete="off"
        spellCheck={false}
        value={value}
        placeholder={placeholder ?? (stored ? "Saved: enter a new one to replace it" : "")}
        aria-label={ariaLabel}
        aria-describedby={hintId}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key !== "Enter") return;
          // Enter saves the secret, not the form around it.
          e.preventDefault();
          save();
        }}
      />
      <button type="button" disabled={!typed || busy} onClick={save}>
        {stored ? `Replace ${what}` : `Save ${what}`}
      </button>
      {stored && onRemove && (
        <button type="button" className="danger" disabled={busy} onClick={() => setAsking(true)}>
          Remove {what}
        </button>
      )}
      {asking && onRemove && (
        <Confirm
          title={`Remove the ${what}?`}
          body={removeBody ?? `The saved ${what} is deleted. What uses it stops working until you save a new one.`}
          confirmLabel={`Remove ${what}`}
          danger
          onCancel={() => setAsking(false)}
          onConfirm={() => {
            setAsking(false);
            void run(onRemove, () => setValue(""));
          }}
        />
      )}
    </div>
  );
}
