// A window of the day, `HH:MM-HH:MM`, as two times (ui-settings.md section 27). A window over midnight is allowed.
import { useId } from "react";
import { useRowNames } from "../rowNames";
import { joinRange } from "./limits";
import TimeField from "./TimeField";

export default function TimeRange({ value, onChange, problem, disabled, ariaLabel }: { value: string; onChange: (v: string) => void; problem?: string; disabled?: boolean; ariaLabel: string }) {
  const { hintId } = useRowNames();
  const badId = useId();
  const [from = "", to = ""] = value.split("-");
  return (
    <div className="ui-range" role="group" aria-label={ariaLabel} aria-describedby={[hintId, problem ? badId : ""].filter(Boolean).join(" ") || undefined}>
      <span className="ui-range-line">
        <TimeField value={from} disabled={disabled} ariaLabel={`${ariaLabel} from`} onChange={(v) => onChange(joinRange({ from: v, to }))} />
        <span className="ui-unit">to</span>
        <TimeField value={to} disabled={disabled} ariaLabel={`${ariaLabel} to`} onChange={(v) => onChange(joinRange({ from, to: v }))} />
      </span>
      {problem && (
        <span className="ui-inline-bad" id={badId} role="alert">
          {problem}
        </span>
      )}
    </div>
  );
}
