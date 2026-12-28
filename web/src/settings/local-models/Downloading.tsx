// "Downloading" on Download models (local-models.md sections 11 and 13B.5): what is coming down, first on the page and only
// while there is something. The shards of one llama.cpp entry are one row; Ollama's pulls are listed with the rest.
import ProgressRow from "../parts/ProgressRow";
import { GroupCard } from "../ui";
import { size, type LocalModelsView, type Pull } from "./api";
import type { Download, DownloadState } from "./library-api";
import { rowsOf } from "./recommended";

const MB = 1024 * 1024;
const bytes = (n: number) => size(n / MB);

export interface DownloadActions {
  busy: boolean;
  pause: (ids: string[]) => void;
  resume: (ids: string[]) => void;
  cancel: (ids: string[]) => void;
  /** Ollama's pull of a model of the list. */
  cancelPull: (id: string) => void;
}

const NOTE: Record<DownloadState, string> = { queued: "Waiting", downloading: "", paused: "", verifying: "Checking the checksum", failed: "" };

const stateOf = (d: Download) => (d.state === "paused" ? "paused" : d.state === "failed" ? "failed" : "running");
const pausable = (rows: Download[]) => rows.filter((d) => d.state === "downloading" && !d.capped).map((d) => d.id);

function Errors({ rows }: { rows: Download[] }) {
  return rows
    .filter((d) => d.error)
    .map((d) => (
      <p key={d.id} className="lm-error" role="alert">
        {d.file}: {d.error}
      </p>
    ));
}

/** One llama.cpp entry: every shard in one bar. */
function Entry({ name, sizeMb, rows, actions }: { name: string; sizeMb: number; rows: Download[]; actions: DownloadActions }) {
  const total = Math.max(sizeMb * MB, rows.reduce((s, d) => s + d.sizeBytes, 0));
  const left = rows.reduce((s, d) => s + Math.max(0, d.sizeBytes - d.doneBytes), 0);
  const stopped = rows.filter((d) => d.state === "paused" || d.state === "failed");
  const running = rows.length > stopped.length;
  // With a shard stopped the row offers Resume, whether or not another one still runs.
  const state = stopped.some((d) => d.state === "failed") ? "failed" : stopped.length > 0 ? "paused" : "running";
  const pause = pausable(rows);
  return (
    <div className="lm-download" data-name={name} data-state={state === "running" ? "downloading" : state}>
      <ProgressRow
        name={name}
        done={total - left}
        total={total}
        format={bytes}
        state={state}
        note={!running && state === "failed" ? "stopped by a failure" : undefined}
        busy={actions.busy}
        onPause={pause.length > 0 ? () => actions.pause(pause) : undefined}
        onResume={stopped.length > 0 ? () => actions.resume(stopped.map((d) => d.id)) : undefined}
        onCancel={() => actions.cancel(rows.map((d) => d.id))}
      />
      <Errors rows={rows} />
    </div>
  );
}

function One({ d, actions }: { d: Download; actions: DownloadActions }) {
  return (
    <div className="lm-download" data-id={d.id} data-state={d.state}>
      <ProgressRow
        name={d.file}
        title={`${d.repo}/${d.file}`}
        done={d.doneBytes}
        total={d.sizeBytes > 0 ? d.sizeBytes : null}
        format={bytes}
        state={stateOf(d)}
        note={[NOTE[d.state], d.repo].filter(Boolean).join(" - ")}
        busy={actions.busy}
        onPause={pausable([d]).length > 0 ? () => actions.pause([d.id]) : undefined}
        onResume={() => actions.resume([d.id])}
        onCancel={d.state === "verifying" ? undefined : () => actions.cancel([d.id])}
      />
      <Errors rows={[d]} />
    </div>
  );
}

function PullRow({ pull, name, actions }: { pull: Pull; name: string; actions: DownloadActions }) {
  if (pull.state === "failed")
    return (
      <div className="lm-download lm-pull-failed" data-pull={pull.id} data-state="failed">
        <p className="lm-error" role="alert">
          {name}: Download failed: {pull.error}
        </p>
        <button type="button" disabled={actions.busy} aria-label={`Dismiss ${name}`} onClick={() => actions.cancelPull(pull.id)}>
          Dismiss
        </button>
      </div>
    );
  return (
    <div className="lm-download" data-pull={pull.id} data-state={pull.state}>
      <ProgressRow
        name={name}
        title={pull.id}
        done={pull.doneMb}
        total={pull.totalMb > 0 ? pull.totalMb : null}
        format={size}
        state="running"
        note={pull.state === "queued" ? "Waiting for the download before it" : "Ollama"}
        onCancel={() => actions.cancelPull(pull.id)}
      />
    </div>
  );
}

export default function Downloading({ view, downloads, actions }: { view: LocalModelsView | null; downloads: Download[]; actions: DownloadActions }) {
  const entries = (view?.recommended ?? []).map((m) => ({ m, rows: rowsOf(m, downloads) })).filter((e) => e.rows.length > 0);
  const grouped = new Set(entries.flatMap((e) => e.rows.map((d) => d.id)));
  const rest = downloads.filter((d) => !grouped.has(d.id));
  const pulls = view?.pulls ?? [];
  if (entries.length + rest.length + pulls.length === 0) return null;
  return (
    <GroupCard title="Downloading" description="Pause keeps what came down. Cancel stops and deletes the part that was downloaded.">
      {entries.map((e) => (
        <Entry key={e.m.id} name={e.m.name} sizeMb={e.m.sizeMb} rows={e.rows} actions={actions} />
      ))}
      {rest.map((d) => (
        <One key={d.id} d={d} actions={actions} />
      ))}
      {pulls.map((p) => (
        <PullRow key={p.id} pull={p} name={view?.recommended.find((m) => m.id === p.id)?.name ?? p.id} actions={actions} />
      ))}
    </GroupCard>
  );
}
