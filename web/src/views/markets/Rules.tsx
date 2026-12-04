// The Rules card of the Markets view (markets.md section 13.9): the owner's own price rules, their state, the form, and the backtest.
import { useCallback, useEffect, useState } from "react";
import { backtestRule, createRule, deleteRule, fmtTime, getRules, setRuleEnabled, updateRule, type BacktestResult, type MarketRule, type RuleFields } from "../../markets";
import Backtest from "./Backtest";
import RuleForm from "./RuleForm";

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));
const fieldsOf = (r: MarketRule): RuleFields => ({ name: r.name, ticker: r.ticker, condition: r.condition, value: r.value, days: r.days, cooldownHours: r.cooldownHours });

export default function Rules({ tickers, tick }: { tickers: string[]; tick: number }) {
  const [rules, setRules] = useState<MarketRule[] | null>(null);
  const [error, setError] = useState("");
  const [editing, setEditing] = useState<string | "new" | null>(null);
  const [saving, setSaving] = useState(false);
  const [bt, setBt] = useState<{ key: string; loading: boolean; error: string; result: BacktestResult | null } | null>(null);
  const load = useCallback(() => {
    getRules().then(
      (r) => {
        setRules(r);
        setError("");
      },
      (e) => setError(msg(e)),
    );
  }, []);
  useEffect(() => {
    load();
  }, [load, tick]);
  const run = (key: string, body: Parameters<typeof backtestRule>[0]) => {
    setBt({ key, loading: true, error: "", result: null });
    backtestRule(body).then(
      (result) => setBt({ key, loading: false, error: "", result }),
      (e) => setBt({ key, loading: false, error: msg(e), result: null }),
    );
  };
  const save = (f: RuleFields) => {
    setSaving(true);
    (editing === "new" ? createRule(f) : updateRule(editing as string, f)).then(
      () => {
        setSaving(false);
        setEditing(null);
        load();
      },
      (e) => {
        setSaving(false);
        setError(msg(e));
      },
    );
  };
  const act = (p: Promise<unknown>) => p.then(load, (e) => setError(msg(e)));
  return (
    <section className="card mk-rules" data-testid="rules-card">
      <div className="mk-bar">
        <h3>Your rules</h3>
        <button disabled={editing !== null || tickers.length === 0} onClick={() => setEditing("new")}>
          New rule
        </button>
      </div>
      {error && <div className="ui-status ui-bad" role="alert" data-testid="rules-error">{error}</div>}
      {rules === null && !error && <div className="hint">loading...</div>}
      {rules && rules.length === 0 && editing !== "new" && <div className="empty">{tickers.length === 0 ? "Add an asset to the watchlist first." : "You have no rules. A rule tells you when a price does something you chose."}</div>}
      {editing === "new" && <RuleForm tickers={tickers} initial={null} saving={saving} onSave={save} onBacktest={(f) => run("draft", { rule: f })} onCancel={() => setEditing(null)} />}
      {editing === "new" && bt?.key === "draft" && <Backtest result={bt.result} error={bt.error} loading={bt.loading} />}
      <ul className="mk-rule-list">
        {(rules ?? []).map((r) => (
          <li key={r.id} className="mk-rule" data-rule={r.id} data-on={r.enabled}>
            <div className="mk-rule-head">
              <label className="ui-toggle inline">
                <input type="checkbox" aria-label={`Switch on ${r.name}`} checked={r.enabled} onChange={(e) => void act(setRuleEnabled(r.id, e.target.checked))} />
                <b>{r.name}</b>
              </label>
              <span className="mk-asset">{r.ticker}</span>
              <span className={`mk-flag ${r.enabled ? "" : "stale"}`}>{r.enabled ? "on" : "off"}</span>
            </div>
            <div className="mk-rule-words">{r.words}</div>
            <div className="hint">
              {r.state.lastFired ? `Last fired ${fmtTime(r.state.lastFired)}` : "Never fired"}. {r.now.text ? `Now: ${r.now.text}` : `Not evaluated: ${r.now.why ?? "no reading"}`}
            </div>
            <div className="mk-form-actions">
              <button onClick={() => run(r.id, { ruleId: r.id })}>Backtest</button>
              <button disabled={editing !== null} onClick={() => setEditing(r.id)}>
                Edit
              </button>
              <button className="danger" onClick={() => void act(deleteRule(r.id))}>
                Delete
              </button>
            </div>
            {editing === r.id && <RuleForm tickers={tickers} initial={fieldsOf(r)} saving={saving} onSave={save} onBacktest={(f) => run(`draft-${r.id}`, { rule: f })} onCancel={() => setEditing(null)} />}
            {(bt?.key === r.id || bt?.key === `draft-${r.id}`) && <Backtest result={bt.result} error={bt.error} loading={bt.loading} />}
          </li>
        ))}
      </ul>
      <div className="hint">Only you write, edit or switch on a rule. An alert says which of your rules fired and the numbers; it never says to buy or sell. Not advice.</div>
    </section>
  );
}
