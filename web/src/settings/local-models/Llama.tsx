// The models of the list that run in llama.cpp (local-models.md section 13B.5): downloaded from the Hub with the downloader, every
// shard of a split model, run in KAgent's router. Shown whether or not Ollama runs; Install, progress, Installed and Remove per row.
import { Badge, GroupCard } from "../ui";
import { cardsOf, size, type LlamaServer, type LocalModelsView, type Recommended } from "./api";
import type { Download } from "./library-api";
import { InOldFolder } from "./InOldFolder";

const MB = 1024 * 1024;

export interface LlamaActions {
  busy: boolean;
  install: (repo: string, file: string) => void;
  cancel: (ids: string[]) => void;
  resume: (ids: string[]) => void;
  remove: (m: Recommended) => void;
}

/** The downloads of an entry: its repository, one of its files. */
export function rowsOf(m: Recommended, downloads: Download[]): Download[] {
  const files = m.files ?? [];
  return downloads.filter((d) => d.repo === m.repo && files.includes(d.file));
}

/** Why Install is not offered, or null. */
function cannotInstall(m: Recommended, view: LocalModelsView): string | null {
  if (m.placement?.class !== "tooBig") return null;
  const cards = cardsOf(view);
  const have = cards.length === 0 ? "no graphics card" : cards.length === 1 ? `one card of ${size(cards[0].vramTotalMb)}` : `${cards.length} cards, ${size(cards.reduce((s, c) => s + c.vramTotalMb, 0))} together`;
  return `This machine has ${have}; it needs ${m.needs ?? size(m.vramMb)}`;
}

function Progress({ m, rows, actions }: { m: Recommended; rows: Download[]; actions: LlamaActions }) {
  const total = Math.max(m.sizeMb * MB, rows.reduce((s, d) => s + d.sizeBytes, 0));
  const left = rows.reduce((s, d) => s + Math.max(0, d.sizeBytes - d.doneBytes), 0);
  const pct = total > 0 ? Math.min(100, Math.round(((total - left) / total) * 100)) : 0;
  const stopped = rows.filter((d) => d.state === "paused" || d.state === "failed");
  const running = rows.length > stopped.length;
  const ids = rows.map((d) => d.id);
  return (
    <div className="lm-pull">
      <div className="lm-progress" role="progressbar" aria-label={`Download of ${m.name}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
        <span style={{ width: `${pct}%` }} />
      </div>
      <span className="hint">
        {size((total - left) / MB)} of {size(total / MB)}
        {!running && stopped.some((d) => d.state === "failed") ? ": stopped by a failure" : !running ? ": paused" : ""}
      </span>
      {stopped.length > 0 && (
        <button type="button" disabled={actions.busy} onClick={() => actions.resume(stopped.map((d) => d.id))}>
          Resume
        </button>
      )}
      <button type="button" disabled={actions.busy} onClick={() => actions.cancel(ids)}>
        Cancel
      </button>
    </div>
  );
}

function LlamaRow({ m, view, downloads, actions }: { m: Recommended; view: LocalModelsView; downloads: Download[]; actions: LlamaActions }) {
  const rows = rowsOf(m, downloads);
  const blocked = cannotInstall(m, view);
  const parts = m.files?.length ?? 1;
  const have = m.have ?? 0;
  const inUse = m.usedFor.length > 0;
  const errors = rows.filter((d) => d.state === "failed" && d.error);
  return (
    <div className="lm-row lm-llama" data-id={m.id} data-installed={m.installed ? "1" : "0"} data-place={m.placement?.class}>
      <div className="lm-main">
        <div className="lm-title">
          <span className="lm-name">{m.name}</span>
          {m.installed && <Badge tone="ok">Installed</Badge>}
          {!m.installed && have > 0 && rows.length === 0 && (
            <Badge tone="warn">
              Incomplete: {have} of {parts} parts
            </Badge>
          )}
        </div>
        <div className="lm-meta">
          <code>{m.id}</code>
          <span>{size(m.sizeMb)}</span>
          {m.needs && <span>needs {m.needs}</span>}
          {m.installed && m.preset && <span>router id {m.preset}</span>}
        </div>
        <p className="hint lm-note">{m.note}</p>
        {m.placement?.note && m.placement.class !== "tooBig" && <p className="hint lm-place" data-place={m.placement.class}>{m.placement.note}</p>}
        {errors.map((d) => (
          <p key={d.id} className="lm-error" role="alert">
            {d.file}: {d.error}
          </p>
        ))}
      </div>
      <div className="lm-side">
        <div className="lm-actions">
          {rows.length > 0 && <Progress m={m} rows={rows} actions={actions} />}
          {rows.length === 0 && !m.installed && m.inOldFolder && <InOldFolder what={m.name} from={m.inOldFolder} />}
          {rows.length === 0 && !m.installed && !m.inOldFolder && m.repo && m.file && (
            <button type="button" className="primary" disabled={actions.busy || blocked !== null} title={blocked ?? `Download ${m.name} from the Hub`} onClick={() => actions.install(m.repo as string, m.file as string)}>
              Install
            </button>
          )}
          {rows.length === 0 && have > 0 && (
            <button type="button" className="danger" disabled={actions.busy || inUse} title={inUse ? "Set as something in Settings: choose another model for that first" : `Remove ${m.name} from this machine`} onClick={() => actions.remove(m)}>
              Remove
            </button>
          )}
        </div>
        {blocked && rows.length === 0 && !m.installed && <p className="hint lm-why">{blocked}</p>}
      </div>
    </div>
  );
}

export default function Llama({ view, downloads, llama, actions }: { view: LocalModelsView; downloads: Download[]; llama: LlamaServer | null; actions: LlamaActions }) {
  const rows = view.recommended.filter((m) => m.engine === "llama");
  if (rows.length === 0) return null;
  return (
    <GroupCard title="Models for llama.cpp" description="Downloaded from the Hugging Face Hub with their measured settings and run in llama.cpp by KAgent; Ollama is not needed.">
      {llama && !llama.installed && llama.hint && <p className="hint lm-llama-hint">{llama.hint}</p>}
      <div className="lm-list" role="list" aria-label="Models for llama.cpp">
        {rows.map((m) => (
          <LlamaRow key={m.id} m={m} view={view} downloads={downloads} actions={actions} />
        ))}
      </div>
    </GroupCard>
  );
}
