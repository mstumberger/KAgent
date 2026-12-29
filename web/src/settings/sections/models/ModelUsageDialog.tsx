// The usage of one model (usage.md section 18): the Usage page's ranges and chart with this model's rows of the report, what was spent,
// by whom, and the price now. The daemon is asked for the report only; the rows are kept here.
import { useCallback, useEffect, useMemo, useState } from "react";
import { api, type ModelRow, type ProviderView } from "../../../api";
import { showView } from "../../../store";
import { count, refreshUsage, useUsage } from "../../../usage";
import Dialog from "../../dialog";
import Select from "../../Select";
import Chart, { MetricSwitch } from "../../usage/Chart";
import { SOURCE_LABEL, money, monthOptions, rangeOf, rangeWords, spentOf, tableOf, totalsOf, type Metric, type RangeKind, type ReportRow, type Spent } from "../../usage/report";
import { bySource, costsNothing, priceLine, rowsOfModel } from "./modelUsage";
import { bareId } from "./present";
import "../../usage/usage-page.css";

const KINDS: { id: RangeKind; label: string }[] = [
  { id: "today", label: "Today" },
  { id: "7d", label: "7 days" },
  { id: "30d", label: "30 days" },
  { id: "month", label: "Month" },
];

type Read = { key: string; state: "error"; message: string } | { key: string; state: "ready"; rows: ReportRow[] };

const sums = (spent: Spent[]) => spent.map((s) => `${s.estimated ? "≈ " : ""}${money(s.amount, s.currency)}`).join(", ");

export default function ModelUsageDialog({ p, model, onClose, onSetPrice }: { p: ProviderView; model: ModelRow; onClose: () => void; onSetPrice: () => void }) {
  const [today] = useState(() => new Date());
  const [kind, setKind] = useState<RangeKind>("30d");
  const [month, setMonth] = useState(() => monthOptions(today)[0].value);
  const [metric, setMetric] = useState<Metric>("requests");
  const [last, setRead] = useState<Read | null>(null);
  const usage = useUsage();
  const range = useMemo(() => rangeOf(kind, today, month), [kind, today, month]);
  // The counters of today: when they move (a `usageChanged`), the report is read again.
  const moved = usage?.providers.map((x) => `${x.id}:${x.today.requests}`).join(",") ?? "";
  const key = `${range.from}/${range.to}`;
  const read = last?.key === key ? last : null;

  const load = useCallback(() => {
    let live = true;
    api.get<{ rows: ReportRow[] }>(`/api/usage/report?from=${range.from}&to=${range.to}`).then(
      (r) => live && setRead({ key, state: "ready", rows: r.rows }),
      (e: unknown) => live && setRead({ key, state: "error", message: e instanceof Error ? e.message : String(e) }),
    );
    return () => {
      live = false;
    };
  }, [range.from, range.to, key]);

  useEffect(() => {
    void refreshUsage();
  }, []);
  // `moved` is a reason to read again; the old numbers stay on screen until the new ones come.
  useEffect(() => {
    return load();
  }, [load, moved]);

  const rows = useMemo(() => (read?.state === "ready" ? rowsOfModel(read.rows, p.id, model.id) : []), [read, p.id, model.id]);
  const total = totalsOf(tableOf(rows));
  const spent = spentOf(rows);
  const free = costsNothing(!!p.local, model);
  const price = priceLine(!!p.local, model);
  const setPrice = (
    <button type="button" className="pv-mini" data-set-price onClick={onSetPrice}>
      Set a price
    </button>
  );

  return (
    <Dialog title={`Usage of ${bareId(model.id)}`} wide onClose={onClose}>
      <span className="hint">{p.name}</span>
      <div className="up-range" role="group" aria-label="Range">
        {KINDS.map((k) => (
          <button key={k.id} type="button" className={kind === k.id ? "primary" : ""} aria-pressed={kind === k.id} data-range={k.id} onClick={() => setKind(k.id)}>
            {k.label}
          </button>
        ))}
        {kind === "month" && (
          <Select aria-label="Month" value={month} onChange={(e) => setMonth(e.target.value)}>
            {monthOptions(today).map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </Select>
        )}
        <span className="hint">{rangeWords(range)}</span>
      </div>
      {!read && (
        <p className="hint up-state" role="status" data-state="loading">
          Reading the usage...
        </p>
      )}
      {read?.state === "error" && (
        <div className="up-state" role="alert" data-state="error">
          <span className="ui-inline-bad">Could not read the usage: {read.message}</span>
          <button type="button" onClick={() => void load()}>
            Retry
          </button>
        </div>
      )}
      {read?.state === "ready" && rows.length === 0 && (
        <p className="hint up-state" data-state="empty">
          Nothing used in this range yet.
        </p>
      )}
      {read?.state === "ready" && rows.length > 0 && (
        <>
          <div className="up-totals" data-totals="true">
            <span data-total="requests">{total.requests} requests</span>
            <span data-total="input">{count(total.inputTokens)} tokens in</span>
            <span data-total="output">{count(total.outputTokens)} tokens out</span>
            {!free &&
              spent.map((s) => (
                <span key={s.currency} data-total="cost">
                  {s.estimated ? `≈ ${money(s.amount, s.currency)} spent, estimated from the price` : `${money(s.amount, s.currency)} spent, reported by the provider`}
                </span>
              ))}
          </div>
          {free && (
            <p className="hint" data-free>
              A local model costs nothing.
            </p>
          )}
          {!free && total.unpriced > 0 && (
            <p className="hint" data-unpriced>
              {total.unpriced === 1 ? "1 request has" : `${total.unpriced} requests have`} no price {setPrice}
            </p>
          )}
          <MetricSwitch metric={metric} onChange={setMetric} />
          <Chart rows={rows} days={range.days} metric={metric} />
          <div className="up-table-wrap">
            <table className="up-table" data-by-source>
              <thead>
                <tr>
                  <th>By source</th>
                  <th className="num">Requests</th>
                  <th className="num">Tokens</th>
                  <th className="num">Cost</th>
                </tr>
              </thead>
              <tbody>
                {bySource(rows).map((s) => (
                  <tr key={s.source} data-source={s.source}>
                    <td>{SOURCE_LABEL[s.source]}</td>
                    <td className="num" data-col="requests">{s.requests}</td>
                    <td className="num" data-col="tokens">
                      {count(s.inputTokens)} in, {count(s.outputTokens)} out
                    </td>
                    <td className="num" data-col="cost">
                      {free ? "free" : [sums(s.spent), s.unpriced > 0 ? `unknown (${s.unpriced})` : ""].filter(Boolean).join(", ")}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
      <p className="hint" data-price>
        {price ?? <>No price set {setPrice}</>}
      </p>
      <a
        href="/settings/usage"
        data-usage-link
        onClick={(e) => {
          e.preventDefault();
          onClose();
          showView("settings", "usage");
        }}
      >
        Open the Usage page
      </a>
    </Dialog>
  );
}
