// Project rules (routes.md section 12.8): which providers may receive a project's content. The owner sets the rule here; the agent
// cannot (a protected setting). The page says what the rule covers, what it does not, and what it would refuse right now.
import { useEffect, useMemo, useState } from "react";
import { getProjects } from "../../sessionApi";
import { errorMessage } from "../../views/runs/api";
import { getStore, patch, useStore } from "../../store";
import type { SectionProps } from "../registry";
import { Badge, GroupCard, SectionPage } from "../ui";
import Select from "../Select";
import { useSettingPatch } from "../useSettingPatch";
import { ruleView, type CoderAllow, type ProjectRule, type RuleMode, type RuleView } from "../project-rules/api";
import "../project-rules/rules.css";

const MODES: [RuleMode, string, string][] = [
  ["any", "Any provider", "No rule: the project's content goes where it goes today."],
  ["localOnly", "Local providers only", "Only providers at an address on this machine or this network (a loopback, private or link-local address, or localhost)."],
  ["allow", "Only the providers below", "Only the providers and keys you check."],
];

interface Draft {
  mode: RuleMode;
  providers: string[];
  coders: Record<string, string | undefined>;
}

function draftOf(rule: ProjectRule | null): Draft {
  return { mode: rule?.mode ?? "any", providers: rule?.providers ?? [], coders: Object.fromEntries((rule?.coders ?? []).map((c) => [c.profile, c.sendsTo])) };
}

