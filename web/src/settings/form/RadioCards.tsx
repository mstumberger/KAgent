// One of a few, each with a line that says what it does (ui-settings.md section 27, R9). Real radio buttons: the arrows move.
import { useId } from "react";
import { useRowNames } from "../rowNames";

export default function RadioCards({ label, options, value, onChange }: {
  label: string;
  options: { value: string; label: string; hint?: string; disabled?: boolean }[];
  value: string;
  onChange: (v: string) => void;
}) {
  const { hintId } = useRowNames();
  const id = useId();
  return (
    <div className="ui-radios" role="radiogroup" aria-label={label} aria-describedby={hintId}>
      {options.map((o, i) => (
        <label key={o.value} className={`ui-radio${o.value === value ? " on" : ""}`} data-value={o.value}>
          <input
            type="radio"
            name={id}
            value={o.value}
            checked={o.value === value}
            disabled={o.disabled}
            aria-labelledby={`${id}-l${i}`}
            aria-describedby={o.hint ? `${id}-h${i}` : undefined}
            onChange={() => onChange(o.value)}
          />
          <span className="ui-radio-label" id={`${id}-l${i}`}>{o.label}</span>
          {o.hint && <span className="hint" id={`${id}-h${i}`}>{o.hint}</span>}
        </label>
      ))}
    </div>
  );
}
