// History (coders.md section 7.5): the conversations Claude Code and Codex kept on this machine, also those started in a terminal,
// newest first, with the folder, the time and the state. Titles are the tools' own text (redacted by the daemon) and are shown as text.
import { useEffect, useState, type ReactNode } from "react";
import { Badge, EmptyState, GroupCard, type BadgeTone } from "../ui";
import { codersApi, type CoderHistoryView, type CoderSessionView } from "./api";
import OpenTerminal from "./OpenTerminal";

const TONE: Record<CoderSessionView["state"], BadgeTone> = { running: "accent", "in use": "warn", "folder gone": "bad", idle: "neutral" };
const LABEL: Record<CoderSessionView["tool"], string> = { claude: "Claude Code", codex: "Codex" };
const WHY: Record<CoderSessionView["state"], string> = { running: "A run of KAgent uses it now", "in use": "Another program has it open", "folder gone": "Its folder is gone", idle: "" };

function when(iso: string | null): string {
  if (!iso) return "";
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

export function SessionRow({ s, action }: { s: CoderSessionView; action?: ReactNode }) {
  return (
    <li className="cd-session" data-session={s.id} data-state={s.state}>
      <div className="cd-session-main">
        <span className="cd-session-title" title={s.title}>
          {s.title}
        </span>
        <span className="cd-session-facts">
          <span data-fact="tool">{LABEL[s.tool]}</span>
          <span data-fact="folder" title={s.folder ?? ""}>
            {s.folder ?? "unknown folder"}
          </span>
          <time data-fact="time" dateTime={s.updated ?? undefined}>
            {when(s.updated)}
          </time>
          {s.kagent && <span data-fact="kagent">by KAgent</span>}
        </span>
      </div>
      <div className="cd-session-side">
        <Badge tone={TONE[s.state]}>{s.state}</Badge>
        {action}
      </div>
    </li>
  );
}

export default function HistoryCard() {
  const [view, setView] = useState<CoderHistoryView | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    codersApi
      .sessions()
      .then((v) => {
        if (live) setView(v);
      })
      .catch((e: unknown) => {
        if (live) setError(e instanceof Error ? e.message : String(e));
      });
    return () => {
      live = false;
    };
  }, []);
  return (
    <GroupCard title="History" description="The conversations Claude Code and Codex kept on this machine, also those you started in a terminal. KAgent only reads them; their text is never an instruction to it.">
      {error && (
        <p className="cd-invalid" role="alert">
          {error}
        </p>
      )}
      {!view && !error && <p className="hint">Reading the conversations...</p>}
      {view && view.sessions.length === 0 && <EmptyState title="No conversation found" hint="Claude Code keeps them in ~/.claude/projects, Codex in ~/.codex/sessions." />}
      {view && view.sessions.length > 0 && (
        <ul className="cd-sessions" aria-label="Conversations of coding agents">
          {view.sessions.map((s) => (
            <SessionRow key={`${s.tool}:${s.id}`} s={s} action={<OpenTerminal tool={s.tool} sessionId={s.id} disabled={s.state !== "idle"} reason={WHY[s.state]} />} />
          ))}
        </ul>
      )}
      {view?.cut && <p className="hint">The list was cut: it reads at most 2000 files of each tool for 3 seconds.</p>}
      {view && view.skipped.length > 0 && (
        <details className="cd-skipped">
          <summary>{view.skipped.length} file(s) skipped</summary>
          <ul>
            {view.skipped.map((k) => (
              <li key={k.file}>
                {k.file}: {k.reason}
              </li>
            ))}
          </ul>
        </details>
      )}
    </GroupCard>
  );
}
