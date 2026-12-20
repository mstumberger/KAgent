// The sources of a new run beyond the shipped taxonomy (training.md section 18.7): folders of the owner's code, checked before they are added, with the
// confirmation for a teacher that is not on this machine, and the datasets on disk with their licences.
import { useEffect, useState } from "react";
import { Badge, Field, GroupCard } from "../ui";
import Select from "../Select";
import { trainingApi, type CodePreview, type Dataset, type LeftOut, type Licence, type RunConfig, type RunSources, type TeacherInfo } from "./api";

const reason = (e: unknown) => (e instanceof Error ? e.message : String(e));
type Patch = (patch: Partial<RunConfig>) => void;

/** `sources` as the lists say. */
export function sourcesOf(c: Pick<RunConfig, "code" | "datasets">): string[] {
  return ["taxonomy", ...(c.code.length > 0 ? ["code"] : []), ...(c.datasets.length > 0 ? ["dataset"] : [])];
}

/** The counts left out, as words. */
export function leftOutWords(l: LeftOut): string {
  const parts = (["name", "ignored", "link", "unreadable", "size", "binary", "secret"] as const).filter((k) => l[k] > 0).map((k) => `${l[k]} ${k}`);
  return parts.length > 0 ? `left out: ${parts.join(", ")}` : "nothing left out";
}

/** Whether excerpts sent to this teacher leave this machine (training.md section 18.3: only loopback is this machine; the network is not). */
export const away = (t: TeacherInfo | null) => !!t && !t.teacher.onThisMachine;

/** Whether every folder is confirmed for this teacher (a tick given for another teacher does not count). */
export const confirmed = (cfg: RunConfig, t: TeacherInfo | null) => !away(t) || cfg.code.every((f) => f.sendToTeacher === t?.teacher.modelRef);

/** The owner's confirmation per folder, for a teacher that is not on this machine. */
export function Confirmations({ cfg, set, teacher }: { cfg: RunConfig; set: Patch; teacher: TeacherInfo | null }) {
  if (!teacher || !away(teacher) || cfg.code.length === 0) return null;
  const ref = teacher.teacher.modelRef;
  const where = teacher.teacher.local ? `${teacher.teacher.name}, another machine on your network` : teacher.teacher.name;
  return (
    <div className="tr-confirm" data-testid="code-confirm">
      {cfg.code.map((f, i) => (
        <label key={f.folder} className="tr-check">
          <input type="checkbox" checked={f.sendToTeacher === ref} onChange={(e) => set({ code: cfg.code.map((g, j) => (j === i ? { ...g, sendToTeacher: e.target.checked ? ref : null } : g)) })} /> Send excerpts of {f.folder} to {where} (it leaves this machine)
        </label>
      ))}
    </div>
  );
}

function CodeFolders({ cfg, set, teacher }: { cfg: RunConfig; set: Patch; teacher: TeacherInfo | null }) {
  const [folder, setFolder] = useState("");
  const [preview, setPreview] = useState<CodePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const check = () => {
    setError(null);
    setPreview(null);
    trainingApi
      .previewCode(folder.trim())
      .then((p) => {
        setPreview(p);
      })
      .catch((e: unknown) => {
        setError(reason(e));
      });
  };
  const add = (p: CodePreview) => {
    if (cfg.code.some((f) => f.folder === p.folder)) return;
    const code = [...cfg.code, { folder: p.folder, sendToTeacher: null }];
    set({ code, codeShare: cfg.codeShare || 20, sources: sourcesOf({ code, datasets: cfg.datasets }) });
    setPreview(null);
    setFolder("");
  };
  const remove = (i: number) => {
    const code = cfg.code.filter((_, j) => j !== i);
    set({ code, codeShare: code.length > 0 ? cfg.codeShare : 0, sources: sourcesOf({ code, datasets: cfg.datasets }) });
  };
  return (
    <div className="tr-source" data-testid="code-source">
      <h4>Your own code</h4>
      <p className="hint">The teacher imitates the style of short excerpts of your .rs files; they never become training rows. Only files git tracks are read, and a file with a key, a secret-looking name or a secret in it is left out whole.</p>
      <div className="row">
        <input aria-label="Code folder" placeholder="/home/you/src/project" value={folder} onChange={(e) => setFolder(e.target.value)} />
        <button disabled={!folder.trim()} onClick={check}>
          Check folder
        </button>
      </div>
      {error && <p className="ui-inline-bad" data-testid="code-error">{error}</p>}
      {preview && (
        <div className="tr-cell" data-testid="code-preview">
          <span>
            {preview.usable} of {preview.tracked} tracked .rs files can be used; {leftOutWords(preview.leftOut)}{preview.notRead > 0 ? `; ${preview.notRead} not read (${preview.usable} are enough)` : ""}.
          </span>
          <button className="primary" onClick={() => add(preview)}>
            Add folder
          </button>
        </div>
      )}
      {cfg.code.length > 0 && (
        <ul className="tr-list" data-testid="code-folders">
          {cfg.code.map((f, i) => (
            <li key={f.folder}>
              <span>{f.folder}</span>
              <button onClick={() => remove(i)}>Remove</button>
            </li>
          ))}
        </ul>
      )}
      <Confirmations cfg={cfg} set={set} teacher={teacher} />
      {cfg.code.length > 0 && (
        <Field label="Share of the prompts" hint="10 to 50 % of the teacher's prompts carry an excerpt; held-out tasks never do.">
          <input type="number" aria-label="Share of the prompts" min={10} max={50} step={10} value={cfg.codeShare} onChange={(e) => set({ codeShare: Number(e.target.value) })} />
        </Field>
      )}
    </div>
  );
}

