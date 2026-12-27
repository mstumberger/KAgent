// A whole number in a text input (ui-settings.md section 27). The reason of a wrong value stands under it.
import { useId } from "react";
import { useRowNames } from "../rowNames";

export default function NumberField({ value, onChange, lo, hi, unit, problem, disabled, ariaLabel }: {
  value: string;
  onChange: (v: string) => void;
  lo: number;
  hi: number;
  unit?: string;
  problem?: string;
  disabled?: boolean;
  ariaLabel?: string;
}) {
  const { labelId, hintId } = useRowNames();
  const badId = useId();
  return (
    <div className="ui-number">
      <span className="ui-number-line">
        <input
          type="text"
          inputMode="numeric"
          className="ui-number-input"
          value={value}
          disabled={disabled}
          title={`${lo} to ${hi}`}
          aria-label={ariaLabel}
          aria-labelledby={ariaLabel ? undefined : labelId}
          aria-describedby={[hintId, problem ? badId : ""].filter(Boolean).join(" ") || undefined}
          aria-invalid={problem ? true : undefined}
          onChange={(e) => onChange(e.target.value)}
        />
        {unit && <span className="ui-unit">{unit}</span>}
      </span>
      {problem && (
        <span className="ui-inline-bad" id={badId} role="alert">
          {problem}
        </span>
      )}
    </div>
  );
}
