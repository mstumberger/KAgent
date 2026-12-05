// Media (docs/specs/media.md section 8.6): what media calls may cost. The budgets per currency with a bar of what is spent, the prices of
// the speech providers, and how many calls ran with no known price. The agent cannot change any of it: the daemon keeps `settings.media`
// for the owner, on this screen.
import { useEffect, useState, type FormEvent } from "react";
import type { MediaPrice } from "../../../api";
import { mediaApi, type BudgetView, type BudgetWindow } from "../../../mediaApi";
import { useStore } from "../../../store";
import { Field, GroupCard } from "../../ui";
import { useDraft } from "../../useDraft";
import { useSettingPatch } from "../../useSettingPatch";
import "./media-card.css";
import Select from "../../Select";

const AMOUNT = /^\d{1,7}(\.\d{1,6})?$/;
const CURRENCY = /^[A-Z]{3}$/;

interface BudgetDraft {
  currency: string;
  day: string;
  month: string;
  conversation: string;
}

interface PriceDraft {
  unit: MediaPrice["unit"];
  amount: string;
  currency: string;
}

const toRows = (stored: Record<string, { day?: string | null; month?: string | null; conversation?: string | null }>): BudgetDraft[] => Object.entries(stored).map(([currency, l]) => ({ currency, day: l.day ?? "", month: l.month ?? "", conversation: l.conversation ?? "" }));

