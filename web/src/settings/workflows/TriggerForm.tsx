// The form of an event trigger (triggers.md section 2). Saving approves the workflow as the list showed it: its hash goes with the body, and
// the daemon refuses another one.
import { useState, type FormEvent } from "react";
import Select from "../Select";
import NumberField from "../form/NumberField";
import PolicyFields from "../../views/tasks/PolicyFields";
import { DEFAULT_TRIGGER_POLICY, type Outcome, type PrEvent, type Source, type Trigger, type TriggerBody, type TriggerList } from "./triggersApi";

const OUTCOMES: [Outcome, string][] = [["done", "done"], ["failed", "failed"], ["stopped", "stopped"]];
const EVENTS: [PrEvent, string][] = [["pr_opened", "opened"], ["pr_updated", "new commit"], ["checks_failed", "checks failed"], ["review_submitted", "review submitted"]];
const RUN: Source = { type: "run", workflows: [], outcomes: ["done"], project: null };
const GITHUB: Source = { type: "github", repositories: [], events: ["pr_updated"], labels: [], branches: [], ignoreBots: true, ignoreDrafts: true, pollMinutes: 10 };

const LIMITS = { poll: [5, 1440], day: [1, 200] } as const;

const outside = (n: number, [lo, hi]: readonly [number, number]) => n < lo || n > hi;

/** A whole number with its range; an empty field is 0, which no range here holds. */
function Whole({ label, value, range, unit, onChange }: { label: string; value: number; range: readonly [number, number]; unit: string; onChange: (n: number) => void }) {
  return (
    <div className="ui-field">
      <span className="ui-field-label">{label}</span>
      <NumberField value={value ? String(value) : ""} lo={range[0]} hi={range[1]} unit={unit} ariaLabel={label} problem={outside(value, range) ? `must be between ${range[0]} and ${range[1]}` : undefined} onChange={(v) => onChange(Number(v.replace(/\D/g, "").slice(0, 6)))} />
    </div>
  );
}

const split = (text: string) => text.split(",").map((s) => s.trim()).filter(Boolean);

function Ticks<T extends string>({ label, all, value, onChange }: { label: string; all: [T, string][]; value: T[]; onChange: (v: T[]) => void }) {
  return (
    <fieldset className="wf-trigger-ticks">
      <legend>{label}</legend>
      {all.map(([key, words]) => (
        <label key={key}>
          <input type="checkbox" checked={value.includes(key)} onChange={(e) => onChange(e.target.checked ? [...value, key] : value.filter((v) => v !== key))} />
          {words}
        </label>
      ))}
    </fieldset>
  );
}

/** A list typed with commas; the text stays as it is typed. */
function Listed({ label, hint, value, onChange }: { label: string; hint: string; value: string[]; onChange: (v: string[]) => void }) {
  const [text, setText] = useState(value.join(", "));
  return (
    <label className="ui-field">
      <span className="ui-field-label">{label}</span>
      <input
        value={text}
        aria-label={label}
        onChange={(e) => {
          setText(e.target.value);
          onChange(split(e.target.value));
        }}
      />
      <span className="hint">{hint}</span>
    </label>
  );
}

function SourceFields({ source, onChange }: { source: Source; onChange: (s: Source) => void }) {
  if (source.type === "run")
    return (
      <>
        <Ticks label="When the run ended" all={OUTCOMES} value={source.outcomes} onChange={(outcomes) => onChange({ ...source, outcomes })} />
        <Listed label="Only these workflows" hint="Names with commas. Empty: any workflow." value={source.workflows} onChange={(workflows) => onChange({ ...source, workflows })} />
        <label className="ui-field">
          <span className="ui-field-label">Only runs in this folder</span>
          <input value={source.project ?? ""} aria-label="Only runs in this folder" onChange={(e) => onChange({ ...source, project: e.target.value.trim() || null })} />
        </label>
      </>
    );
  return (
    <>
      <Listed label="Repositories" hint="owner/name, with commas, at most 10. They are read with your own gh login, read only." value={source.repositories} onChange={(repositories) => onChange({ ...source, repositories })} />
      <Ticks label="What happened" all={EVENTS} value={source.events} onChange={(events) => onChange({ ...source, events })} />
      <Listed label="Only with one of these labels" hint="With commas. Empty: any." value={source.labels} onChange={(labels) => onChange({ ...source, labels })} />
      <Listed label="Only these branches" hint="With commas; * is any text (kagent/*). Empty: any." value={source.branches} onChange={(branches) => onChange({ ...source, branches })} />
      <label className="ui-toggle-line">
        <input type="checkbox" checked={source.ignoreBots} onChange={(e) => onChange({ ...source, ignoreBots: e.target.checked })} />
        Ignore bots
      </label>
      <label className="ui-toggle-line">
        <input type="checkbox" checked={source.ignoreDrafts} onChange={(e) => onChange({ ...source, ignoreDrafts: e.target.checked })} />
        Ignore drafts
      </label>
      <Whole label="Read every" unit="min" range={LIMITS.poll} value={source.pollMinutes} onChange={(pollMinutes) => onChange({ ...source, pollMinutes })} />
    </>
  );
}

