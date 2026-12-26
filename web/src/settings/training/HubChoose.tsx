// The choice before the click (datasets.md section 12): the source, the files, the columns, the owner's own tick of the licence, and Download.
// The page offers what the daemon listed and sends what is chosen; whatever the daemon refuses, it says in its own sentence.
import { useState } from "react";
import Select from "../Select";
import { Badge } from "../ui";
import { bytes, hubApi, type DownloadBody, type HubFile, type Item, type Limits, type Mapping, type Preview, type Source } from "./hub-api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
const GB = 1024 ** 3;

function FileList({ files, chosen, toggle }: { files: HubFile[]; chosen: string[]; toggle: (path: string, on: boolean) => void }) {
  return (
    <ul className="tr-list td-hub-files" data-testid="hub-files">
      {files.map((f) => (
        <li key={f.path} data-path={f.path}>
          <label className="tr-check td-hub-wrap">
            <input type="checkbox" checked={chosen.includes(f.path)} onChange={(e) => toggle(f.path, e.target.checked)} aria-label={`Download ${f.path}`} /> {f.path}
          </label>
          <span className="hint">{bytes(f.size)}</span>
          {f.config && <span className="hint td-hub-wrap">{f.config} / {f.split ?? ""}</span>}
          <Badge tone="neutral">{f.format}</Badge>
        </li>
      ))}
    </ul>
  );
}

function NotOffered({ p }: { p: Preview }) {
  if (p.notOfferedCount === 0 && p.notOffered.length === 0) return null;
  const more = p.notOfferedCount - p.notOffered.length;
  return (
    <details className="td-hub-notoffered" data-testid="hub-not-offered">
      <summary>Not offered ({p.notOfferedCount})</summary>
      <ul className="tr-list">
        {p.notOffered.map((n, i) => (
          <li key={i}>
            <span className="td-hub-wrap">{n.path}</span>
            <span className="hint">{bytes(n.size)}</span>
            <span className="hint td-hub-wrap">{n.reason}</span>
          </li>
        ))}
      </ul>
      {more > 0 && <p className="hint">and {more} more</p>}
    </details>
  );
}

const NONE = "";

function Column({ label, value, names, optional, onChange }: { label: string; value: string; names: string[]; optional?: boolean; onChange: (v: string) => void }) {
  const known = names.includes(value) || value === NONE;
  if (names.length === 0) {
    return (
      <label className="td-hub-col">
        <span>{label}</span>
        <input aria-label={label} value={value} placeholder={optional ? "(none)" : "column name"} onChange={(e) => onChange(e.target.value)} />
      </label>
    );
  }
  return (
    <div className="td-hub-col">
      <span>{label}</span>
      <Select aria-label={label} value={value} onChange={(e) => onChange(e.target.value)}>
        {optional && <option value={NONE}>(none)</option>}
        {!known && <option value={value}>{value}</option>}
        {names.map((n) => (
          <option key={n} value={n}>
            {n}
          </option>
        ))}
      </Select>
    </div>
  );
}

function Columns({ m, set, names }: { m: Mapping; set: (m: Mapping) => void; names: string[] }) {
  return (
    <div className="td-hub-section" data-testid="hub-mapping">
      <h4>Columns</h4>
      <div className="td-hub-cols">
        <Column label="Instruction column" value={m.instruction} names={names} onChange={(v) => set({ ...m, instruction: v })} />
        <Column label="Solution column" value={m.solution} names={names} onChange={(v) => set({ ...m, solution: v })} />
        <Column label="Tests column" value={m.tests ?? NONE} names={names} optional onChange={(v) => set({ ...m, tests: v === NONE ? null : v })} />
        <Column label="Explanation column" value={m.explanation ?? NONE} names={names} optional onChange={(v) => set({ ...m, explanation: v === NONE ? null : v })} />
      </div>
      <p className="hint">KAgent trains Rust tasks: rows need an instruction and a Rust solution; others are dropped.</p>
    </div>
  );
}

export default function HubChoose({ p, limits, onStarted }: { p: Preview; limits: Limits | null; onStarted: (item: Item) => void }) {
  const [source, setSource] = useState<Source>("repo");
  const view = source === "parquet" && p.parquetFiles ? p.parquetFiles : p.repoFiles;
  const [chosen, setChosen] = useState<string[]>(p.repoFiles.files.slice(0, 1).map((f) => f.path));
  const [mapping, setMapping] = useState<Mapping>(p.mappingGuess);
  const [read, setRead] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const pickSource = (s: Source) => {
    setSource(s);
    const files = s === "parquet" && p.parquetFiles ? p.parquetFiles.files : p.repoFiles.files;
    setChosen(files.slice(0, 1).map((f) => f.path));
  };
  const total = view.files.filter((f) => chosen.includes(f.path)).reduce((a, f) => a + f.size, 0);
  const warn = limits !== null && total > limits.warnGb * GB;
  const names = p.viewer.features.map((f) => f.name);

  const start = () => {
    const body: DownloadBody = {
      previewId: p.previewId,
      source,
      files: chosen,
      mapping: { instruction: mapping.instruction, solution: mapping.solution, ...(mapping.tests ? { tests: mapping.tests } : {}), ...(mapping.explanation ? { explanation: mapping.explanation } : {}) },
      licenceRead: read,
    };
    setBusy(true);
    setError(null);
    hubApi
      .download(body)
      .then((r) => {
        onStarted(r.item);
        setRead(false);
      })
      .catch((e: unknown) => {
        setError(reason(e));
      })
      .finally(() => {
        setBusy(false);
      });
  };

  return (
    <div className="td-hub-choose" data-testid="hub-choose">
      <div className="td-hub-section">
        <h4>Files</h4>
        {p.parquetFiles && (
          <div className="row" role="radiogroup" aria-label="Source">
            <label className="tr-check">
              <input type="radio" name="hub-source" checked={source === "repo"} onChange={() => pickSource("repo")} /> Files of the repository at {p.revision.slice(0, 12)}
            </label>
            <label className="tr-check">
              <input type="radio" name="hub-source" checked={source === "parquet"} onChange={() => pickSource("parquet")} /> Converted Parquet
            </label>
          </div>
        )}
        {view.files.length === 0 ? <p className="hint">No file of this source can be downloaded.</p> : <FileList files={view.files} chosen={chosen} toggle={(path, on) => setChosen(on ? [...chosen, path] : chosen.filter((c) => c !== path))} />}
        <p className="hint" data-testid="hub-total">
          Chosen: {chosen.length} {chosen.length === 1 ? "file" : "files"}, {bytes(total)}. Free in {p.modelsDir}: {p.freeBytes != null ? bytes(p.freeBytes) : "not known"}.
        </p>
        {warn && <p className="hint" data-testid="hub-warn">A run takes at most 20 000 rows of a dataset; the first file usually holds more than that.</p>}
        {p.listingCut && <p className="hint">The listing has more than 10 000 entries: the first 10 000 are shown.</p>}
        <NotOffered p={p} />
      </div>
      <Columns m={mapping} set={setMapping} names={names} />
      <label className="tr-check" data-testid="hub-licence-tick">
        <input type="checkbox" checked={read} onChange={(e) => setRead(e.target.checked)} /> I have read the licence and may use this data
      </label>
      <div className="row">
        <button className="primary" disabled={!read || chosen.length === 0 || busy} onClick={start}>
          Download
        </button>
        {busy && <span className="hint">Starting...</span>}
      </div>
      {error && <p className="ui-inline-bad td-hub-wrap" role="alert" data-testid="hub-download-error">{error}</p>}
    </div>
  );
}
