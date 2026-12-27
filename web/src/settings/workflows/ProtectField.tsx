// The protected paths of a workflow, one pattern per line, on the implementer's card (workflows.md sections 12.5 and 31.1).
import { useState } from "react";

const lines = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);

export default function ProtectField({ label, value, onChange }: { label: string; value: string[]; onChange: (v: string[]) => void }) {
  // The text as it is typed, with its empty lines, for as long as it says what the step holds.
  const [typed, setTyped] = useState("");
  const kept = value.join("\n");
  const text = lines(typed).join("\n") === kept ? typed : kept;
  return (
    <label className="ui-field">
      <span className="ui-field-label">Protected paths (no worker may change these)</span>
      <textarea
        rows={3}
        spellCheck={false}
        value={text}
        aria-label={label}
        placeholder={"scripts/gate.sh\ntests/**"}
        onChange={(e) => {
          setTyped(e.target.value);
          onChange(lines(e.target.value));
        }}
      />
      <span className="hint">One path or pattern per line, from the project&apos;s folder. A round that changes one is not accepted, and no check runs on it. You can add more while a run goes, never remove one.</span>
    </label>
  );
}
