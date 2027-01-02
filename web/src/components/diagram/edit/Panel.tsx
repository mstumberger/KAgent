// The panel beside the editing canvas: the selected box's label, kind and group, or the selected wire's label and kind. A typed value is
// taken on Enter or when the field is left; a refused one changes nothing and says why.
import { useState } from "react";
import Select from "../../../settings/Select";
import type { EdgeKind, NodeKind } from "../flow/types";
import type { Drawn } from "./diff";
import { changeNode, changeWire, EDGE_KINDS, NODE_KINDS } from "./model";

export type Chosen = { node: string } | { wire: number } | null;

function Field({ name, value, onTake }: { name: string; value: string; onTake: (typed: string) => string }) {
  const [typed, setTyped] = useState(value);
  const [why, setWhy] = useState("");
  const take = () => setWhy(typed === value ? "" : onTake(typed));
  return (
    <label>
      <span>{name}</span>
      <input
        name={name.toLowerCase()}
        value={typed}
        aria-invalid={why !== ""}
        onChange={(e) => setTyped(e.target.value)}
        onBlur={take}
        onKeyDown={(e) => {
          if (e.key === "Enter") take();
        }}
      />
      {why && (
        <span className="dg-refused" role="alert">
          {why}
        </span>
      )}
    </label>
  );
}

// A div, not a label: a click on a row of the list inside a label would open the list again.
function Kind<K extends string>({ value, kinds, onPick }: { value: K; kinds: readonly K[]; onPick: (k: K) => void }) {
  return (
    <div className="dg-field">
      <span>Kind</span>
      <Select aria-label="Kind" value={value} onChange={(e) => onPick(e.target.value as K)}>
        {kinds.map((k) => (
          <option key={k} value={k}>
            {k}
          </option>
        ))}
      </Select>
    </div>
  );
}

export default function Panel({ d, chosen, onChange }: { d: Drawn; chosen: Chosen; onChange: (next: Drawn) => void }) {
  const apply = (r: { d: Drawn; refused: string }) => {
    if (!r.refused) onChange(r.d);
    return r.refused;
  };
  const node = chosen && "node" in chosen ? d.nodes.find((n) => n.id === chosen.node) : undefined;
  const at = chosen && "wire" in chosen ? chosen.wire : -1;
  const wire = d.edges[at] as Drawn["edges"][number] | undefined;
  const label = (id: string) => d.nodes.find((n) => n.id === id)?.label ?? id;
  return (
    <aside className="dg-panel" aria-label="The selection">
      {node ? (
        <>
          <h3>Box</h3>
          <Field key={`l ${node.id} ${node.label}`} name="Label" value={node.label} onTake={(v) => apply(changeNode(d, node.id, { label: v }))} />
          <Kind<NodeKind> value={node.kind} kinds={NODE_KINDS} onPick={(kind) => apply(changeNode(d, node.id, { kind }))} />
          <Field key={`g ${node.id} ${node.group ?? ""}`} name="Group" value={node.group ?? ""} onTake={(v) => apply(changeNode(d, node.id, { group: v }))} />
        </>
      ) : wire ? (
        <>
          <h3>Wire</h3>
          <p>
            {label(wire.from)} to {label(wire.to)}
          </p>
          <Field key={`w ${at} ${wire.label ?? ""}`} name="Label" value={wire.label ?? ""} onTake={(v) => apply(changeWire(d, at, { label: v }))} />
          <Kind<EdgeKind> value={wire.kind} kinds={EDGE_KINDS} onPick={(kind) => apply(changeWire(d, at, { kind }))} />
        </>
      ) : (
        <p className="hint">Select a box or a wire to change it. Draw a wire from the lower end of a box to the upper end of another. Moving a box is not a change.</p>
      )}
    </aside>
  );
}
