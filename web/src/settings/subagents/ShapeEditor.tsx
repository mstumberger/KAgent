// "Answer shape" of a subagent profile (agents.md section 12): the named fields its answer must hold, each found by a JSON
// pointer and typed. The daemon checks every answer against them; no field: no shape.
import Select from "../Select";
import { FIELD_TYPES, type OutputField } from "./api";
import { MAX_FIELDS } from "./draft";

interface Props {
  shape: OutputField[];
  error?: string;
  onChange: (shape: OutputField[]) => void;
}

export default function ShapeEditor({ shape, error, onChange }: Props) {
  const set = (i: number, patch: Partial<OutputField>) => onChange(shape.map((f, j) => (j === i ? { ...f, ...patch } : f)));
  return (
    <div className="ui-field">
      <span className="ui-field-label">Answer shape (optional)</span>
      {shape.map((f, i) => (
        <div className="sb-shape-row" key={i}>
          <input type="text" value={f.name} placeholder="name" aria-label={`Field ${i + 1} name`} onChange={(e) => set(i, { name: e.target.value })} />
          <input type="text" value={f.pointer} placeholder="/pointer" aria-label={`Field ${i + 1} pointer`} onChange={(e) => set(i, { pointer: e.target.value })} />
          <Select value={f.type} aria-label={`Field ${i + 1} type`} onChange={(e) => set(i, { type: e.target.value as OutputField["type"] })}>
            {FIELD_TYPES.map((t) => (
              <option key={t} value={t}>
                {t}
              </option>
            ))}
          </Select>
          <label>
            <input type="checkbox" checked={f.required} aria-label={`Field ${i + 1} required`} onChange={() => set(i, { required: !f.required })} /> required
          </label>
          <button type="button" aria-label={`Remove field ${i + 1}`} onClick={() => onChange(shape.filter((_, j) => j !== i))}>
            Remove
          </button>
        </div>
      ))}
      <div className="row">
        <button type="button" disabled={shape.length >= MAX_FIELDS} onClick={() => onChange([...shape, { name: "", pointer: "/", type: "string", required: true }])}>
          Add a field
        </button>
      </div>
      <span className="hint">
        The answer must be JSON with these fields. KAgent checks it, asks once more when it does not follow, and shows the fields. A workflow worker is not held to the shape of its profile.
      </span>
      {error && (
        <span className="ui-inline-bad" role="alert">
          {error}
        </span>
      )}
    </div>
  );
}
