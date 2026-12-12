// The table of the Usage page: one row for each provider and model of the range, the busiest first, with a total row.
import { count, dollars } from "../../usage";
import { SOURCES, SOURCE_LABEL, totalsOf, type TableRow } from "./report";

/** The cost in dollars ("≈" when a part is an estimate from a price) and "unknown" for the requests that had no price (spend.md section 6). */
const cost = (t: TableRow) => [t.costUsd === null ? "" : `${t.estimated > 0 ? "≈ " : ""}${dollars(t.costUsd)}`, t.unpriced > 0 ? `unknown (${t.unpriced})` : ""].filter(Boolean).join(", ");

export default function Table({ table }: { table: TableRow[] }) {
  const total = totalsOf(table);
  const row = (t: TableRow, key: string, className?: string) => (
    <tr key={key} className={className} data-provider={t.provider} data-model={t.model}>
      <td>{t.provider}</td>
      <td>
        {t.model}
        {t.by.voice > 0 && (
          <span className="up-voice-mark" data-mark="voice" title="Used by voice: the live voice model or the voice brain">
            voice
          </span>
        )}
      </td>
      <td className="num" data-col="requests">{t.requests}</td>
      <td className="num" data-col="inputTokens">{count(t.inputTokens)}</td>
      <td className="num" data-col="outputTokens">{count(t.outputTokens)}</td>
      <td className="num" data-col="costUsd">{cost(t)}</td>
      {SOURCES.map((s) => (
        <td className="num" key={s} data-col={s}>
          {t.by[s] || ""}
        </td>
      ))}
    </tr>
  );
  return (
    <div className="up-table-wrap">
      <table className="up-table">
        <thead>
          <tr>
            <th>Provider</th>
            <th>Model</th>
            <th className="num">Requests</th>
            <th className="num">Input</th>
            <th className="num">Output</th>
            <th className="num" title="As the providers report it; ≈ is an estimate from the model's price; unknown: requests to a model with no price">
              Cost
            </th>
            {SOURCES.map((s) => (
              <th className="num" key={s} title={`Requests by ${SOURCE_LABEL[s].toLowerCase()}`}>
                {SOURCE_LABEL[s]}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {table.map((t) => row(t, `${t.provider}/${t.model}`))}
          {row({ ...total, model: "" }, "total", "up-total")}
        </tbody>
      </table>
    </div>
  );
}
