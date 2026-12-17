// The result of a backtest (markets.md section 13.5): a small table, the closes as a line with the fire points marked, and the limits.
import { fmtPct, fmtPrice, type BacktestResult } from "../../markets";
import Spark from "./Spark";

const signed = (x: number) => `${x >= 0 ? "+" : "-"}${Math.abs(x).toFixed(1)} %`;

/** The index in the thinned series nearest to each day a rule fired. */
function marks(r: BacktestResult): number[] {
  const days = r.series.map((p) => Date.parse(p.day));
  const out = new Set<number>();
  for (const f of r.fireList) {
    const t = Date.parse(f.day);
    let best = 0;
    days.forEach((d, i) => {
      if (Math.abs(d - t) < Math.abs(days[best] - t)) best = i;
    });
    out.add(best);
  }
  return [...out];
}

export default function Backtest({ result, error, loading }: { result: BacktestResult | null; error: string; loading: boolean }) {
  if (loading) return <div className="mk-bt hint" data-testid="backtest">Running the backtest...</div>;
  if (error) return <div className="mk-bt bad" data-testid="backtest" role="alert">{error}</div>;
  if (!result) return null;
  return (
    <div className="mk-bt" data-testid="backtest">
      <p className="mk-why">
        <b>Backtest:</b> {result.words}. {result.candles} daily closes, {result.firstDay} to {result.lastDay}. It fired <b data-testid="bt-fires">{result.fires}</b> time{result.fires === 1 ? "" : "s"}.
      </p>
      <Spark values={result.series.map((p) => p.close)} label={`${result.ticker} closes`} marks={marks(result)} wide />
      {result.fires > 0 && (
        <div className="mkset-scroll">
          <table className="mk-table mk-bt-table">
            <thead>
              <tr>
                <th scope="col">After</th>
                <th scope="col">Cases</th>
                <th scope="col">Higher</th>
                <th scope="col">Lower</th>
                <th scope="col">Equal</th>
                <th scope="col">Median</th>
                <th scope="col">Worst</th>
                <th scope="col">Best</th>
              </tr>
            </thead>
            <tbody>
              {result.horizons.map((h) => (
                <tr key={h.days} data-days={h.days}>
                  <th scope="row">{h.days} day{h.days === 1 ? "" : "s"}</th>
                  <td>
                    {h.n}
                    {h.missing > 0 && <span className="hint"> of {h.n + h.missing}</span>}
                  </td>
                  {h.dist && !h.tooFew ? (
                    <>
                      <td>{h.higher}</td>
                      <td>{h.lower}</td>
                      <td>{h.equal}</td>
                      <td>{signed(h.dist.median)}</td>
                      <td>{signed(h.dist.min)}</td>
                      <td>{signed(h.dist.max)}</td>
                    </>
                  ) : (
                    <td colSpan={6} className="hint">
                      {h.n === 0 ? "no case has a close that far after it" : "too few cases to say anything"}
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {result.worstDrawdown20 != null && <div className="hint">Deepest close below the price of the day it fired, within 20 days: {fmtPct(result.worstDrawdown20)}</div>}
      {result.notes.map((n) => (
        <div key={n} className="hint">{n}</div>
      ))}
      {result.fireList.length > 0 && (
        <details className="mk-bt-fires">
          <summary>The days it fired ({result.fires})</summary>
          <ul className="mk-numbers">
            {result.fireList.map((f) => (
              <li key={f.day}>
                {f.day}: close {fmtPrice(f.close)}
              </li>
            ))}
          </ul>
        </details>
      )}
      <div className="hint" data-testid="bt-limits">Fees and slippage are not modelled. Past daily closes only. Not advice.</div>
    </div>
  );
}
