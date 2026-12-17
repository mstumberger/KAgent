// Settings -> Usage (usage.md section 13): what was used, by provider and model, for a range of days; a bar for each day, the table, the
// limits now, and the table as CSV or JSON. The daemon is asked for the report; the export is written by the browser.
import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "../../api";
import { LimitBar } from "../../components/UsageCard";
import { count, dollars, refreshUsage, useUsage } from "../../usage";
import Select from "../Select";
import { EmptyState, GroupCard } from "../ui";
import Chart from "./Chart";
import Spend from "./Spend";
import LiveNotReportedCard from "./LiveNotReported";
import Table from "./Table";
import { download, isoDay, monthOptions, rangeOf, rangeWords, tableOf, toCsv, toJson, totalsOf, type Metric, type RangeKind, type LiveNotReported, type ReportRow } from "./report";
import "./usage-page.css";

const KINDS: { id: RangeKind; label: string }[] = [
  { id: "today", label: "Today" },
  { id: "7d", label: "7 days" },
  { id: "30d", label: "30 days" },
  { id: "month", label: "Month" },
];

/** What the last read said, and for which range: an answer for another range is the loading line. */
type Read = { key: string; state: "error"; message: string } | { key: string; state: "ready"; rows: ReportRow[]; live: LiveNotReported[] };

export default function UsagePage() {
  const [today] = useState(() => new Date());
  const [kind, setKind] = useState<RangeKind>("7d");
  const [month, setMonth] = useState(() => monthOptions(today)[0].value);
  const [metric, setMetric] = useState<Metric>("requests");
  const [last, setRead] = useState<Read | null>(null);
  const usage = useUsage();
  const range = useMemo(() => rangeOf(kind, today, month), [kind, today, month]);
  // The report is read again when what was used today changes (a `usageChanged` moved the counters), when the range includes today.
  const moved = usage?.providers.map((p) => `${p.id}:${p.today.requests}`).join(",") ?? "";

  const key = `${range.from}/${range.to}`;
  const read = last?.key === key ? last : null;
  const load = useCallback(() => {
    let live = true;
    api.get<{ rows: ReportRow[]; liveNotReported?: LiveNotReported[] }>(`/api/usage/report?from=${range.from}&to=${range.to}`).then(
      (r) => live && setRead({ key, state: "ready", rows: r.rows, live: r.liveNotReported ?? [] }),
      (e: unknown) => live && setRead({ key, state: "error", message: e instanceof Error ? e.message : String(e) }),
    );
    return () => {
      live = false;
    };
  }, [range.from, range.to, key]);

  useEffect(() => {
    void refreshUsage();
  }, []);
  useEffect(() => {
    return load();
  }, [load]);
  // A count that moved (a `usageChanged`) reads the report again, keeping the old numbers on screen until the new ones come. Not while
  // the first read is out, and not after an error: Retry is the owner's.
  const shown = last?.key === key && last.state === "ready";
  useEffect(() => {
    return shown ? load() : undefined;
  }, [moved]); // eslint-disable-line react-hooks/exhaustive-deps

  const rows = useMemo(() => (read?.state === "ready" ? read.rows : []), [read]);
  const table = useMemo(() => tableOf(rows), [rows]);
  const total = totalsOf(table);
  const limited = (usage?.providers ?? []).filter((p) => !p.local && p.limits.length > 0);
  const name = `kagent-usage-${range.from}_${range.to}`;

  return (
    <>
      <GroupCard title="Range" description={`${rangeWords(range)}, in this machine's time zone (${Intl.DateTimeFormat().resolvedOptions().timeZone}).`}>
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
        </div>
      </GroupCard>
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
      {read?.state === "ready" && table.length === 0 && (
        <div data-state="empty">
          <EmptyState title="Nothing used in this range yet." hint="Answers of your models show here as they are counted." />
        </div>
      )}
      {read?.state === "ready" && table.length > 0 && (
        <>
          <GroupCard title="Totals">
            <div className="up-totals" data-totals="true">
              <span data-total="requests">{total.requests} requests</span>
              <span data-total="input">{count(total.inputTokens)} tokens in</span>
              <span data-total="output">{count(total.outputTokens)} tokens out</span>
              {total.costUsd !== null && (
                <span data-total="cost" title="As the providers report it, else estimated from the model's price (≈)">
                  {total.estimated > 0 ? `≈ ${dollars(total.costUsd)} spent, partly estimated from prices` : `${dollars(total.costUsd)} spent, as the providers report it`}
                </span>
              )}
              {total.unpriced > 0 && <span data-total="unpriced">{total.unpriced} requests of unknown cost (no price)</span>}
            </div>
          </GroupCard>
          <GroupCard title="By day" description="Who used it: chat, voice, subagents, tasks and the rest.">
            <div className="up-range" role="group" aria-label="Chart shows">
              {(["requests", "tokens"] as Metric[]).map((m) => (
                <button key={m} type="button" className={metric === m ? "primary" : ""} aria-pressed={metric === m} data-metric={m} onClick={() => setMetric(m)}>
                  {m === "requests" ? "Requests" : "Tokens"}
                </button>
              ))}
            </div>
            <Chart rows={rows} days={range.days} metric={metric} />
          </GroupCard>
          <GroupCard title="By provider and model">
            <Table table={table} />
          </GroupCard>
        </>
      )}
      {read?.state === "ready" && read.live.length > 0 && <LiveNotReportedCard sessions={read.live} />}
      <Spend from={range.from} to={range.to} moved={moved} />
      <GroupCard title="Limits now" description="What each provider says is left, and the limits you typed (counted by KAgent).">
        {limited.length === 0 ? (
          <p className="hint" data-limits="none">
            No provider has said a limit yet.
          </p>
        ) : (
          limited.map((p) => (
            <section key={p.id} className="up-limits" data-provider={p.id}>
              <h4 className="up-provider">{p.name}</h4>
              {p.limits.map((l) => (
                <LimitBar key={l.id} limit={l} />
              ))}
            </section>
          ))
        )}
      </GroupCard>
      <GroupCard title="Export" description="The table as shown, with numbers only: no key and no text of any prompt. The browser writes the file.">
        <div className="row">
          <button type="button" data-export="csv" disabled={table.length === 0} onClick={() => download(`${name}.csv`, toCsv(table), "text/csv")}>
            Export CSV
          </button>
          <button type="button" data-export="json" disabled={table.length === 0} onClick={() => download(`${name}.json`, toJson(range, table), "application/json")}>
            Export JSON
          </button>
        </div>
        <span className="hint">{isoDay(today) >= range.from && isoDay(today) <= range.to ? "The range includes today: the numbers are as of now." : ""}</span>
      </GroupCard>
    </>
  );
}