export default function ProjectRules({ title, description }: SectionProps) {
  const settings = useStore().state?.settings;
  const { save } = useSettingPatch();
  const ruled = useMemo(() => Object.keys(((settings?.projectRules as { rules?: Record<string, ProjectRule> } | undefined)?.rules) ?? {}), [settings]);
  const [projects, setProjects] = useState<string[]>([]);
  const [folder, setFolder] = useState("");
  const [view, setView] = useState<RuleView | null>(null);
  const [draft, setDraft] = useState<Draft>(draftOf(null));
  const [error, setError] = useState("");
  const [loaded, setLoaded] = useState(0);

  // Settings -> Projects links here with the folder to start on: read once, then forgotten.
  useEffect(() => {
    const start = getStore().ruleFolder;
    if (!start) return;
    setFolder(start);
    patch({ ruleFolder: null });
  }, []);
  useEffect(() => {
    getProjects().then((r) => setProjects(r.projects.map((p) => p.path)), (e) => setError(errorMessage(e)));
  }, []);
  const folders = useMemo(() => [...new Set([...ruled, ...projects, ...(folder ? [folder] : [])])].sort(), [ruled, projects, folder]);
  useEffect(() => {
    if (folders.length) setFolder((f) => f || folders[0]);
  }, [folders]);
  useEffect(() => {
    if (!folder) return;
    ruleView(folder).then(
      (v) => {
        setView(v);
        setDraft(draftOf(v.rule));
        setError("");
      },
      (e) => setError(errorMessage(e)),
    );
  }, [folder, loaded]);

  const coders: CoderAllow[] = Object.entries(draft.coders).filter((e): e is [string, string] => e[1] !== undefined).map(([profile, sendsTo]) => ({ profile, sendsTo }));
  const missing = coders.some((c) => !c.sendsTo.trim());
  const apply = async () => {
    const rule: ProjectRule | null = draft.mode === "any" && coders.length === 0 ? null : { mode: draft.mode, ...(draft.mode === "allow" ? { providers: draft.providers } : {}), ...(coders.length ? { coders } : {}) };
    if (await save("projectRules", { rules: { [folder]: rule } })) setLoaded((n) => n + 1);
  };
  const toggle = (id: string) => setDraft((d) => ({ ...d, providers: d.providers.includes(id) ? d.providers.filter((p) => p !== id) : [...d.providers, id] }));

  return (
    <SectionPage title={title} description={description}>
      <GroupCard title="Project" description="Applies to runs and conversations of this project, its subfolders and its worktrees. A conversation with no project is not restricted. What was sent before stays sent.">
        {folders.length === 0 ? (
          <p className="hint">No projects found: add project folders in Desktop and apps.</p>
        ) : (
          <Select aria-label="Project" value={folder} onChange={(e) => setFolder(e.target.value)}>
            {folders.map((f) => (
              <option key={f} value={f}>
                {f}
                {ruled.includes(f) ? " (has a rule)" : ""}
              </option>
            ))}
          </Select>
        )}
        {view?.inherited && <p className="hint" data-testid="pr-inherited">Falls under the rule of {view.inherited}. A rule saved here applies to this folder instead.</p>}
        {error && <p className="ui-inline-bad" role="alert">{error}</p>}
      </GroupCard>

      {view && (
        <>
          <GroupCard title="Who may receive this project" description="Checked when a request is sent, not only in the pickers: a request to a provider the rule refuses is not sent, and the turn ends saying so.">
            <div className="pr-modes" role="radiogroup" aria-label="Rule">
              {MODES.map(([mode, label, hint]) => (
                <label key={mode} className="pr-mode" data-mode={mode}>
                  <input type="radio" name="pr-mode" checked={draft.mode === mode} onChange={() => setDraft((d) => ({ ...d, mode }))} />
                  <span className="pr-mode-label">{label}</span>
                  <span className="hint">{hint}</span>
                </label>
              ))}
            </div>
            <ul className="pr-providers" aria-label="Providers">
              {view.providers.map((p) => (
                <li key={p.id} data-provider={p.id}>
                  <label className="pr-check">
                    <input type="checkbox" disabled={draft.mode !== "allow"} checked={draft.mode === "allow" ? draft.providers.includes(p.id) : draft.mode === "localOnly" ? p.local : true} onChange={() => toggle(p.id)} aria-label={`Allow ${p.name}`} />
                    <span className="pr-name">{p.name}</span>
                    {p.local ? <Badge tone="ok">local</Badge> : <Badge tone="neutral">remote</Badge>}
                    <code className="pr-url">{p.baseUrl}</code>
                  </label>
                  {p.credentials.length > 0 && draft.mode === "allow" && (
                    <ul className="pr-credentials">
                      {p.credentials.map((c) => (
                        <li key={c.name}>
                          <label className="pr-check">
                            <input type="checkbox" checked={draft.providers.includes(`${p.id}#${c.name}`)} disabled={draft.providers.includes(p.id)} onChange={() => toggle(`${p.id}#${c.name}`)} aria-label={`Allow ${p.name} with the key ${c.name} only`} />
                            <span>only the key {c.name}</span>
                          </label>
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              ))}
            </ul>
          </GroupCard>

          <GroupCard title="Coding agents" description="A coding agent (Claude Code, Codex, OpenCode) talks to its own provider with its own credentials: KAgent cannot see or filter that traffic. Under a rule it is refused unless you allow it here and say where it sends the project.">
            <ul className="pr-coders" aria-label="Coding agents">
              {view.coders.map((c) => {
                const on = draft.coders[c.profile] !== undefined;
                return (
                  <li key={c.profile} data-coder={c.profile}>
                    <label className="pr-check">
                      <input type="checkbox" checked={on} onChange={() => setDraft((d) => ({ ...d, coders: { ...d.coders, [c.profile]: on ? undefined : c.sendsTo || "" } }))} />
                      <span className="pr-name">{c.profile}</span>
                      <span className="hint">allowed for this project</span>
                    </label>
                    {on && (
                      <input className="pr-sends" aria-label={`Where ${c.profile} sends this project`} placeholder="It sends this project to (your words)" maxLength={200} value={draft.coders[c.profile] ?? ""} onChange={(e) => setDraft((d) => ({ ...d, coders: { ...d.coders, [c.profile]: e.target.value } }))} />
                    )}
                  </li>
                );
              })}
              {view.coders.length === 0 && <li className="hint">No coding agent profiles.</li>}
            </ul>
            {missing && <p className="ui-inline-bad">Say where each allowed coding agent sends this project.</p>}
            <div className="row">
              <button type="button" className="primary" disabled={missing || !folder} onClick={() => void apply()}>
                Save rule
              </button>
            </div>
          </GroupCard>

          <GroupCard title="Refused now" description="What the saved rule refuses at this moment.">
            <ul className="pr-refused" data-testid="pr-refused">
              <li data-refused="brain">The chat model: {view.refusedNow.brain ?? "allowed"}</li>
              {view.refusedNow.workflows.map((w) =>
                w.refused.map((r) => (
                  <li key={`${w.name}-${r.role}`} data-refused={`${w.name}:${r.role}`}>
                    Workflow {w.name}, the {r.role} ({r.worker}): {r.why}
                  </li>
                )),
              )}
              {view.refusedNow.workflows.length === 0 && <li className="hint">No workflow has a worker the rule refuses.</li>}
            </ul>
          </GroupCard>

          <GroupCard title="Not covered by this rule" description="These send content elsewhere and are not providers. The rule does not block them; a rule that claimed to would be worse than a narrow one.">
            {view.memories && <p className="hint pr-memories">{view.memories}</p>}
            {view.follows && <p className="hint pr-follows">{view.follows}</p>}
            {view.doors && <p className="hint pr-doors">{view.doors}</p>}
            <ul className="pr-uncovered" data-testid="pr-not-covered">
              {view.notCovered.map((n) => (
                <li key={n.what}>
                  <span className="pr-name">{n.what}</span>: {n.sends}
                </li>
              ))}
            </ul>
          </GroupCard>
        </>
      )}
    </SectionPage>
  );
}
