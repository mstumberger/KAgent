// The Holdings card of the Markets view (markets.md section 14.9): what the owner typed in he holds, its value and gain against the last quote,
// a total per currency, and a toggle that hides every amount. A price that is not current says how old it is and stays out of the totals.
import { useCallback, useEffect, useState } from "react";
import { addLot, checkStop, deleteLot, deletePosition, fmtAge, getHoldings, readHidden, setStop, updateLot, writeHidden, type HoldingsData, type LotFields, type Position } from "../../holdings";
import { fmtPct } from "../../markets";
import LotForm from "./LotForm";

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));
const DOTS = "••••";
const sign = (s: string) => (s.startsWith("-") ? s : `+${s}`);

type Edit = { kind: "new" } | { kind: "lot"; ticker: string; id: number } | { kind: "add"; ticker: string } | null;

function StopBox({ p, busy, onSet }: { p: Position; busy: boolean; onSet: (stop: string | null) => void }) {
  const [text, setText] = useState(p.stop ?? "");
  const [shown, setShown] = useState("");
  return (
    <form
      className="mk-stop"
      onSubmit={(e) => {
        e.preventDefault();
        const bad = checkStop(text);
        setShown(bad);
        if (!bad) onSet(text.trim());
      }}
    >
      <label>
        Your stop
        <input aria-label={`Stop for ${p.ticker}`} inputMode="decimal" autoComplete="off" value={text} onChange={(e) => setText(e.target.value)} placeholder="a price" />
      </label>
      <button type="submit" disabled={busy}>
        Set stop
      </button>
      {p.stop && (
        <button type="button" disabled={busy} onClick={() => onSet(null)}>
          Clear
        </button>
      )}
      {shown && <span className="ui-bad" role="alert" data-testid="stop-problem">{shown}</span>}
    </form>
  );
}