/** One window as a bar: spent over the limit, and what is left. */
function Bar({ label, w, currency }: { label: string; w: BudgetWindow; currency: string }) {
  const pct = Math.min(100, Math.round((Number(w.spent) / Number(w.limit)) * 100));
  const est = Number(w.estimated) > 0;
  return (
    <div className={`mc-budget-bar${w.over ? " over" : pct >= 80 ? " close" : ""}`} data-window={label.toLowerCase()} data-currency={currency}>
      <div className="mb-line">
        <span className="mb-name">{label}</span>
        <span className="mb-amount">
          {w.spent} of {w.limit} {currency}
        </span>
        <span className="mb-left">{w.left} left</span>
      </div>
      <div className="mb-bar" role="progressbar" aria-label={`${label} ${currency}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
        <i style={{ width: `${pct}%` }} />
      </div>
      {est && <span className="mb-est">{w.estimated} {currency} of it is an estimate: the provider did not say what it charged.</span>}
    </div>
  );
}

function SpeechPrice({ kind, provider, draft, set }: { kind: "tts" | "stt"; provider: string; draft: PriceDraft; set: (d: PriceDraft) => void }) {
  const units: MediaPrice["unit"][] = kind === "tts" ? ["kchars", "request"] : ["second", "request"];
  const words: Record<string, string> = { kchars: "per 1000 characters", second: "per second of audio", request: "per request" };
  return (
    <div className="mc-price-row" data-speech={kind}>
      <span className="mc-price-name">{kind === "tts" ? "Text to speech" : "Speech to text"} ({provider})</span>
      <Select aria-label={`${kind} price per`} value={draft.unit} onChange={(e) => set({ ...draft, unit: e.target.value as MediaPrice["unit"] })}>
        {units.map((u) => (
          <option key={u} value={u}>
            {words[u]}
          </option>
        ))}
      </Select>
      <input type="text" inputMode="decimal" aria-label={`${kind} price amount`} placeholder="price unknown" value={draft.amount} onChange={(e) => set({ ...draft, amount: e.target.value })} />
      <input type="text" className="mc-currency" aria-label={`${kind} price currency`} maxLength={3} value={draft.currency} onChange={(e) => set({ ...draft, currency: e.target.value.toUpperCase() })} />
    </div>
  );
}

export default function MediaCard() {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const stored = settings?.media?.budgets ?? {};
  const speech = settings?.media?.speechPrices ?? {};
  const [rows, setRows, dirty] = useDraft<BudgetDraft[]>(toRows(stored));
  const [cap, setCap, capDirty] = useDraft<string>(settings?.media?.maxPerConversation ? String(settings.media.maxPerConversation) : "");
  const [error, setError] = useState("");
  const [view, setView] = useState<BudgetView | null>(null);
  const key = JSON.stringify([stored, speech]);
  useEffect(() => {
    void mediaApi.budget().then(setView, () => setView(null));
  }, [key]);

  const providers = { tts: settings?.voice?.ttsProvider ?? "", stt: settings?.voice?.sttProvider ?? "" };
  const priceOf = (kind: "tts" | "stt"): PriceDraft => {
    const p = speech[`${kind}:${providers[kind]}`];
    return { unit: p?.unit ?? (kind === "tts" ? "kchars" : "second"), amount: p?.amount ?? "", currency: p?.currency ?? "USD" };
  };
  const [prices, setPrices, pricesDirty] = useDraft<{ tts: PriceDraft; stt: PriceDraft }>({ tts: priceOf("tts"), stt: priceOf("stt") });

  const saveBudgets = (e: FormEvent) => {
    e.preventDefault();
    const seen = new Set<string>();
    const budgets: Record<string, { day: string | null; month: string | null; conversation: string | null } | null> = {};
    for (const r of rows) {
      const currency = r.currency.trim();
      if (!CURRENCY.test(currency)) return setError(`'${currency}' is not a currency: three capital letters, like USD or EUR.`);
      if (seen.has(currency)) return setError(`${currency} is listed twice.`);
      seen.add(currency);
      for (const [window, text] of [["day", r.day], ["month", r.month], ["conversation", r.conversation]] as const) {
        if (text.trim() !== "" && (!AMOUNT.test(text.trim()) || Number(text) <= 0)) return setError(`The ${window} limit of ${currency}: an amount above 0, like 2.50.`);
      }
      budgets[currency] = { day: r.day.trim() || null, month: r.month.trim() || null, conversation: r.conversation.trim() || null };
    }
    for (const gone of Object.keys(stored)) if (!seen.has(gone)) budgets[gone] = null;
    const calls = cap.trim();
    if (calls !== "" && (!/^\d{1,5}$/.test(calls) || Number(calls) < 1 || Number(calls) > 10000)) return setError("Calls per conversation: a whole number from 1 to 10000, or empty for no limit.");
    setError("");
    void save("media", { budgets, maxPerConversation: calls === "" ? null : Number(calls) });
  };

  const savePrices = (e: FormEvent) => {
    e.preventDefault();
    const speechPrices: Record<string, MediaPrice | null> = {};
    for (const kind of ["tts", "stt"] as const) {
      if (!providers[kind]) continue;
      const d = prices[kind];
      if (d.amount.trim() === "") speechPrices[`${kind}:${providers[kind]}`] = null;
      else if (!AMOUNT.test(d.amount.trim()) || !CURRENCY.test(d.currency)) return setError("A price is an amount like 0.015 and a currency of three capital letters.");
      else speechPrices[`${kind}:${providers[kind]}`] = { unit: d.unit, amount: d.amount.trim(), currency: d.currency };
    }
    setError("");
    void save("media", { speechPrices });
  };

  const set = (i: number, patch: Partial<BudgetDraft>) => setRows(rows.map((r, j) => (j === i ? { ...r, ...patch } : r)));
  const spentOnly = (view?.budgets ?? []).filter((b) => !b.day && !b.month && Number(b.spentMonth) > 0);

  return (
    <GroupCard title="Media" description="What pictures and speech may cost. A call that would pass a budget is refused before it is sent; work nobody watches (tasks, workflows, Telegram) spends only inside a budget. The agent cannot change any of this.">
      <form className="ui-form mc-budgets" onSubmit={saveBudgets} aria-label="Media budgets">
        {rows.length === 0 && <span className="hint">No budget: calls with a known price run after their card; unattended ones are refused.</span>}
        {rows.map((r, i) => (
          <div className="mc-budget-row" key={i} data-row={r.currency}>
            <Field label="Currency">
              <input type="text" className="mc-currency" maxLength={3} aria-label={`Currency ${i + 1}`} value={r.currency} onChange={(e) => set(i, { currency: e.target.value.toUpperCase() })} />
            </Field>
            <Field label="Per day">
              <input type="text" inputMode="decimal" aria-label={`Day limit ${r.currency}`} placeholder="no limit" value={r.day} onChange={(e) => set(i, { day: e.target.value })} />
            </Field>
            <Field label="Per month">
              <input type="text" inputMode="decimal" aria-label={`Month limit ${r.currency}`} placeholder="no limit" value={r.month} onChange={(e) => set(i, { month: e.target.value })} />
            </Field>
            <Field label="Per conversation">
              <input type="text" inputMode="decimal" aria-label={`Conversation limit ${r.currency}`} placeholder="no limit" value={r.conversation} onChange={(e) => set(i, { conversation: e.target.value })} />
            </Field>
            <button type="button" aria-label={`Remove the ${r.currency} budget`} onClick={() => setRows(rows.filter((_, j) => j !== i))}>
              Remove
            </button>
          </div>
        ))}
        <Field label="Calls per conversation" hint="Pictures and sounds one conversation may make, free ones too. Empty: no limit.">
          <input type="text" inputMode="numeric" aria-label="Calls per conversation" placeholder="no limit" value={cap} onChange={(e) => setCap(e.target.value)} />
        </Field>
        <div className="row">
          <button type="button" onClick={() => setRows([...rows, { currency: rows.length ? "" : "USD", day: "", month: "", conversation: "" }])}>
            Add a currency
          </button>
          <button className="primary" type="submit" disabled={!dirty && !capDirty}>
            Save budgets
          </button>
          {error && <span className="ui-inline-bad" role="alert">{error}</span>}
        </div>
      </form>

      <div className="mc-bars" aria-label="Spent and left">
        {(view?.budgets ?? []).map((b) => (
          <div key={b.currency} className="mc-bars-currency" data-currency={b.currency}>
            {b.day && <Bar label="Today" w={b.day} currency={b.currency} />}
            {b.month && <Bar label="This month" w={b.month} currency={b.currency} />}
          </div>
        ))}
        {spentOnly.map((b) => (
          <span key={b.currency} className="hint mc-nobudget" data-currency={b.currency}>
            {b.spentToday} {b.currency} spent today and {b.spentMonth} this month, with no budget in {b.currency}.
          </span>
        ))}
        {view && (view.unpriced.month > 0 || view.unpriced.today > 0) && (
          <span className="hint mc-unpriced" data-unpriced>
            {view.unpriced.today} call{view.unpriced.today === 1 ? "" : "s"} today and {view.unpriced.month} this month ran with a price nobody knew: they are not in these numbers. Type the price in the model&apos;s dialog.
          </span>
        )}
      </div>

      {(providers.tts || providers.stt) && (
        <form className="ui-form mc-prices" onSubmit={savePrices} aria-label="Speech prices">
          <span className="ui-field-label">Speech prices</span>
          <span className="hint">What the speech providers set in Settings {"->"} Voice charge. Never prefilled: type them from the provider&apos;s page. Empty: the price is unknown.</span>
          {providers.tts && <SpeechPrice kind="tts" provider={providers.tts} draft={prices.tts} set={(d) => setPrices({ ...prices, tts: d })} />}
          {providers.stt && <SpeechPrice kind="stt" provider={providers.stt} draft={prices.stt} set={(d) => setPrices({ ...prices, stt: d })} />}
          <div className="row">
            <button className="primary" type="submit" disabled={!pricesDirty}>
              Save prices
            </button>
          </div>
        </form>
      )}
    </GroupCard>
  );
}
