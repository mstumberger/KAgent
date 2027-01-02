// The side panel of a flow's tab (flow-canvas.md section 13): Discard and the form of what is selected.
import type { NodeKinds, FlowDefinition, Limits } from "./flowApi";
import { setRounds } from "./flowEdit";
import { onOf } from "./flowGraph";
import NodeForm, { type Choices } from "./NodeForm";

interface Props {
  def: FlowDefinition;
  chosen: { node: string } | { edge: number } | null;
  kinds: NodeKinds;
  choices: Choices;
  dirty: boolean;
  raw: Record<string, string>;
  onRaw: (key: string, text: string | null) => void;
  onChange: (def: FlowDefinition) => void;
  onField: (id: string, field: string, value: unknown) => void;
  onRename: (old: string, id: string) => void;
  onDiscard: () => void;
}

const UNITS = ["requests", "tokens", "minutes"] as const;

function Budgets({ def, onChange }: { def: FlowDefinition; onChange: Props["onChange"] }) {
  const set = (scope: "run" | "task", unit: keyof Limits, text: string) => {
    const limits: Limits = { ...def.budget?.[scope], [unit]: Number(text) };
    if (text === "") delete limits[unit];
    const budget: NonNullable<FlowDefinition["budget"]> = { ...def.budget };
    if (Object.keys(limits).length === 0) delete budget[scope];
    else budget[scope] = limits;
    const next: FlowDefinition = { ...def, budget };
    if (Object.keys(budget).length === 0) delete next.budget;
    onChange(next);
  };
  return (
    <>
      {(["run", "task"] as const).map((scope) => (
        <fieldset key={scope} className="fl-budget">
          <legend>Budget of {scope === "run" ? "a run" : "each task"}</legend>
          {UNITS.map((unit) => (
            <label key={unit}>
              {unit}
              <input type="number" min={1} step={1} aria-label={`${scope} budget ${unit}`} value={def.budget?.[scope]?.[unit] ?? ""} onChange={(e) => set(scope, unit, e.target.value)} />
            </label>
          ))}
        </fieldset>
      ))}
    </>
  );
}

export default function FlowPanel(p: Props) {
  const { def, chosen } = p;
  const node = chosen && "node" in chosen ? def.nodes.find((n) => n.id === chosen.node) : undefined;
  const index = chosen && "edge" in chosen ? chosen.edge : -1;
  const edge = def.edges[index];
  return (
    <aside className="fl-side fl-edit" aria-label="Details">
      <div className="row fl-save">
        <button type="button" data-tool="discard" disabled={!p.dirty} onClick={p.onDiscard}>
          Discard
        </button>
        <span className="hint" role="status">
          {p.dirty ? "Unsaved changes" : "No changes"}
        </span>
      </div>
      <h3>{node ? `Node ${node.id}` : edge ? "Wire" : def.name}</h3>
      {node ? (
        <>
          <NodeForm key={node.id} def={def} node={node} kinds={p.kinds} choices={p.choices} raw={p.raw} onRaw={p.onRaw} onField={p.onField} onRename={p.onRename} />
        </>
      ) : edge ? (
        <label className="ui-field">
          <span className="ui-field-label">
            From {edge.from} on {onOf(edge)} to {edge.to}
          </span>
          <input type="number" aria-label="max rounds" min={1} max={p.kinds.limits.maxRounds} step={1} value={edge.max_rounds ?? ""} onChange={(e) => p.onChange(setRounds(def, index, e.target.value === "" ? undefined : Number(e.target.value)))} />
          <span className="hint">Max rounds: how often a run takes this wire. A loop needs one.</span>
        </label>
      ) : (
        <>
          <label className="ui-field">
            <span className="ui-field-label">Description</span>
            <input aria-label="Flow description" maxLength={300} value={def.description} onChange={(e) => p.onChange({ ...def, description: e.target.value })} />
          </label>
          <Budgets def={def} onChange={p.onChange} />
          <p className="fl-none">Select a node to edit it. Draw a wire from an outcome at the lower end of a box to the next node.</p>
        </>
      )}
    </aside>
  );
}