export default function Holdings({ tickers, tick }: { tickers: string[]; tick: number }) {
  const [data, setData] = useState<HoldingsData | null>(null);
  const [error, setError] = useState("");
  const [edit, setEdit] = useState<Edit>(null);
  const [saving, setSaving] = useState(false);
  const [hidden, setHidden] = useState(readHidden);
  const [confirm, setConfirm] = useState("");
  const load = useCallback(() => {
    getHoldings().then(
      (d) => {
        setData(d);
        setError("");
      },
      (e) => setError(msg(e)),
    );
  }, []);
  useEffect(() => {
    load();
  }, [load, tick]);
  const m = (s: string) => (hidden ? DOTS : s);
  const mp = (x: number | null) => (hidden || x == null ? DOTS : fmtPct(x));
  const run = (p: Promise<unknown>, done?: () => void) => {
    setSaving(true);
    p.then(
      () => {
        setSaving(false);
        done?.();
        load();
      },
      (e) => {
        setSaving(false);
        setError(msg(e));
      },
    );
  };
  const toggle = () => {
    writeHidden(!hidden);
    setHidden(!hidden);
  };
  const save = (f: LotFields) => {
    if (edit?.kind === "lot") run(updateLot(edit.id, f), () => setEdit(null));
    else run(addLot(f), () => setEdit(null));
  };
  const lotOf = (e: Extract<Edit, { kind: "lot" }>): LotFields | null => {
    const l = data?.positions.find((p) => p.ticker === e.ticker)?.lots.find((x) => x.id === e.id);
    return l ? { ticker: e.ticker, quantity: l.quantity, price: l.price, date: l.date, note: l.note } : null;
  };
  return (
    <section className="card mk-hold" data-testid="holdings-card">
      <div className="mk-bar">
        <h3>Your holdings</h3>
        <label className="ui-toggle inline">
          <input type="checkbox" data-testid="hide-amounts" aria-label="Hide amounts" checked={hidden} onChange={toggle} />
          Hide amounts
        </label>
        <button disabled={edit !== null || tickers.length === 0} onClick={() => setEdit({ kind: "new" })}>
          Add a holding
        </button>
      </div>
      {error && <div className="ui-status ui-bad" role="alert" data-testid="holdings-error">{error}</div>}
      {data === null && !error && <div className="hint">loading...</div>}
      {data && data.positions.length === 0 && edit === null && <div className="empty">{tickers.length === 0 ? "Add an asset to the watchlist first." : "You have typed in no holdings. Add what you hold to see its value and gain; it stays on this computer."}</div>}
      {edit?.kind === "new" && <LotForm tickers={tickers} initial={null} fixedTicker={false} saving={saving} onSave={save} onCancel={() => setEdit(null)} />}
      <ul className="mk-pos-list">
        {(data?.positions ?? []).map((p) => (
          <li key={p.ticker} className="mk-pos" data-position={p.ticker} data-current={p.current}>
            <div className="mk-pos-head">
              <b>{p.ticker}</b> <span className="hint">{p.name}</span>
              {!p.onWatchlist && <span className="mk-flag stale">not on the watchlist: no price</span>}
              {p.price != null && !p.current && <span className="mk-flag stale" data-testid="stale-mark">stale</span>}
              {p.delayed && p.current && <span className="mk-flag">delayed</span>}
            </div>
            <dl className="mk-pos-grid">
              <div><dt>Quantity</dt><dd data-f="quantity">{m(p.quantity)}</dd></div>
              <div><dt>Average price</dt><dd data-f="avg">{m(p.avgPrice)} {p.currency}</dd></div>
              <div><dt>Cost</dt><dd data-f="cost">{m(p.cost)} {p.currency}</dd></div>
              {p.price == null ? (
                <div className="wide"><dt>Now</dt><dd data-f="noprice" className="hint">no price yet: there is no value or gain to show</dd></div>
              ) : (
                <>
                  <div><dt>Price</dt><dd data-f="price">{m(p.price)} {p.currency}{p.ageSecs != null && <span className="hint"> ({fmtAge(p.ageSecs)} old)</span>}</dd></div>
                  <div className={p.current ? "" : "old"}>
                    <dt>{p.current ? "Value" : `Value as of ${fmtAge(p.ageSecs ?? 0)} ago`}</dt>
                    <dd data-f="value">{m(p.value ?? "")} {p.currency}</dd>
                  </div>
                  <div className={`${p.current ? "" : "old"} ${p.gain?.startsWith("-") ? "down" : "up"}`}>
                    <dt>{p.gain?.startsWith("-") ? "Loss" : "Gain"}{p.current ? "" : " (not current)"}</dt>
                    <dd data-f="gain">{hidden ? DOTS : `${sign(p.gain ?? "")} ${p.currency} (${p.gainPct == null ? "" : fmtPct(p.gainPct)})`}</dd>
                  </div>
                  {p.current && p.dayChange != null && (
                    <div className={p.dayChange.startsWith("-") ? "down" : "up"}><dt>Day</dt><dd data-f="day">{hidden ? DOTS : `${sign(p.dayChange)} ${p.currency}`}</dd></div>
                  )}
                </>
              )}
              {p.stop && (
                <div><dt>Your stop</dt><dd data-f="stop">{m(p.stop)}{p.stopDistancePct != null && <span className="hint"> ({mp(p.stopDistancePct)} from the price)</span>}</dd></div>
              )}
            </dl>
            <div className="mk-form-actions">
              <button disabled={edit !== null} onClick={() => setEdit({ kind: "add", ticker: p.ticker })}>Add a lot</button>
              <button className="danger" onClick={() => setConfirm(p.ticker)}>Delete</button>
            </div>
            {confirm === p.ticker && (
              <div className="mk-confirm" role="alertdialog" aria-label={`Delete ${p.ticker}`}>
                Delete {p.ticker} with its {p.lots.length} lot{p.lots.length === 1 ? "" : "s"} and its stop? This cannot be undone.
                <button className="danger" data-testid="confirm-delete" onClick={() => run(deletePosition(p.ticker), () => setConfirm(""))}>Yes, delete</button>
                <button onClick={() => setConfirm("")}>Cancel</button>
              </div>
            )}
            <details className="mk-lots">
              <summary>{p.lots.length} lot{p.lots.length === 1 ? "" : "s"}, and the stop</summary>
              <ul>
                {p.lots.map((l) => (
                  <li key={l.id} data-lot={l.id}>
                    <span>{m(l.quantity)} at {m(l.price)}{l.date && `, ${l.date}`}</span>
                    {l.note && <span className="hint"> {"“"}{l.note}{"”"}</span>}
                    <button disabled={edit !== null} onClick={() => setEdit({ kind: "lot", ticker: p.ticker, id: l.id })}>Edit</button>
                    <button className="danger" onClick={() => run(deleteLot(l.id))}>Delete lot</button>
                  </li>
                ))}
              </ul>
              <StopBox key={`${p.ticker}-${p.stop}`} p={p} busy={saving} onSet={(s) => run(setStop(p.ticker, s))} />
            </details>
            {edit?.kind === "add" && edit.ticker === p.ticker && <LotForm tickers={tickers} initial={{ ticker: p.ticker, quantity: "", price: "", date: "", note: "" }} fixedTicker saving={saving} onSave={save} onCancel={() => setEdit(null)} />}
            {edit?.kind === "lot" && edit.ticker === p.ticker && <LotForm tickers={tickers} initial={lotOf(edit)} fixedTicker saving={saving} onSave={save} onCancel={() => setEdit(null)} />}
          </li>
        ))}
      </ul>
      {(data?.totals ?? []).map((t) => (
        <div key={t.currency} className="mk-total" data-testid={`total-${t.currency}`}>
          <b>Total in {t.currency}</b>
          <span data-f="t-value">Value {m(t.value)}</span>
          <span data-f="t-cost">Cost {m(t.cost)}</span>
          <span data-f="t-gain" className={t.gain.startsWith("-") ? "down" : "up"}>{hidden ? `Gain ${DOTS}` : `Gain ${sign(t.gain)}${t.gainPct == null ? "" : ` (${fmtPct(t.gainPct)})`}`}</span>
          <span data-f="t-day">Day {hidden ? DOTS : sign(t.dayChange)}</span>
          {t.notCounted > 0 && <span className="hint" data-testid="not-counted">{t.notCounted} of {t.positions} not counted: no current price</span>}
        </div>
      ))}
      {data?.converted && (
        <div className="mk-total" data-testid="total-converted">
          <b>Total in {data.converted.currency}</b>
          {data.converted.total ? (
            <>
              <span data-f="c-value">Value {m(data.converted.total.value)}</span>
              <span data-f="c-cost">Cost {m(data.converted.total.cost)}</span>
              <span data-f="c-gain" className={data.converted.total.gain.startsWith("-") ? "down" : "up"}>{hidden ? `Gain ${DOTS}` : `Gain ${sign(data.converted.total.gain)}${data.converted.total.gainPct == null ? "" : ` (${fmtPct(data.converted.total.gainPct)})`}`}</span>
              <span data-f="c-day">Day {hidden ? DOTS : sign(data.converted.total.dayChange)}</span>
              {data.converted.total.rateDate ? (
                <span className="hint" data-testid="rate-date">European Central Bank reference rates of {data.converted.total.rateDate}, for information only; converted by KAgent</span>
              ) : (
                <span className="hint">no conversion was needed</span>
              )}
              {data.converted.total.notCounted > 0 && <span className="hint">{data.converted.total.notCounted} of {data.converted.total.positions} not counted: no current price</span>}
            </>
          ) : (
            <span className="hint" role="status" data-testid="converted-unknown">unknown: {data.converted.unknown}. The totals above are per currency and none is converted.</span>
          )}
        </div>
      )}
      <div className="hint">What you typed in stays on this computer and is not sent anywhere. Values use the last stored price; a price that is not current says how old it is and is left out of the totals. {data?.converted ? "A total in one currency uses the ECB rates and says their date." : "No currency is converted unless you turn it on in Settings, Markets."} Not advice.</div>
    </section>
  );
}
