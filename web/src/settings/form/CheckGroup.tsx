// Several of a few, as chips (ui-settings.md section 27, R9 and R19). The boxes are real checkboxes: Tab reaches them.
import { useRowNames } from "../rowNames";

export default function CheckGroup({ label, options, value, onChange }: {
  label: string;
  options: { value: string; label: string; hint?: string; disabled?: boolean }[];
  value: string[];
  onChange: (v: string[]) => void;
}) {
  const { hintId } = useRowNames();
  return (
    <div className="chips" role="group" aria-label={label} aria-describedby={hintId}>
      {options.map((o) => {
        const on = value.includes(o.value);
        return (
          <label key={o.value} className={`chip${on ? " on" : ""}`} title={o.hint} data-value={o.value}>
            <input type="checkbox" checked={on} disabled={o.disabled} onChange={() => onChange(on ? value.filter((v) => v !== o.value) : [...value, o.value])} />
            {o.label}
          </label>
        );
      })}
    </div>
  );
}
