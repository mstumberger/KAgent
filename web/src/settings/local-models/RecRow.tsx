// One model of the recommended list on one line: name, job, fit, size, runtime and one action. The id and the note are in
// the name's tooltip, the reason of the fit in the fit's. A failure is said under the line.
import { Badge } from "../ui";
import { size, type LocalModelsView, type Recommended } from "./api";
import { InOldFolder } from "./InOldFolder";
import { JOBS, USED } from "./jobs";
import type { Download } from "./library-api";
import MoreMenu from "./MoreMenu";
import OllamaMenu, { type OllamaActions } from "./OllamaMenu";
import { OLLAMA_STORE } from "./ollama-store";
import { fitOf, rowsOf, runtimeOf } from "./recommended";

export interface RecActions {
  busy: boolean;
  install: (repo: string, file: string) => void;
  /** Ask, then unload and delete a llama.cpp entry. */
  removeLlama: (m: Recommended) => void;
  ollama: OllamaActions;
}

const WORDS = { queued: "Waiting", downloading: "Downloading", verifying: "Downloading", paused: "Paused", failed: "Failed" };

function Action({ m, view, rows, actions }: { m: Recommended; view: LocalModelsView; rows: Download[]; actions: RecActions }) {
  const pull = view.pulls.find((p) => p.id === m.id);
  if (m.engine === "llama") {
    const have = m.have ?? 0;
    if (rows.length > 0) {
      const running = rows.find((d) => d.state !== "paused" && d.state !== "failed");
      return <span className="hint">{WORDS[(running ?? rows.find((d) => d.state === "failed") ?? rows[0]).state]}</span>;
    }
    const inUse = m.usedFor.length > 0;
    return (
      <>
        {!m.installed && !m.inOldFolder && m.repo && m.file && !fitOf(m, view).blocked && (
          <button type="button" className="primary" disabled={actions.busy} title={`Download ${m.name} from the Hub`} onClick={() => actions.install(m.repo as string, m.file as string)}>
            Install
          </button>
        )}
        {have > 0 && (
          <MoreMenu
            name={m.name}
            items={[{ id: "remove", label: "Remove", icon: "trash", danger: true, disabled: actions.busy || inUse, title: inUse ? "Set as something in Settings: choose another model for that first" : `Remove ${m.name} from this machine` }]}
            onPick={() => actions.removeLlama(m)}
          />
        )}
      </>
    );
  }
  if (!m.downloadable) return <span className="hint">Not usable yet</span>;
  if (pull) return <span className="hint">{pull.state === "failed" ? "Failed" : pull.state === "queued" ? "Waiting" : "Downloading"}</span>;
  if (m.installed) return <OllamaMenu name={m.name} m={m} modelRef={m.ref} actions={actions.ollama} />;
  return (
    <span className="hint lm-ollama-store" data-ollama-store="" title={OLLAMA_STORE}>
      Not from here
    </span>
  );
}

export default function RecRow({ m, view, downloads, actions }: { m: Recommended; view: LocalModelsView; downloads: Download[]; actions: RecActions }) {
  const rows = rowsOf(m, downloads);
  const fit = fitOf(m, view);
  const pull = view.pulls.find((p) => p.id === m.id);
  const llama = m.engine === "llama";
  const parts = m.files?.length ?? 1;
  const have = m.have ?? 0;
  const jobs = JOBS.filter((j) => m.jobs.includes(j.job));
  const title = [m.id, llama && m.installed && m.preset ? `router id ${m.preset}` : null, m.note].filter(Boolean).join(" - ");
  return (
    <li className="lm-rec" data-id={m.id} data-fit={m.fit} data-place={m.placement?.class} data-installed={m.installed ? "1" : "0"} data-recommended={m.recommendedFor.length > 0 ? "1" : "0"}>
      <div className="lm-rec-line">
        <span className="lm-rec-name">
          <span className="lm-rec-text" title={title}>
            {m.name}
          </span>
          {m.recommendedFor.length > 0 && <Badge tone="accent">Recommended</Badge>}
          {m.installed && <Badge tone="ok">Installed</Badge>}
          {llama && !m.installed && have > 0 && rows.length === 0 && (
            <Badge tone="warn">
              Incomplete: {have} of {parts} parts
            </Badge>
          )}
          {m.usedFor.map((u) => (
            <Badge key={u} tone="neutral">
              {USED[u] ?? u}
            </Badge>
          ))}
        </span>
        <span className="lm-rec-job" title={jobs.map((j) => j.description).join(" ")}>
          {jobs.map((j) => j.title).join(", ")}
        </span>
        <span className="lm-rec-fit" title={fit.why}>
          <Badge tone={fit.tone}>{fit.label}</Badge>
        </span>
        <span className="lm-rec-size">{size(m.sizeMb)}</span>
        <span className="lm-rec-runtime">{runtimeOf(m) === "llama" ? "llama.cpp" : "Ollama"}</span>
        <span className="lm-rec-action">
          <Action m={m} view={view} rows={rows} actions={actions} />
        </span>
      </div>
      {llama && rows.length === 0 && !m.installed && m.inOldFolder && <InOldFolder what={m.name} from={m.inOldFolder} />}
      {pull?.state === "failed" && (
        <p className="lm-error" role="alert">
          Download failed: {pull.error}
        </p>
      )}
    </li>
  );
}
