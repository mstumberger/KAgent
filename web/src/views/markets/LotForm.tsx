// The form of one lot (markets.md section 14.1): it says what the daemon would say before anything is sent. The amounts are typed as text.
import { useState } from "react";
import { checkLot, type LotFields } from "../../holdings";
import Select from "../../settings/Select";

export default function LotForm({ tickers, initial, fixedTicker, saving, onSave, onCancel }: { tickers: string[]; initial: LotFields | null; fixedTicker: boolean; saving: boolean; onSave: (f: LotFields) => void; onCancel: () => void }) {
  const [f, setF] = useState<LotFields>(initial ?? { ticker: tickers[0] ?? "", quantity: "", price: "", date: "", note: "" });
  const [touched, setTouched] = useState(false);
  const problem = checkLot(f, tickers);
  const set = (patch: Partial<LotFields>) => setF({ ...f, ...patch });
  return (
    <form
      className="mk-form"
      data-testid="lot-form"
      onSubmit={(e) => {
        e.preventDefault();
        setTouched(true);
        if (!problem) onSave(f);
      }}
    >
      <label>
        Asset
        <Select aria-label="Lot asset" value={f.ticker} disabled={fixedTicker} onChange={(e) => set({ ticker: e.target.value })}>
          {tickers.map((t) => (
            <option key={t} value={t}>
              {t}
            </option>
          ))}
        </Select>
      </label>
      <label>
        Quantity
        <input aria-label="Lot quantity" inputMode="decimal" autoComplete="off" value={f.quantity} onChange={(e) => set({ quantity: e.target.value })} placeholder="0.5" />
      </label>
      <label>
        Price paid per unit
        <input aria-label="Lot price" inputMode="decimal" autoComplete="off" value={f.price} onChange={(e) => set({ price: e.target.value })} placeholder="40000" />
      </label>
      <label>
        Date (optional)
        <input aria-label="Lot date" autoComplete="off" value={f.date} onChange={(e) => set({ date: e.target.value })} placeholder="2026-11-30" />
      </label>
      <label>
        Note (optional)
        <input aria-label="Lot note" autoComplete="off" maxLength={120} value={f.note} onChange={(e) => set({ note: e.target.value })} />
      </label>
      {touched && problem && (
        <div className="ui-status ui-bad" role="alert" data-testid="lot-problem">
          {problem}
        </div>
      )}
      <div className="mk-form-actions">
        <button type="submit" className="primary" disabled={saving}>
          Save
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
      <div className="hint">What you typed stays on this computer, in the market store. The currency is the asset's quote currency; nothing is converted.</div>
    </form>
  );
}