function Datasets({ cfg, set }: { cfg: RunConfig; set: Patch }) {
  const [list, setList] = useState<Dataset[]>([]);
  const [licences, setLicences] = useState<Licence[]>([]);
  const [path, setPath] = useState("");
  const [licence, setLicence] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [tick, setTick] = useState(0);
  useEffect(() => {
    let open = true;
    trainingApi
      .datasets()
      .then((d) => {
        if (open) {
          setList(d.datasets);
          setLicences(d.licences);
        }
      })
      .catch((e: unknown) => {
        if (open) setError(reason(e));
      });
    return () => {
      open = false;
    };
  }, [tick]);
  const add = () => {
    setError(null);
    trainingApi
      .addDataset(path.trim(), licence || null)
      .then(() => {
        setPath("");
        setLicence("");
        setTick((t) => t + 1);
      })
      .catch((e: unknown) => {
        setError(reason(e));
      });
  };
  const use = (id: string, on: boolean) => {
    const datasets = on ? [...cfg.datasets, { id, max: 1000 }] : cfg.datasets.filter((d) => d.id !== id);
    set({ datasets, sources: sourcesOf({ code: cfg.code, datasets }) });
  };
  const setMax = (id: string, max: number) => set({ datasets: cfg.datasets.map((d) => (d.id === id ? { ...d, max } : d)) });
  return (
    <div className="tr-source" data-testid="dataset-source">
      <h4>Datasets</h4>
      <p className="hint">Files of yours, .jsonl or .json, each row with an instruction and a solution. Their rows are checked like every sample and are never held out.</p>
      {list.length > 0 && (
        <ul className="tr-list" data-testid="datasets">
          {list.map((d) => {
            const chosen = cfg.datasets.find((x) => x.id === d.id);
            return (
              <li key={d.id} data-id={d.id}>
                <label className="tr-check">
                  <input type="checkbox" aria-label={`Use ${d.name}`} checked={!!chosen} onChange={(e) => use(d.id, e.target.checked)} /> {d.name}
                </label>
                {d.licence ? <Badge tone="ok">{d.licence}</Badge> : <Badge tone="warn">unknown licence</Badge>}
                <span className="hint">{d.rows} rows</span>
                {chosen && <input type="number" aria-label={`Rows of ${d.name}`} min={1} max={20000} value={chosen.max} onChange={(e) => setMax(d.id, Number(e.target.value))} />}
              </li>
            );
          })}
        </ul>
      )}
      <div className="row">
        <input aria-label="Dataset path" placeholder="/home/you/data/tasks.jsonl" value={path} onChange={(e) => setPath(e.target.value)} />
        <Select aria-label="Licence" value={licence} onChange={(e) => setLicence(e.target.value)}>
          <option value="">(read from its files)</option>
          {licences.map((l) => (
            <option key={l.id} value={l.id}>
              {l.id}
            </option>
          ))}
        </Select>
        <button disabled={!path.trim()} onClick={add}>
          Add dataset
        </button>
      </div>
      {error && <p className="ui-inline-bad" data-testid="dataset-error">{error}</p>}
    </div>
  );
}

export default function Sources({ cfg, set, teacher }: { cfg: RunConfig; set: Patch; teacher: TeacherInfo | null }) {
  return (
    <>
      <CodeFolders cfg={cfg} set={set} teacher={teacher} />
      <Datasets cfg={cfg} set={set} />
    </>
  );
}

/** The lines of the summary: what a hosted teacher would see, and the datasets. */
export function SourcesSummary({ cfg, teacher }: { cfg: RunConfig; teacher: TeacherInfo | null }) {
  const [known, setKnown] = useState<Dataset[]>([]);
  const used = cfg.datasets.length > 0;
  useEffect(() => {
    if (!used) return;
    let open = true;
    trainingApi
      .datasets()
      .then((d) => {
        if (open) setKnown(d.datasets);
      })
      .catch(() => {
        if (open) setKnown([]);
      });
    return () => {
      open = false;
    };
  }, [used]);
  const sent = away(teacher) ? cfg.code.map((f) => f.folder) : [];
  const words = (id: string, max: number) => {
    const d = known.find((k) => k.id === id);
    return `${d?.name ?? id}, ${max} rows, ${d?.licence ?? "unknown licence"}`;
  };
  return (
    <>
      <dt>Your code</dt>
      <dd data-testid="leaves">{cfg.code.length === 0 ? "None" : sent.length > 0 ? `The teacher would see: ${sent.join(", ")} (it is not on this machine)` : "Nothing leaves this machine"}</dd>
      {cfg.datasets.length > 0 && (
        <>
          <dt>Datasets</dt>
          <dd data-testid="summary-datasets">{cfg.datasets.map((d) => words(d.id, d.max)).join("; ")}</dd>
        </>
      )}
    </>
  );
}

/** A run's Sources block, from its `sources.json`. */
export function RunSourcesCard({ s }: { s: RunSources }) {
  return (
    <GroupCard title="Sources" description="What this run read beyond the shipped taxonomy, as it was at Start.">
      <ul className="tr-list" data-testid="run-sources">
        {s.code.map((c) => (
          <li key={c.folder}>
            <span>{c.folder}</span>
            <span className="hint">
              {c.files} of {c.tracked} .rs files used; {leftOutWords(c.leftOut)}; {c.sentTo ? `excerpts sent to ${c.sentTo}` : "nothing left this machine"}
            </span>
          </li>
        ))}
        {s.datasets.map((d) => (
          <li key={d.id}>
            <span>{d.name}</span>
            {d.licence ? <Badge tone="ok">{d.licence}</Badge> : <Badge tone="warn">unknown licence</Badge>}
            <span className="hint">{d.rows} rows</span>
          </li>
        ))}
      </ul>
    </GroupCard>
  );
}
