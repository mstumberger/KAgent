// The right column of Settings -> Projects for the picked project (ui-settings.md section 24): name, default coder profile, note,
// Hide/Unhide, Remove, the line of the provider rule with its link, the tickets link and the project's memory folder (the memory tree).
import { useState } from "react";
import type { AddedProject } from "../../api";
import { patch, setSection } from "../../store";
import { openTicketsFor } from "../../components/sidebar/store";
import { errorMessage } from "../../views/runs/api";
import { Confirm, Field, GroupCard } from "../ui";
import Select from "../Select";
import { projectsApi } from "./api";
import ProjectMemory from "./ProjectMemory";
import AutoStart from "./AutoStart";

const NOTE_CHARS = 2000;

export interface RuleLine {
  mode: string;
  providers?: string[];
}

const ruleText = (rule?: RuleLine) =>
  !rule || rule.mode === "any" ? "No rule: any provider." : rule.mode === "localOnly" ? "Local providers only." : `Only the providers: ${(rule.providers ?? []).join(", ") || "none"}.`;

export default function Detail({ entry, profiles, rule, tickets, onChanged, onRemoved }: { entry: AddedProject; profiles: string[]; rule?: RuleLine; tickets: number | null; onChanged: (path: string) => void; onRemoved: () => void }) {
  const [name, setName] = useState(entry.name);
  const [profile, setProfile] = useState(entry.coderProfile);
  const [note, setNote] = useState(entry.note);
  const [error, setError] = useState("");
  const [asking, setAsking] = useState(false);
  const dirty = name.trim() !== entry.name || profile !== entry.coderProfile || note.trim() !== entry.note.trim();
  const change = async (body: Parameters<typeof projectsApi.change>[1]) => {
    setError("");
    try {
      await projectsApi.change(entry.name, body);
      onChanged(entry.path);
    } catch (e) {
      setError(errorMessage(e));
    }
  };
  const save = () => void change({ ...(name.trim() !== entry.name ? { name: name.trim() } : {}), ...(profile !== entry.coderProfile ? { coderProfile: profile } : {}), ...(note.trim() !== entry.note.trim() ? { note } : {}) });
  const remove = async () => {
    setAsking(false);
    setError("");
    try {
      await projectsApi.remove(entry.name);
      onRemoved();
    } catch (e) {
      setError(errorMessage(e));
    }
  };
  return (
    <div className="pj-detail" data-project={entry.name}>
      <GroupCard title={entry.name} description={entry.path}>
        <Field label="Name" hint="What the tickets, the coding agents and the voice interview call this project. Unique.">
          <input aria-label="Project name" value={name} maxLength={60} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label="Default coding agent profile" hint="Used for this project unless a run names another.">
          <Select aria-label="Default coder profile" value={profile} onChange={(e) => setProfile(e.target.value)}>
            <option value="">Global default</option>
            {profile && !profiles.includes(profile) && <option value={profile}>{profile} (missing)</option>}
            {profiles.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </Select>
        </Field>
        <Field label="Note" hint="Free text for you.">
          <textarea aria-label="Project note" rows={4} maxLength={NOTE_CHARS} value={note} onChange={(e) => setNote(e.target.value)} />
        </Field>
        {error && <p className="ui-inline-bad" role="alert" data-testid="pj-error">{error}</p>}
        <div className="row">
          <button type="button" className="primary" disabled={!dirty || !name.trim()} onClick={save}>
            Save
          </button>
          {entry.hidden ? (
            <button type="button" onClick={() => void change({ hidden: false })}>Unhide</button>
          ) : (
            <button type="button" onClick={() => void change({ hidden: true })}>Hide</button>
          )}
          <button type="button" className="danger" onClick={() => setAsking(true)}>
            Remove from the list
          </button>
        </div>
        {entry.hidden && <p className="hint">Hidden: the side menu does not list this project; its sessions are under Other folders.</p>}
      </GroupCard>

      <GroupCard title="Provider rule" description="Which providers may receive this project's content.">
        <p data-testid="pj-rule">{ruleText(rule)}</p>
        <div className="row">
          <button type="button" onClick={() => { patch({ ruleFolder: entry.path }); setSection("project-rules"); }}>
            Open the provider rule
          </button>
        </div>
      </GroupCard>

      <AutoStart path={entry.path} on={!!entry.autoStart} />

      <GroupCard title="Tickets">
        <p data-testid="pj-tickets">{tickets === null ? "Tickets: not read." : `${tickets} ${tickets === 1 ? "ticket" : "tickets"}`}</p>
        <div className="row">
          <button type="button" onClick={() => openTicketsFor(entry.path)}>Open tickets</button>
        </div>
      </GroupCard>

      <GroupCard title="Memory" description="The memories written in this project's conversations: the same tree as Settings -> Memory.">
        <ProjectMemory key={entry.path} path={entry.path} />
      </GroupCard>
      {asking && (
        <Confirm
          title="Remove this project from the list?"
          body={`${entry.name} leaves the list only. Its sessions, tickets and memories stay and show under Other folders until you add it again.`}
          confirmLabel="Remove"
          danger
          onCancel={() => setAsking(false)}
          onConfirm={() => void remove()}
        />
      )}
    </div>
  );
}
