// New ticket (factory.md section 8.4): the kind first, then what that kind needs. The daemon's check says what is still missing while he
// types; Create stays off until it says ready, and the reason is next to it. The page decides nothing about a kind's rule.
import { useEffect, useRef, useState } from "react";
import Select from "../../settings/Select";
import { errorMessage, ticketsApi, type Check, type Kind, type NewTicket as Body, type TState } from "./api";
import { KINDS } from "./model";

/** What a quick add in a project brings along (factory.md section 12.11): one done-when line finishes it. */
export interface Preset {
  title?: string;
  kind?: Kind;
  state?: TState;
}

interface Props {
  /** The projects he can pick: a folder path and its name. */
  projects: { value: string; label: string }[];
  /** The folder of the project filter, or "" for the Inbox. */
  project: string;
  onCreate: (body: Body) => Promise<void>;
  onClose: () => void;
  preset?: Preset;
  /** Starting work on a move is off in this folder while a new ready ticket is still planned at once. */
  plansAtOnceWhereOff?: (folder: string) => boolean;
}

const REST_MS = 250;

const linesOf = (text: string) => text.split("\n").map((l) => l.trim()).filter(Boolean);
const draftOf = (kind: Kind | null, folder: string, done: string) => JSON.stringify({ kind, folder, lines: linesOf(done) });

export default function NewTicket({ projects, project, onCreate, onClose, preset, plansAtOnceWhereOff }: Props) {
  const [kind, setKind] = useState<Kind | null>(preset?.kind ?? null);
  const [title, setTitle] = useState(preset?.title ?? "");
  const [folder, setFolder] = useState(project);
  const [done, setDone] = useState("");
  const [check, setCheck] = useState<{ for: string; result: Check } | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const first = useRef<HTMLInputElement>(null);
  // With a kind and a title given, what is left to type is the done-when line.
  const last = useRef<HTMLTextAreaElement>(null);
  const presetKind = preset?.kind;
  useEffect(() => {
    (presetKind ? last.current : first.current)?.focus();
  }, [presetKind]);

  const lines = linesOf(done);
  const draft = draftOf(kind, folder, done);
  // The daemon is asked after a rest; an answer for an older draft is not used.
  useEffect(() => {
    if (!kind) return;
    let live = true;
    const asked = draftOf(kind, folder, done);
    const timer = window.setTimeout(() => {
      ticketsApi.check({ kind, project: folder || null, doneWhen: linesOf(done) }).then(
        (result) => {
          if (live) setCheck({ for: asked, result });
        },
        (e) => {
          if (live) setError(errorMessage(e));
        },
      );
    }, REST_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [kind, folder, done]);

  const current = check && check.for === draft ? check.result : null;
  const missing = current?.missing ?? [];
  const reasons: string[] = [];
  if (!kind) reasons.push("Choose what it is.");
  else {
    if (!title.trim()) reasons.push("Give it a title.");
    if (!current) reasons.push("Checking...");
    else if (missing.length > 0) reasons.push(`Still missing: ${missing.map((m) => m.question).join("\n")}`);
  }
  const can = !!kind && !!title.trim() && !!current && current.ready && !busy;

  const submit = () => {
    if (!can || !kind) return;
    setBusy(true);
    const body: Body = { title: title.trim(), state: preset?.state ?? "todo", project: folder || null, kind };
    if (lines.length > 0 && kind !== "note") body.doneWhen = lines;
    onCreate(body).then(
      () => onClose(),
      (e) => {
        setError(errorMessage(e));
        setBusy(false);
      },
    );
  };
  const reasonId = "tk-new-reason";
  // What the switch does not cover is said where it applies (factory.md section 12.11): a ticket of work, made ready, outside the backlog.
  const planned = !!kind && kind !== "note" && preset?.state !== "backlog" && !!folder && !!plansAtOnceWhereOff?.(folder);
  return (
    <form
      className="tk-new"
      aria-label="New ticket"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <fieldset className="tk-kinds">
        <legend>What is it?</legend>
        {KINDS.map((k, i) => (
          <label key={k.id} className={`tk-kind${kind === k.id ? " on" : ""}`}>
            <input
              ref={i === 0 ? first : undefined}
              type="radio"
              name="tk-kind"
              value={k.id}
              checked={kind === k.id}
              onChange={() => {
                setKind(k.id);
                // KAgent itself is the project named KAgent, when he has it.
                if (k.id === "self" && !folder) setFolder(projects.find((p) => p.label.toLowerCase() === "kagent")?.value ?? "");
              }}
            />
            <span className="tk-kind-name">{k.label}</span>
            <span className="tk-kind-hint">{k.hint}</span>
          </label>
        ))}
      </fieldset>
      {kind && (
        <div className="tk-new-fields">
          <label className="tk-field" htmlFor="tk-new-title">
            <span>Title</span>
            <input id="tk-new-title" type="text" value={title} onChange={(e) => setTitle(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && !can) e.preventDefault(); }} />
          </label>
          <label className="tk-field" htmlFor="tk-new-project">
            <span>Project</span>
            <Select id="tk-new-project" value={folder} onChange={(e) => setFolder(e.target.value)}>
              <option value="">Inbox (no project)</option>
              {projects.map((p) => (
                <option key={p.value} value={p.value}>{p.label}</option>
              ))}
            </Select>
          </label>
          {kind !== "note" && (
            <label className="tk-field" htmlFor="tk-new-done">
              <span>Done when (one line each)</span>
              <textarea ref={last} id="tk-new-done" rows={2} value={done} onChange={(e) => setDone(e.target.value)} />
            </label>
          )}
        </div>
      )}
      {planned && <p className="tk-desk-reason" data-testid="tk-new-planned">Starting work on a move is off for this project. A new ticket that is ready is still planned at once while Ticket plans -&gt; plan at once is on.</p>}
      <div className="tk-new-foot">
        <button type="submit" className="primary" disabled={!can} aria-describedby={reasonId}>Create</button>
        <button type="button" onClick={onClose}>Cancel</button>
        <span id={reasonId} className="tk-new-reason" role="status" aria-live="polite">{can ? "" : reasons.join("\n")}</span>
      </div>
      {error && <div className="tk-error" role="alert">{error}</div>}
    </form>
  );
}
