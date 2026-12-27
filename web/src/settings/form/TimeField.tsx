// A time of day, HH:MM (ui-settings.md section 27).
import { useId } from "react";
import { useRowNames } from "../rowNames";
import { padTime } from "./limits";

export default function TimeField({ value, onChange, problem, disabled, ariaLabel }: { value: string; onChange: (v: string) => void; problem?: string; disabled?: boolean; ariaLabel?: string }) {
  const { labelId, hintId } = useRowNames();
  const badId = useId();
  return (
    <div className="ui-time">
      <input
        type="time"
        className="ui-time-input"
        value={padTime(value)}
        disabled={disabled}
        aria-label={ariaLabel}
        aria-labelledby={ariaLabel ? undefined : labelId}
        aria-describedby={[hintId, problem ? badId : ""].filter(Boolean).join(" ") || undefined}
        aria-invalid={problem ? true : undefined}
        onChange={(e) => onChange(e.target.value)}
      />
      {problem && (
        <span className="ui-inline-bad" id={badId} role="alert">
          {problem}
        </span>
      )}
    </div>
  );
}
