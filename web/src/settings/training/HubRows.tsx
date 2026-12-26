// The first rows of a split as plain text (datasets.md sections 7 and 12), with a picker for another split. The daemon already cut every cell and
// wrote control and bidirectional characters as \u{XXXX}; the page only draws the text it is given, and marks a cut cell.
import { useRef, useState } from "react";
import Select from "../Select";
import { hubApi, isRows, type Preview, type RowsView, type ViewerView } from "./hub-api";
import { ViewerState } from "./HubPreview";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));

function RowsTable({ r }: { r: RowsView }) {
  return (
    <div className="td-hub-scroll">
      <table className="tr-table td-hub-rows" data-testid="hub-rows">
        <thead>
          <tr>
            {r.columns.map((c, i) => (
              <th key={i}>{c}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {r.rows.map((row, i) => (
            <tr key={i}>
              {row.map((cell, j) => (
                <td key={j}>
                  <span className="td-hub-cell">{cell.text}</span>
                  {cell.cut && <span className="td-hub-cut"> [cut]</span>}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export default function HubRows({ p }: { p: Preview }) {
  const [rows, setRows] = useState<RowsView | null>(p.firstRows);
  const [why, setWhy] = useState<string | null>(p.rowsReason);
  const [viewer, setViewer] = useState<ViewerView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const asked = useRef(0);
  const first = p.firstRows;
  // The picker holds the index of a split of the viewer's list, so no name from the Hub is ever used as a key or a value.
  const at = first ? p.viewer.splits.findIndex((s) => s.config === first.config && s.split === first.split) : 0;
  const [pick, setPick] = useState(String(Math.max(at, 0)));

  const choose = (value: string) => {
    setPick(value);
    const s = p.viewer.splits[Number(value)];
    if (!s) return;
    const n = ++asked.current;
    setBusy(true);
    setError(null);
    hubApi
      .rows(p.previewId, s.config, s.split)
      .then((a) => {
        if (n !== asked.current) return;
        if (isRows(a)) {
          setRows(a);
          setViewer(null);
          setWhy(null);
        } else {
          setRows(null);
          setViewer(a.viewer);
        }
      })
      .catch((e: unknown) => {
        if (n === asked.current) setError(reason(e));
      })
      .finally(() => {
        if (n === asked.current) setBusy(false);
      });
  };

  if (!rows && !why && !viewer && p.viewer.splits.length === 0) return null;
  return (
    <div className="td-hub-section" data-testid="hub-first-rows">
      <h4>First rows</h4>
      {p.viewer.splits.length > 1 && (
        <div className="row">
          <Select aria-label="Split to look at" value={pick} disabled={busy} onChange={(e) => choose(e.target.value)}>
            {p.viewer.splits.map((s, i) => (
              <option key={i} value={String(i)}>
                {s.config} / {s.split}
              </option>
            ))}
          </Select>
          {busy && <span className="hint">Asking the viewer...</span>}
        </div>
      )}
      {error && <p className="ui-inline-bad td-hub-wrap" data-testid="hub-rows-error">{error}</p>}
      {rows && <RowsTable r={rows} />}
      {rows?.truncated && <p className="hint">The viewer's answer was cut: more rows or columns exist.</p>}
      {!rows && why && <p className="hint td-hub-wrap" data-testid="hub-rows-why">{why}</p>}
      {viewer && (viewer.state === "ok" ? <p className="hint">The viewer gave no rows for this split.</p> : <ViewerState v={viewer} />)}
    </div>
  );
}
