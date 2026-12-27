// One text field of the form, with the daemon's refusal under it when it names this field.
import { useId } from "react";
import type { FieldName } from "./sentences";

interface Props {
  name: FieldName;
  label: string;
  hint?: string;
  value: string;
  onChange: (value: string) => void;
  error: string | null;
  number?: boolean;
}

export default function FormField({ name, label, hint, value, onChange, error, number }: Props) {
  const id = useId();
  return (
    <div className="ui-field">
      <label className="ui-field-label" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        name={name}
        type="text"
        inputMode={number ? "numeric" : undefined}
        value={value}
        autoComplete="off"
        spellCheck={false}
        aria-invalid={error !== null}
        aria-describedby={error !== null ? `${id}-error` : hint ? `${id}-hint` : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
      {error !== null && (
        <span className="ui-inline-bad" id={`${id}-error`} data-error={name} role="alert">
          {error}
        </span>
      )}
      {hint && (
        <span className="hint" id={`${id}-hint`}>
          {hint}
        </span>
      )}
    </div>
  );
}
