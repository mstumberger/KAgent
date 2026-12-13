// The sessions of one project on Settings -> Projects (ui-settings.md section 24): open ones, then archived ones, with a search.
// Open, Archive/Unarchive and Delete are the routes that exist (`PUT .../archive`, `DELETE /api/sessions/{id}`).
import { useMemo, useState } from "react";
import { putArchive } from "../../sessionApi";
import { applyMeta, deleteSession, openSession } from "../../store";
import { showFromSidebar } from "../../components/sidebar/store";
import { errorMessage } from "../../views/runs/api";
import type { SessionRow } from "../subagents/api";
import { Confirm, GroupCard } from "../ui";

const when = (iso: string) => iso.slice(0, 16).replace("T", " ");

export default function Sessions({ folder, sessions }: { folder: string; sessions: SessionRow[] }) {
  const [query, setQuery] = useState("");
  const [error, setError] = useState("");
  const [asking, setAsking] = useState<SessionRow | null>(null);
  const mine = useMemo(() => sessions.filter((s) => s.project === folder && s.origin !== "subagent" && s.origin !== "coder"), [sessions, folder]);
  const q = query.trim().toLowerCase();
  const shown = mine.filter((s) => !q || (s.title || "").toLowerCase().includes(q)).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  const open = shown.filter((s) => !s.archived);
  const archived = shown.filter((s) => s.archived);

  const run = async (job: () => Promise<unknown>) => {
    setError("");
    try {
      await job();
    } catch (e) {
      setError(errorMessage(e));
    }
  };
  const row = (s: SessionRow) => (
    <li key={s.id} data-session={s.id} data-archived={String(!!s.archived)}>
      <span className="pj-title" title={s.title}>{s.title || "(untitled)"}</span>
      <span className="hint pj-when">{when(s.updatedAt)}</span>
      <span className="pj-actions">
        <button type="button" onClick={() => void run(async () => { await openSession(s.id); showFromSidebar("chat"); })}>Open</button>
        <button type="button" onClick={() => void run(async () => applyMeta(s.id, await putArchive(s.id, !s.archived)))}>{s.archived ? "Unarchive" : "Archive"}</button>
        <button type="button" className="danger" onClick={() => setAsking(s)}>Delete</button>
      </span>
    </li>
  );
  return (
    <GroupCard title="Sessions" description="The conversations that have this folder. Archived ones are listed after the open ones.">
      <input type="search" aria-label="Search sessions" placeholder="Search sessions" value={query} onChange={(e) => setQuery(e.target.value)} />
      <ul className="pj-sessions" aria-label="Open sessions">{open.map(row)}</ul>
      {archived.length > 0 && <p className="hint pj-label">Archived ({archived.length})</p>}
      <ul className="pj-sessions" aria-label="Archived sessions">{archived.map(row)}</ul>
      {shown.length === 0 && <p className="hint" data-testid="pj-no-sessions">{mine.length ? "No session matches." : "No session in this folder yet."}</p>}
      {error && <p className="ui-inline-bad" role="alert">{error}</p>}
      {asking && (
        <Confirm
          title="Delete this session?"
          body={`"${asking.title || "(untitled)"}" is deleted with its messages.`}
          confirmLabel="Delete"
          danger
          onCancel={() => setAsking(null)}
          onConfirm={() => {
            const id = asking.id;
            setAsking(null);
            void run(() => deleteSession(id));
          }}
        />
      )}
    </GroupCard>
  );
}
