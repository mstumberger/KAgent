// A labelled amount of a limit: graphics memory, disk, a quota (ui-settings.md section 4). The numbers are
// text, so the bar's colour is never the only sign.
import type { BadgeTone } from "../ui";
import "./parts.css";

export interface MeterRowProps {
  label: string;
  used: number;
  total: number;
  format: (value: number) => string;
  tone?: BadgeTone;
  hint?: string;
}

export default function MeterRow({ label, used, total, format, tone = "accent", hint }: MeterRowProps) {
  const pct = total > 0 ? Math.min(100, Math.max(0, Math.round((used / total) * 100))) : 0;
  const amount = `${format(used)} of ${format(total)}`;
  return (
    <div className={`ui-meter ui-tone-${tone}`}>
      <div className="ui-meter-line">
        <span className="ui-row-label">{label}</span>
        <span className="ui-meter-amount">{amount}</span>
      </div>
      <div className="ui-bar" role="meter" aria-label={label} aria-valuemin={0} aria-valuemax={total} aria-valuenow={Math.min(used, total)} aria-valuetext={amount}>
        <i style={{ width: `${pct}%` }} />
      </div>
      {hint && <span className="hint">{hint}</span>}
    </div>
  );
}
