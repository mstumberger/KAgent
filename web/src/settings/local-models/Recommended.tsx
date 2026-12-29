// "Recommended" on Download models (local-models.md sections 4 and 13B.5): one list for both runtimes with its filters.
import { useState } from "react";
import LinkRow from "../parts/LinkRow";
import Select from "../Select";
import { GroupCard, Toggle } from "../ui";
import type { Job, LocalModelsView } from "./api";
import { JOBS } from "./jobs";
import type { Download } from "./library-api";
import { OLLAMA_STORE } from "./ollama-store";
import { listed, type Filters, type Runtime } from "./recommended";
import RecRow, { type RecActions } from "./RecRow";

export default function Recommended({ view, downloads, actions }: { view: LocalModelsView; downloads: Download[]; actions: RecActions }) {
  const [f, setF] = useState<Filters>({ job: "all", runtime: "all", fitsOnly: false });
  const rows = listed(view, f);
  const llama = view.runtimes?.llamaServer;
  const job = JOBS.find((j) => j.job === f.job);
  return (
    <GroupCard title="Recommended" description="What KAgent recommends for each job. llama.cpp models come from Hugging Face with their measured settings and do not need Ollama. Nothing is downloaded until you press the button.">
      <div className="lm-filters" role="group" aria-label="Filters">
        <Select aria-label="Job" value={f.job} onChange={(e) => setF({ ...f, job: e.target.value as Job | "all" })}>
          <option value="all">All jobs</option>
          {JOBS.map((j) => (
            <option key={j.job} value={j.job}>
              {j.title}
            </option>
          ))}
        </Select>
        <Select aria-label="Runtime" value={f.runtime} onChange={(e) => setF({ ...f, runtime: e.target.value as Runtime })}>
          <option value="all">Both runtimes</option>
          <option value="llama">llama.cpp</option>
          <option value="ollama">Ollama</option>
        </Select>
        <Toggle checked={f.fitsOnly} onChange={(fitsOnly) => setF({ ...f, fitsOnly })} label="Only what fits" />
      </div>
      {job && <p className="hint lm-job-note">{job.description}</p>}
      {llama && !llama.installed && llama.hint && f.runtime !== "ollama" && <p className="hint lm-llama-hint">{llama.hint}</p>}
      {!view.ollama.reachable && <LinkRow text="Ollama is not running, so its models are not listed here." linkLabel="Ollama" section="ollama" />}
      {rows.length === 0 ? (
        <p className="hint lm-none">No model of the list matches these filters.</p>
      ) : (
        <ul className="lm-recs" aria-label="Recommended models">
          {rows.map((m) => (
            <RecRow key={m.id} m={m} view={view} downloads={downloads} actions={actions} />
          ))}
        </ul>
      )}
      {rows.some((m) => m.engine !== "llama" && m.downloadable && !m.installed) && <p className="hint lm-store-note">{OLLAMA_STORE}</p>}
    </GroupCard>
  );
}
