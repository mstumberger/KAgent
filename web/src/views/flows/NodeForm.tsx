// The form of one node (flow-canvas.md section 13), made from the `fields` of its kind: no field is listed here, only a control for
// each type. Every value is shown and set as text.
import { useState } from "react";
import ChooserField from "../../components/chooser/ChooserField";
import { CODER_MODELS } from "../../settings/coders/models";
import Select from "../../settings/Select";
import type { Workers } from "../../settings/workflows/api";
import type { PickerModel } from "../../picker";
import type { FieldInfo, FlowDefinition, FlowNode, KindInfo, NodeKinds, ToolInfo } from "./flowApi";
import { fieldProblem, fieldRule } from "./flowCheck";
import { idProblem } from "./flowEdit";
import { words } from "./flowGraph";
import ToolParameters from "./ToolParameters";
import ValueField from "./ValueField";
import WordsField from "./WordsField";

export interface Choices {
  models: PickerModel[];
  skills: string[];
  workflows: string[];
  workers: Workers;
}

interface Props {
  def: FlowDefinition;
  node: FlowNode;
  kinds: NodeKinds;
  choices: Choices;
  raw: Record<string, string>;
  /** `null`: the field shows what the draft holds again. */
  onRaw: (key: string, text: string | null) => void;
  onField: (id: string, field: string, value: unknown) => void;
  onRename: (old: string, id: string) => void;
}

const str = (v: unknown) => (typeof v === "string" ? v : "");
const list = (v: unknown) => (Array.isArray(v) ? v.map(String) : []);

/** The references to the fields other nodes are known to give. */
const referencesOf = (def: FlowDefinition, self: string, kinds: KindInfo[]) =>
  def.nodes.filter((n) => n.id !== self).flatMap((n) => (kinds.find((k) => k.kind === n.kind)?.gives ?? []).map((g) => `nodes.${n.id}.fields.${g}`));

function IdField({ def, node, onRename }: { def: FlowDefinition; node: FlowNode; onRename: Props["onRename"] }) {
  const [text, setText] = useState(node.id);
  const problem = text === node.id ? "" : idProblem(def, node.id, text);
  const apply = () => {
    if (text !== node.id && !problem) onRename(node.id, text);
  };
  return (
    <>
      <input aria-label="id" value={text} maxLength={64} onChange={(e) => setText(e.target.value)} onBlur={apply} onKeyDown={(e) => e.key === "Enter" && apply()} />
      {problem && <span className="ui-inline-bad" role="alert">{problem}</span>}
    </>
  );
}

