// The downloads card (local-models.md section 11): download one named file of a Hub repository, and
// follow, pause, resume or cancel what is coming down. Nothing starts without the click on Download.
import { useState } from "react";
import { Badge, GroupCard, Row, type BadgeTone } from "../ui";
import { size } from "./api";
import type { Download, DownloadState } from "./library-api";

const STATE: Record<DownloadState, { label: string; tone: BadgeTone }> = {
  queued: { label: "Waiting", tone: "neutral" },
  downloading: { label: "Downloading", tone: "accent" },
  paused: { label: "Paused", tone: "warn" },
  verifying: { label: "Checking the checksum", tone: "accent" },
  failed: { label: "Failed", tone: "bad" },
};

export interface DownloadActions {
  busy: boolean;
  start: (repo: string, file: string) => void;
  pause: (id: string) => void;
  resume: (id: string) => void;
  cancel: (id: string) => void;
}

const mb = (bytes: number) => size(bytes / (1024 * 1024));

function DownloadRow({ d, actions }: { d: Download; actions: DownloadActions }) {
  const pct = d.sizeBytes > 0 ? Math.min(100, Math.round((d.doneBytes / d.sizeBytes) * 100)) : 0;
  const st = STATE[d.state];
  return (
    <div className="lm-row lm-download" data-id={d.id} data-state={d.state}>
      <div className="lm-main">
        <div className="lm-title">
          <span className="lm-name">{d.file}</span>
          <Badge tone={st.tone}>{st.label}</Badge>
        </div>
        <div className="lm-meta">
          <code>{d.repo}</code>
          <span>{mb(d.sizeBytes)}</span>
        </div>
        {(d.state === "downloading" || d.state === "paused" || d.state === "verifying") && (
          <div className="lm-pull">
            <div className="lm-progress" role="progressbar" aria-label={`Download of ${d.file}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct}>
              <span style={{ width: `${pct}%` }} />
            </div>
            <span className="hint">
              {mb(d.doneBytes)} of {mb(d.sizeBytes)}
            </span>
          </div>
        )}
        {d.error && (
          <p className="lm-error" role="alert">
            {d.error}
          </p>
        )}
      </div>
      <div className="lm-side">
        <div className="lm-actions">
          {d.state === "downloading" && !d.capped && (
            <button type="button" disabled={actions.busy} onClick={() => actions.pause(d.id)}>
              Pause
            </button>
          )}
          {(d.state === "paused" || d.state === "failed") && (
            <button type="button" className="primary" disabled={actions.busy} onClick={() => actions.resume(d.id)}>
              Resume
            </button>
          )}
          {d.state !== "verifying" && (
            <button type="button" disabled={actions.busy} title="Stop and delete the part that was downloaded" onClick={() => actions.cancel(d.id)}>
              Cancel
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

export default function Downloads({ downloads, actions }: { downloads: Download[]; actions: DownloadActions }) {
  const [repo, setRepo] = useState("");
  const [file, setFile] = useState("");
  const ready = repo.trim() !== "" && file.trim() !== "";
  return (
    <GroupCard title="Download from Hugging Face" description="One named .gguf file of a repository, into your models folder. It resumes after an interruption, is checked against the checksum the Hub publishes, and nothing starts until you press Download.">
      <Row label="Repository" hint="author/name, as on huggingface.co" stacked>
        <input type="text" aria-label="Repository" placeholder="unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF" value={repo} onChange={(e) => setRepo(e.target.value)} />
      </Row>
      <Row label="File" hint="The exact name of one file in it" stacked>
        <div className="lm-dir">
          <input type="text" aria-label="File" placeholder="Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf" value={file} onChange={(e) => setFile(e.target.value)} />
          <button
            type="button"
            className="primary"
            disabled={actions.busy || !ready}
            onClick={() => {
              actions.start(repo.trim(), file.trim());
              setFile("");
            }}
          >
            Download
          </button>
        </div>
      </Row>
      {downloads.length > 0 && (
        <div className="lm-list" role="list" aria-label="Downloads">
          {downloads.map((d) => (
            <DownloadRow key={d.id} d={d} actions={actions} />
          ))}
        </div>
      )}
    </GroupCard>
  );
}
