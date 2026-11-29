// "My list" (local-models.md section 12): the models you keep an eye on. Your own file, not the shipped list.
// Each row shows size and where it fits; the speed says "not measured yet" until the model has answered once.
import { useState } from "react";
import { Badge, GroupCard, type BadgeTone } from "../ui";
import { size, type PlaceClass } from "./api";
import type { Pick, PickFileRow } from "./hub-api";

const PLACE: Record<PlaceClass, { label: string; tone: BadgeTone }> = {
  oneCard: { label: "Fits one card", tone: "ok" },
  allCards: { label: "Fits all cards", tone: "ok" },
  offload: { label: "With offload", tone: "warn" },
  cpu: { label: "Processor only", tone: "warn" },
  tooBig: { label: "Too big", tone: "neutral" },
};

/** The note about models with their refusals removed (plans/model-library.md section 5), as written there. */
export const REFUSAL_NOTE = "KAgent's own permission rules, approvals and spoken confirmation do not depend on the model and stay as they are; what such a model will write is the owner's responsibility.";
const DISMISSED = "kagent.lm.refusalNote";

function seen(): boolean {
  try {
    return localStorage.getItem(DISMISSED) === "1";
  } catch {
    return false;
  }
}

export interface PicksActions {
  busy: boolean;
  open: (repo: string) => void;
  note: (repo: string, note: string) => void;
  remove: (repo: string) => void;
  seed: () => void;
}

function Speed({ f }: { f: PickFileRow }) {
  if (!f.measured) return <span className="hint">speed: not measured yet</span>;
  return (
    <span className="hint">
      {f.measured.tokensPerSecond.toFixed(1)} tokens/s{f.measured.memoryMb ? `, ${size(f.measured.memoryMb)} in memory` : ""} (measured {f.measured.at.slice(0, 10)})
    </span>
  );
}

function PickRow({ p, actions }: { p: Pick; actions: PicksActions }) {
  const [note, setNote] = useState<string | null>(null);
  const shown = note ?? p.note;
  return (
    <div className="lm-row lm-pick" data-repo={p.repo}>
      <div className="lm-main">
        <div className="lm-title">
          <span className="lm-name">{p.repo.split("/")[1]}</span>
          {p.license && <Badge tone="neutral">{p.license}</Badge>}
          {p.sparse && <Badge tone="accent">Sparse</Badge>}
        </div>
        <div className="lm-meta">
          <span>{p.repo.split("/")[0]}</span>
          {p.added && <span>added {p.added}</span>}
        </div>
        <ul className="lm-pickfiles">
          {p.files.map((f) => {
            const place = PLACE[f.placement.class];
            return (
              <li key={f.file} data-file={f.file}>
                {f.label && <span className="hint">{f.label}:</span>} <code>{f.file}</code> <span>{size(f.sizeMb)}</span>{" "}
                <Badge tone={place.tone}>
                  <span title={f.placement.note ?? undefined}>{place.label}</span>
                </Badge>{" "}
                {f.downloaded && <Badge tone="ok">Downloaded</Badge>} <Speed f={f} />
              </li>
            );
          })}
          {p.files.length === 0 && <li className="hint">No file fits this machine as it is: open it to see the files.</li>}
        </ul>
        <input
          type="text"
          className="lm-note-input"
          aria-label={`Note on ${p.repo}`}
          placeholder="A note for yourself"
          maxLength={500}
          value={shown}
          onChange={(e) => setNote(e.target.value)}
          onBlur={() => {
            if (note !== null && note !== p.note) actions.note(p.repo, note);
            setNote(null);
          }}
        />
      </div>
      <div className="lm-side">
        <div className="lm-actions">
          <button type="button" onClick={() => actions.open(p.repo)}>
            Open
          </button>
          <button type="button" className="danger" disabled={actions.busy} onClick={() => actions.remove(p.repo)}>
            Remove
          </button>
        </div>
      </div>
    </div>
  );
}

export default function Picks({ picks, actions }: { picks: Pick[]; actions: PicksActions }) {
  const [dismissed, setDismissed] = useState(seen);
  return (
    <GroupCard title="My list" description="Models you keep an eye on. This is your own list: add one from a search result or its dialog.">
      {!dismissed && (
        <div className="lm-warning" role="note" data-note="refusals">
          <strong>About models with their refusals removed (abliterated, heretic, uncensored).</strong> {REFUSAL_NOTE}{" "}
          <button
            type="button"
            onClick={() => {
              setDismissed(true);
              try {
                localStorage.setItem(DISMISSED, "1");
              } catch {
                // the note comes back next time
              }
            }}
          >
            Got it
          </button>
        </div>
      )}
      {picks.length === 0 ? (
        <div className="lm-none">
          <p className="hint">Your list is empty.</p>
          <button type="button" disabled={actions.busy} title="The models of the owner's first list that were found on the Hub on 2026-11-29, with their files and sizes" onClick={actions.seed}>
            Add the verified suggestions
          </button>
        </div>
      ) : (
        <div className="lm-list" role="list" aria-label="My list">
          {picks.map((p) => (
            <PickRow key={p.repo} p={p} actions={actions} />
          ))}
        </div>
      )}
    </GroupCard>
  );
}
