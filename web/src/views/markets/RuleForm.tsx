// The form of one rule (markets.md section 13.2). It says what the daemon would say before anything is sent; a saved rule is off.
import { useState } from "react";
import { checkRule, CONDITIONS, type RuleCondition, type RuleFields } from "../../markets";
import Select from "../../settings/Select";

const EMPTY: RuleFields = { name: "", ticker: "", condition: "drawdown", value: 20, days: 90, cooldownHours: 24 };

export default function RuleForm({ tickers, initial, saving, onSave, onBacktest, onCancel }: { tickers: string[]; initial: RuleFields | null; saving: boolean; onSave: (f: RuleFields) => void; onBacktest: (f: RuleFields) => void; onCancel: () => void }) {
  const [f, setF] = useState<RuleFields>(initial ?? { ...EMPTY, ticker: tickers[0] ?? "" });
  const [touched, setTouched] = useState(false);
  const info = CONDITIONS[f.condition];
  const problem = checkRule(f, tickers);
  const set = (patch: Partial<RuleFields>) => setF({ ...f, ...patch });
  const num = (v: string) => (v.trim() === "" ? NaN : Number(v));
  const shown = touched ? problem : "";
  return (
    <form
      className="mk-form"
      data-testid="rule-form"
      onSubmit={(e) => {
        e.preventDefault();
        setTouched(true);
        if (!problem) onSave(f);
      }}
    >
      <label>
        Name
        <input aria-label="Rule name" value={f.name} maxLength={60} onChange={(e) => set({ name: e.target.value })} placeholder="ETH deep dip" />
      </label>
      <label>
        Asset
        <Select aria-label="Rule asset" value={f.ticker} onChange={(e) => set({ ticker: e.target.value })}>
          {tickers.map((t) => (
            <option key={t} value={t}>
              {t}
            </option>
          ))}
        </Select>
      </label>
      <label>
        Tell me when it
        <Select aria-label="Rule condition" value={f.condition} onChange={(e) => { const c = e.target.value as RuleCondition; set({ condition: c, days: CONDITIONS[c].days ? Math.min(Math.max(f.days || 30, CONDITIONS[c].days![0]), CONDITIONS[c].days![1]) : 0 }); }}>
          {(Object.keys(CONDITIONS) as RuleCondition[]).map((c) => (
            <option key={c} value={c}>
              {CONDITIONS[c].label}
            </option>
          ))}
        </Select>
      </label>
      <label>
        {info.unit === "price" ? "Price" : info.unit === "money" ? "Amount (quote currency)" : info.unit === "%" ? "Percent" : "Times"}
        <input aria-label="Rule value" inputMode="decimal" value={Number.isNaN(f.value) ? "" : String(f.value)} onChange={(e) => set({ value: num(e.target.value) })} />
      </label>
      {info.days && (
        <label>
          Days
          <input aria-label="Rule days" inputMode="numeric" value={Number.isNaN(f.days) ? "" : String(f.days)} onChange={(e) => set({ days: num(e.target.value) })} />
        </label>
      )}
      <label>
        Cooldown (hours)
        <input aria-label="Rule cooldown" inputMode="numeric" value={Number.isNaN(f.cooldownHours) ? "" : String(f.cooldownHours)} onChange={(e) => set({ cooldownHours: num(e.target.value) })} />
      </label>
      {shown && <div className="ui-status ui-bad" role="alert" data-testid="rule-problem">{shown}</div>}
      <div className="mk-form-actions">
        <button type="submit" className="primary" disabled={saving}>
          Save (off)
        </button>
        <button type="button" disabled={!!problem} onClick={() => onBacktest(f)}>
          Backtest
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
      <div className="hint">A saved rule is off until you switch it on. Backtest it first: it reads the stored daily history and saves nothing.</div>
    </form>
  );
}