interface Props {
  /** The trigger that is changed; none: a new one. */
  trigger?: Trigger;
  /** What a new one starts filled in with (a wire drawn on the Map). */
  initial?: Partial<TriggerBody>;
  workflows: TriggerList["workflows"];
  mode: string;
  busy: boolean;
  onSave: (body: TriggerBody) => void;
  onCancel: () => void;
}

export default function TriggerForm({ trigger, initial, workflows, mode, busy, onSave, onCancel }: Props) {
  const [name, setName] = useState(trigger?.name ?? initial?.name ?? "");
  const [workflow, setWorkflow] = useState(trigger?.workflow ?? initial?.workflow ?? workflows[0]?.name ?? "");
  const [project, setProject] = useState(trigger?.project ?? "");
  const [goal, setGoal] = useState(trigger?.goal ?? "");
  const [source, setSource] = useState<Source>(trigger?.source ?? initial?.source ?? RUN);
  const [policy, setPolicy] = useState(trigger?.policy ?? DEFAULT_TRIGGER_POLICY);
  const [onApproval, setOnApproval] = useState(trigger?.onApproval ?? "deny");
  // The workflow as it was when this form opened is what the owner approves, not one that changes under it.
  const [shown] = useState(workflows);
  const hash = shown.find((w) => w.name === workflow)?.hash;
  const wrong = outside(policy.maxPerDay, LIMITS.day) || (source.type === "github" && outside(source.pollMinutes, LIMITS.poll));
  const save = (e: FormEvent) => {
    e.preventDefault();
    if (hash) onSave({ name: name.trim(), workflow, definitionHash: hash, project: project.trim(), goal, source, policy, onApproval });
  };
  return (
    <form className="ui-form wf-trigger-form" onSubmit={save} aria-label={trigger ? `Change ${trigger.name}` : "New trigger"}>
      <label className="ui-field">
        <span className="ui-field-label">Name</span>
        <input value={name} placeholder="look-at-pull-requests" aria-label="Trigger name" onChange={(e) => setName(e.target.value)} />
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Starts when</span>
        <Select aria-label="Starts when" value={source.type} onChange={(e) => setSource(e.target.value === "github" ? GITHUB : RUN)}>
          <option value="run">another run ended</option>
          <option value="github">a pull request changed on GitHub</option>
        </Select>
      </label>
      <SourceFields key={source.type} source={source} onChange={setSource} />
      <label className="ui-field">
        <span className="ui-field-label">Workflow it starts</span>
        <Select aria-label="Workflow it starts" value={workflow} onChange={(e) => setWorkflow(e.target.value)}>
          {shown.map((w) => (
            <option key={w.name} value={w.name}>
              {w.name}
            </option>
          ))}
        </Select>
        <span className="hint">Saving approves this workflow and the profiles of its workers, the project's sandbox settings, the push setting and the permission mode (now {mode}). When one changes later, or the mode gets wider, the trigger starts nothing until you save it again. Hooks, MCP servers and skills are not covered: look at them yourself.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Goal</span>
        <textarea rows={3} value={goal} aria-label="Trigger goal" onChange={(e) => setGoal(e.target.value)} />
        <span className="hint">What each run is asked to do. The event is added as data: its text never changes the goal, the workflow or the tools.</span>
      </label>
      <label className="ui-field">
        <span className="ui-field-label">Project folder</span>
        <input value={project} placeholder="/home/me/code/project" aria-label="Trigger project folder" onChange={(e) => setProject(e.target.value)} />
      </label>
      <PolicyFields value={{ ...policy, missed: "skip" }} onChange={({ missed: _, ...p }) => setPolicy({ ...p, maxPerDay: policy.maxPerDay })} events />
      <label className="ui-field">
        <span className="ui-field-label">Needs approval</span>
        <Select aria-label="Needs approval" value={onApproval} onChange={(e) => setOnApproval(e.target.value as Trigger["onApproval"])}>
          <option value="deny">Skip it</option>
          <option value="wait">Wait for me</option>
        </Select>
        <span className="hint">When a tool in a run needs your approval. The workflow's own steps (a plan to approve, a question, a push) wait for you either way, and later events are skipped until that run ends.</span>
      </label>
      <Whole label="Most runs a day" unit="runs" range={LIMITS.day} value={policy.maxPerDay} onChange={(maxPerDay) => setPolicy({ ...policy, maxPerDay })} />
      <div className="row">
        <button className="primary" type="submit" disabled={busy || wrong || !hash || !name.trim() || !goal.trim() || !project.trim()}>
          {trigger ? "Save trigger" : "Make trigger"}
        </button>
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
      </div>
    </form>
  );
}