function Control({ field, ...p }: Props & { field: FieldInfo }) {
  const { def, node, kinds, choices } = p;
  const name = field.name;
  const value = node[name];
  /** An optional field that is emptied is left out. */
  const set = (v: unknown) => p.onField(node.id, name, !field.required && (v === "" || (Array.isArray(v) && v.length === 0)) ? undefined : v);
  const select = (options: string[], none: string) => (
    <Select aria-label={name} value={str(value)} onChange={(e) => set(e.target.value)}>
      <option value="">{none}</option>
      {str(value) && !options.includes(str(value)) && <option value={str(value)}>{str(value)} (not in the list)</option>}
      {options.map((o) => (
        <option key={o} value={o}>
          {o}
        </option>
      ))}
    </Select>
  );
  switch (field.type) {
    case "id":
      return <IdField def={def} node={node} onRename={p.onRename} />;
    case "template":
      return (
        <>
          <textarea aria-label={name} rows={4} maxLength={field.max} value={str(value)} onChange={(e) => set(e.target.value)} />
          <span className="hint">{"References: {{input.goal}}, {{input.project}}, {{nodes.<id>.text}}, {{nodes.<id>.fields.<name>}}"}</span>
        </>
      );
    case "words":
      return <WordsField name={name} max={field.max} values={list(value)} onChange={set} />;
    case "number":
      return <input type="number" aria-label={name} min={field.min} max={field.max} step={1} value={typeof value === "number" ? value : ""} onChange={(e) => p.onField(node.id, name, e.target.value === "" ? undefined : Number(e.target.value))} />;
    case "object": {
      const key = `${node.id} ${name}`;
      const kept = value === undefined ? "" : JSON.stringify(value, null, 2);
      const text = p.raw[key] ?? kept;
      const parsed = parseObject(text);
      return (
        <>
          <textarea
            aria-label={name}
            rows={5}
            spellCheck={false}
            value={text}
            onChange={(e) => {
              p.onRaw(key, e.target.value);
              const next = parseObject(e.target.value);
              if (next !== null) p.onField(node.id, name, next);
            }}
            onBlur={() => parsed !== null && p.onRaw(key, null)}
          />
          {parsed === null && <span className="ui-inline-bad" role="alert">This is not a JSON object yet; Save is off until it is.</span>}
        </>
      );
    }
    case "choice":
      return select(field.values ?? [], "choose");
    case "choices": {
      const on = list(value);
      return (
        <span className="fl-checks" role="group" aria-label={name}>
          {(field.values ?? []).map((v) => (
            <label key={v}>
              <input type="checkbox" aria-label={`${name} ${v}`} checked={on.includes(v) || (value === undefined && v === field.values?.[0])}
                onChange={(e) => {
                  const now = value === undefined ? (field.values ?? []).slice(0, 1) : on;
                  p.onField(node.id, name, (field.values ?? []).filter((x) => (x === v ? e.target.checked : now.includes(x))));
                }} />
              {v}
            </label>
          ))}
        </span>
      );
    }
    case "reference": {
      const id = `ref-${node.id}-${name}`;
      return (
        <>
          <input aria-label={name} list={id} value={str(value)} onChange={(e) => set(e.target.value)} />
          <datalist id={id}>
            {referencesOf(def, node.id, kinds.kinds).map((r) => (
              <option key={r} value={r} />
            ))}
          </datalist>
        </>
      );
    }
    case "value":
      return <ValueField name={name} value={value} max={field.max} onChange={set} />;
    case "worker": {
      const w = value as { kind?: string; profile?: string } | undefined;
      const current = w ? `${w.kind}:${w.profile}` : "";
      const known = [...choices.workers.subagent.map((s) => `subagent:${s}`), ...choices.workers.coder.map((c) => `coder:${c.name}`)];
      return (
        <Select aria-label={name} value={current} onChange={(e) => {
          const [kind, ...rest] = e.target.value.split(":");
          p.onField(node.id, name, e.target.value ? { kind, profile: rest.join(":") } : undefined);
        }}>
          <option value="">choose a worker</option>
          {current && !known.includes(current) && <option value={current}>{w?.profile} (missing)</option>}
          {known.map((k) => (
            <option key={k} value={k}>
              {k.replace(":", " ")}
            </option>
          ))}
        </Select>
      );
    }
    case "model":
      if ((node.worker as { kind?: string } | undefined)?.kind === "coder") {
        return (
          <>
            <input aria-label={name} list={`models-${node.id}`} value={str(value)} placeholder="the profile's model" onChange={(e) => set(e.target.value.trim())} />
            <datalist id={`models-${node.id}`}>
              {CODER_MODELS.map((m) => (
                <option key={m} value={m} />
              ))}
            </datalist>
          </>
        );
      }
      return <ChooserField ariaLabel={name} models={choices.models} value={str(value)} none={{ label: "The profile's model" }} keptHint={() => "the providers no longer list it"} onChange={(m) => set(m)} />;
    case "workflow":
      return select(choices.workflows, "choose a workflow");
    case "skill":
      return select(choices.skills, "choose a skill");
    case "node":
      return select(def.nodes.filter((n) => n.id !== node.id).map((n) => n.id), "choose a node");
    case "tool":
      return select(kinds.tools.map((t) => t.name), "choose a tool");
    default:
      return <input aria-label={name} maxLength={field.max} value={str(value)} onChange={(e) => set(e.target.value)} />;
  }
}

function parseObject(text: string): Record<string, unknown> | null | undefined {
  if (text.trim() === "") return undefined;
  try {
    const v: unknown = JSON.parse(text);
    return typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

export default function NodeForm(p: Props) {
  const info = p.kinds.kinds.find((k) => k.kind === p.node.kind);
  if (!info) return <p className="fl-none">The daemon names no kind '{p.node.kind}'.</p>;
  const tool: ToolInfo | undefined = p.kinds.tools.find((t) => t.name === p.node.tool);
  return (
    <div className="fl-form" data-node={p.node.id}>
      <p className="fl-none">{words(p.node.kind)}</p>
      {info.fields.map((field) => {
        const problem = fieldProblem(field, p.node);
        return (
          <div className="ui-field" key={field.name} data-field={field.name}>
            <span className="ui-field-label">
              {field.name.replace(/_/g, " ")} <span className="fl-rule">{fieldRule(field)}</span>
            </span>
            <Control {...p} field={field} />
            {problem && <span className="ui-inline-bad" data-problem={field.name}>{problem}</span>}
            {field.type === "object" && tool && <ToolParameters tool={tool} args={p.node[field.name]} />}
          </div>
        );
      })}
    </div>
  );
}
